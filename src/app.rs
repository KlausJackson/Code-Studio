//! The whole state of the window, and what the commands do. Drawing is in `ui`, `side` and `editor`.

use crate::{
    bg,
    doc::{Doc, Sel, Severity},
    ext::{self, Index},
    gfx::{Family, Gfx, Picture, Rect, rect},
    git,
    grammar::Registry,
    icons::IconTheme,
    lang, lsp, pio,
    search::{self, FileHits, Query},
    settings::{self, Settings},
    term::{self, Terminal},
    theme::Theme,
    view::{Moves, View},
    web, win,
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant, SystemTime},
};
use windows::Win32::Foundation::HWND;

pub type Run = Rc<dyn Fn(&mut App)>;

/// Settings that are needed for every frame.
#[derive(Clone, Default)]
pub struct Cfg {
    pub font: f32,
    pub line: i32,
    pub ui: f32,
    pub small: f32,
    pub term_font: f32,
    pub term_line: i32,
    pub wrap: bool,
    pub map: bool,
    pub numbers: bool,
    pub inline_problems: bool,
    /// A colour for every section of a LaTeX file.
    pub section_colors: bool,
    /// The order of the icons at the left, and those not shown, as numbers of `BAR`.
    pub bar: Vec<usize>,
    pub bar_hidden: Vec<usize>,
    pub guides: bool,
    pub bracket_colors: bool,
    pub auto_close: bool,
    pub autosave: bool,
    pub rulers: Vec<u32>,
    pub font_name: String,
    pub term_font_name: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Side {
    Files,
    Search,
    Git,
    Pio,
    Agents,
    Extensions,
    Projects,
    Media,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Panel {
    Terminal,
    Problems,
    References,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Field {
    Palette,
    Find,
    Replace,
    Search,
    SearchReplace,
    Include,
    Exclude,
    Commit,
    Extensions,
    Projects,
    Media,
    FileName,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Focus {
    Editor,
    Files,
    Terminal,
    Field(Field),
    Web,
}

/// Things that scroll.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Area {
    Editor(usize),
    Files,
    Search,
    Git,
    History,
    /// The tabs of a group, which scroll sideways.
    Tabs(usize),
    Pio,
    Agents,
    Extensions,
    Projects,
    Media,
    Timeline,
    Palette,
    Completion,
    Problems,
    References,
    Terminal,
    Welcome,
}

/// A text box.
#[derive(Default, Clone)]
pub struct Input {
    pub text: Vec<char>,
    pub caret: usize,
    pub anchor: usize,
    pub scroll: i32,
    pub undo: Vec<(Vec<char>, usize)>,
}

impl Input {
    pub fn of(s: &str) -> Input {
        let text: Vec<char> = s.chars().collect();
        Input { caret: text.len(), anchor: 0, text, ..Default::default() }
    }
    pub fn get(&self) -> String {
        self.text.iter().collect()
    }
    pub fn range(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }
    pub fn insert(&mut self, s: &str) {
        self.undo.push((self.text.clone(), self.caret));
        let (a, b) = self.range();
        let new: Vec<char> = s.chars().filter(|c| *c != '\r').collect();
        self.caret = a + new.len();
        self.anchor = self.caret;
        self.text.splice(a..b, new);
    }
}

pub struct Item {
    pub label: String,
    pub detail: String,
    pub icon: u32,
    pub hint: String,
    pub data: String,
}

impl Item {
    pub fn new(label: impl Into<String>, detail: impl Into<String>, icon: u32) -> Item {
        Item { label: label.into(), detail: detail.into(), icon, hint: String::new(), data: String::new() }
    }
    pub fn data(mut self, d: impl Into<String>) -> Item {
        self.data = d.into();
        self
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Pick {
    Files,
    Commands,
    Line,
    Symbols,
    List,
    Text,
}

pub struct Palette {
    pub kind: Pick,
    pub hint: String,
    pub items: Vec<Item>,
    /// Index into `items` and the matched chars.
    pub shown: Vec<(usize, Vec<usize>)>,
    pub sel: usize,
    pub done: Rc<dyn Fn(&mut App, &Item)>,
    pub moved: Option<Rc<dyn Fn(&mut App, &Item)>>,
    /// Undoes what `moved` did when the choice is cancelled.
    pub cancel: Option<Run>,
    /// Items with this icon have a cross that takes them off the list.
    pub remove: Option<(u32, Rc<dyn Fn(&mut App, &Item)>)>,
}

pub struct MenuItem {
    pub label: String,
    pub key: String,
    /// None is a separator.
    pub run: Option<Run>,
}

pub struct Menu {
    pub items: Vec<MenuItem>,
    pub at: (i32, i32),
    pub sel: Option<usize>,
    /// Which menu of the menu bar it is.
    pub bar: Option<usize>,
}

pub struct Hit {
    pub r: Rect,
    pub left: Option<Run>,
    pub right: Option<Run>,
    pub tip: String,
    pub cursor: win::Cursor,
}

pub enum Drag {
    Text { group: usize },
    Input(Field),
    Terminal,
    Bar { area: Area, grab: i32, track: Rect, content: f32 },
    SideWidth,
    PanelHeight,
    HistoryHeight,
    TimelineHeight,
    Split(usize),
    /// An icon of the bar at the left: which, and where it was pressed.
    Icon { item: usize, y: i32, moved: bool },
    Tab { group: usize, tab: usize, x: i32, moved: bool },
    /// The code map: where it was grabbed, its top and length, and the last scroll place.
    Map { group: usize, grab: i32, y0: i32, len: i32, max: f32 },
    File { path: PathBuf, y: i32, moved: bool },
}

pub enum Body {
    Text(View),
    Diff(Box<DiffTab>),
    Picture { pic: Option<Rc<Picture>>, size: (u32, u32), shown: (i32, i32) },
    Web(WebTab),
    Welcome,
}

pub struct WebTab {
    pub id: u32,
    pub kind: WebKind,
    pub dirty: bool,
    /// Unsaved diagram.
    pub xml: Option<String>,
    pub disk_time: Option<SystemTime>,
    /// What a tab that compares pictures shows.
    pub versions: Option<Rc<Versions>>,
    /// The page is made when somebody looks at it for the first time.
    pub wait: bool,
    /// Why there is no page.
    pub why: String,
}

impl WebTab {
    pub fn new(id: u32, kind: WebKind) -> WebTab {
        WebTab { id, kind, dirty: false, xml: None, disk_time: None, versions: None, wait: false, why: String::new() }
    }
}

/// How large the window's content is at each step of `codeStudio.zoomLevel`, in percent.
const ZOOMS: [u32; 16] = [55, 60, 70, 75, 80, 90, 100, 110, 120, 130, 145, 160, 175, 200, 220, 240];

fn time_of(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Two versions of a file that can be seen as a picture. None: the file was not there.
pub struct Versions {
    pub title: String,
    pub name: String,
    pub left: Option<Vec<u8>>,
    pub right: Option<Vec<u8>>,
    /// What each side is.
    pub names: (String, String),
    pub file: Option<PathBuf>,
}

#[derive(Clone, Copy, PartialEq)]
pub enum WebKind {
    Diagram,
    Compare,
    /// Of a text, which may have a tab of its own too.
    Preview(u32),
    File,
    /// A Word or Excel file.
    Office,
    /// A program with a web page of its own.
    Site,
}

pub struct DiffTab {
    pub left: Doc,
    pub right: Doc,
    /// Lines side by side.
    pub rows: Vec<(Option<usize>, Option<usize>, bool)>,
    pub top: f32,
    pub across: f32,
    pub file: Option<PathBuf>,
    /// The same as a picture.
    pub versions: Option<Rc<Versions>>,
}

pub struct Tab {
    pub body: Body,
    pub path: Option<PathBuf>,
    pub title: String,
    /// A look at a file that the next one replaces.
    pub preview: bool,
}

#[derive(Default)]
pub struct Group {
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub weight: f32,
    pub rect: Rect,
    /// Where its text is, from the last frame.
    pub text: Rect,
    /// Width of the line numbers and what is beside them.
    pub gutter: i32,
    /// Scroll the caret into view with the next frame; true: to the middle.
    pub reveal: Option<bool>,
    pub tab_scroll: i32,
    /// Room for the tabs when they were drawn last.
    pub tab_room: i32,
    pub show_tab: bool,
}

#[derive(Default)]
pub struct Files {
    pub rows: Vec<Row>,
    pub open: HashSet<PathBuf>,
    pub sel: Option<PathBuf>,
    pub edit: Option<NameEdit>,
    pub cut: Option<(PathBuf, bool)>,
}

#[derive(Clone)]
pub struct Row {
    pub path: PathBuf,
    pub name: String,
    pub depth: u32,
    pub dir: bool,
    pub root: bool,
}

pub struct NameEdit {
    pub dir: PathBuf,
    pub old: Option<PathBuf>,
    pub folder: bool,
}

#[derive(Default)]
pub struct Find {
    pub open: bool,
    pub replace: bool,
    pub q: Query,
    pub matches: Vec<(usize, usize)>,
    pub key: (u32, i32),
    pub error: bool,
}

#[derive(Default)]
pub struct SearchState {
    pub q: Query,
    pub files: Vec<FileHits>,
    pub note: String,
    pub busy: bool,
    pub more: bool,
    /// The box for the new text is folded away.
    pub no_replace: bool,
}

pub struct Suggest {
    pub doc: u32,
    pub start: usize,
    pub items: Vec<lsp::Completion>,
    pub shown: Vec<(usize, Vec<usize>)>,
    pub sel: usize,
    pub incomplete: bool,
}

pub struct Tip {
    pub text: String,
    pub at: (i32, i32),
    /// Emphasised chars: the current argument.
    pub strong: (usize, usize),
    pub below: bool,
    /// Goes when the mouse leaves this place.
    pub area: Option<Rect>,
    /// Shows code.
    pub mono: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Later {
    Sync(u32),
    Marks(u32),
    Autosave,
    Hover,
    Colour,
    Git,
    Notes,
    DragScroll,
    Preview(u32),
    Search,
    Session,
    Tree,
    Timeline,
    Extensions,
    Packing,
}

/// An earlier version of a file.
#[derive(Clone)]
pub struct Moment {
    /// Seconds since 1970.
    pub time: i64,
    pub label: String,
    pub detail: String,
    pub what: Version,
}

#[derive(Clone)]
pub enum Version {
    /// A copy from when it was saved.
    Copy(PathBuf),
    /// In a commit, with the name before it.
    Commit { root: PathBuf, hash: String, path: String, before: String },
}

pub struct Timeline {
    pub open: bool,
    pub path: Option<PathBuf>,
    pub list: Vec<Moment>,
    pub busy: bool,
}

pub struct App {
    pub hwnd: HWND,
    pub scale: f32,
    pub zoom: f32,
    pub active: bool,
    pub size: (i32, i32),
    pub gfx: Option<Gfx>,
    pub data: PathBuf,
    pub settings: Settings,
    pub cfg: Cfg,
    pub index: Index,
    pub reg: Registry,
    pub icons: IconTheme,
    pub keys: Vec<crate::keys::Binding>,
    pub chord: Option<String>,
    pub next_id: u32,

    pub docs: HashMap<u32, Doc>,
    pub langs: HashMap<String, Rc<lang::Config>>,
    pub groups: Vec<Group>,
    pub group: usize,
    pub closed: Vec<PathBuf>,
    pub back: Vec<(PathBuf, usize)>,
    pub forward: Vec<(PathBuf, usize)>,

    pub folders: Vec<PathBuf>,
    pub workspace: Option<PathBuf>,
    pub recent: Vec<PathBuf>,
    pub files: Files,
    pub names: Option<Rc<Vec<(String, PathBuf)>>>,
    pub watch: Option<notify::RecommendedWatcher>,

    pub side: Option<Side>,
    pub side_was: Side,
    pub side_w: i32,
    pub panel: Option<Panel>,
    pub panel_h: i32,
    pub panel_big: bool,
    pub terms: Vec<Terminal>,
    pub term: usize,
    pub refs: Vec<(PathBuf, Vec<(usize, usize, String)>)>,

    pub repos: Vec<git::Repo>,
    pub repo: usize,
    pub git_busy: bool,
    pub git_again: bool,
    pub git_kinds: HashMap<String, git::Kind>,
    pub git_dirs: HashMap<String, git::Kind>,
    pub git_ignored: HashSet<String>,
    pub git_unpushed: HashSet<String>,
    pub git_by: git::Grouping,
    /// Closed groups in the list of changes.
    pub git_closed: HashSet<String>,
    pub log: Vec<git::Commit>,
    /// The lines of the branches beside `log`.
    pub graph: Vec<git::Lanes>,
    pub history_open: bool,
    pub history_h: i32,
    /// Every branch, or only the current one.
    pub log_all: bool,
    pub fetched: Option<Instant>,
    /// Compare diagrams and pictures as pictures, not as text.
    pub as_picture: bool,
    /// The llama server, when this window started it.
    pub llama: Option<std::process::Child>,
    pub log_open: Option<(String, Vec<git::Change>)>,
    pub git_task: Option<String>,
    /// A command that changes the repository runs. Another one would only collide with it.
    pub git_locked: bool,
    pub timeline_h: i32,

    pub clients: Vec<lsp::Client>,
    pub server_failed: HashSet<String>,
    pub projects: Vec<pio::Project>,
    pub pio_env: usize,
    pub pio_project: usize,
    pub pio_port: Option<String>,

    pub find: Find,
    pub search: SearchState,
    pub timeline: Timeline,
    pub agents: crate::agents::Agents,
    pub manager: crate::projects::Projects,
    pub media: crate::media::Media,
    /// A LaTeX build: the name of its task, and the document.
    pub latex: Option<(String, PathBuf)>,
    /// Which sections are open: extensions that work here, and the others.
    pub ext_open: [bool; 2],
    pub ext_watch: Option<notify::RecommendedWatcher>,
    pub market: Vec<Value>,
    pub market_note: String,

    pub focus: Focus,
    pub inputs: HashMap<Field, Input>,
    pub palette: Option<Palette>,
    pub menu: Option<Menu>,
    pub notes: Vec<(String, Instant)>,
    pub suggest: Option<Suggest>,
    pub tip: Option<Tip>,

    pub hits: Vec<Hit>,
    pub areas: Vec<(Rect, Area)>,
    pub scroll: HashMap<Area, f32>,
    /// Rectangles that float over the rest, from the last and for the current frame.
    pub over: Vec<Rect>,
    pub over_next: Vec<Rect>,
    pub floating: bool,
    pub mouse: (i32, i32),
    /// Ctrl, Shift and Alt.
    pub mods: (bool, bool, bool),
    pub hot: Option<Rect>,
    pub cursor: win::Cursor,
    /// Places from the last frame that the mouse needs to know.
    pub bar_x: Vec<(i32, i32)>,
    pub menu_rect: Rect,
    pub menu_was: Option<usize>,
    pub max_button: Rect,
    pub tab_rects: Vec<(Rect, usize, usize)>,
    /// The icons at the left, as numbers of `BAR`.
    pub icon_rects: Vec<(Rect, usize)>,
    pub boxes: HashMap<Field, crate::ui::TextBox>,
    pub web_at: HashMap<u32, (Rect, bool, bool, Vec<Rect>)>,
    /// How large the pages show themselves; those not here, as they are.
    pub web_zoom: HashMap<u32, f32>,
    pub packing: Option<crate::pack::Packing>,
    /// The tabs each project had when it was open last.
    pub layouts: Vec<(String, Value)>,
    /// The word or line a drag started with.
    pub grip: (usize, usize),
    pub conflicts: ((u32, i32), Vec<git::Conflict>),
    /// The sections of the LaTeX file drawn last.
    pub sections: ((u32, i32), Vec<(usize, usize)>),
    pub clicks: u32,
    pub drag: Option<Drag>,
    pub caret: Option<Rect>,
    pub caret_on: bool,
    pub blinks: u32,
    pub later: Vec<(Instant, Later)>,
    pub wheel_rest: f32,
    pub theme_before: Option<String>,
    pub quitting: bool,
    /// Another window looks after the session.
    pub secondary: bool,
}

pub fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(|| p.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned())
}

pub fn path_key(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").to_lowercase()
}

pub fn is_diagram(name: &str) -> bool {
    let n = name.to_lowercase();
    [".drawio", ".dio", ".drawio.svg", ".drawio.png", ".dio.svg", ".dio.png"].iter().any(|e| n.ends_with(e))
}

fn is_picture(name: &str) -> bool {
    let n = name.to_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".bmp", ".ico", ".webp", ".tif", ".tiff"].iter().any(|e| n.ends_with(e))
}

/// Whether versions of a file can be compared as pictures.
fn is_visual(name: &str) -> bool {
    let n = name.to_lowercase();
    is_diagram(&n) || n.ends_with(".svg") || is_picture(&n) && ![".tif", ".tiff"].iter().any(|e| n.ends_with(e))
}

/// Whether a diagram's file is text.
pub fn can_be_text(name: &str) -> bool {
    is_diagram(name) && !name.to_lowercase().ends_with(".png")
}

/// Next to the program when that can be written, so that the whole editor is one folder.
pub fn data_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("CODE_STUDIO_DATA") {
        return d.into();
    }
    let near = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join("data")));
    if let Some(d) = near
        && std::fs::create_dir_all(&d).is_ok()
    {
        return d;
    }
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Code Studio")
}

impl App {
    pub fn new(hwnd: HWND, scale: f32) -> windows::core::Result<App> {
        let data = data_dir();
        for d in ["extensions", "snippets", "cache"] {
            let _ = std::fs::create_dir_all(data.join(d));
        }
        let settings = Settings::load(&data.join("settings.json"), None);
        let index = Index::load(&data.join("extensions"), &data.join("cache/extensions.json"), settings.bool("codeStudio.useVscodeExtensions", true));
        let mut gfx = Gfx::new()?;
        if let Some(f) = ext::read("builtin:/codicon.ttf") {
            gfx.load_font(Family::Icons, &f);
        }
        let mut app = App {
            hwnd,
            scale,
            zoom: 1.0,
            active: true,
            size: (0, 0),
            gfx: Some(gfx),
            settings,
            cfg: Cfg::default(),
            index,
            reg: Registry::new(Theme::load(None, &Value::Null)),
            icons: IconTheme::default(),
            keys: vec![],
            chord: None,
            next_id: 1,
            docs: HashMap::new(),
            langs: HashMap::new(),
            groups: vec![Group { weight: 1.0, ..Default::default() }],
            group: 0,
            closed: vec![],
            back: vec![],
            forward: vec![],
            folders: vec![],
            workspace: None,
            recent: vec![],
            files: Files::default(),
            names: None,
            watch: None,
            side: Some(Side::Files),
            side_was: Side::Files,
            side_w: 300,
            panel: None,
            panel_h: 280,
            panel_big: false,
            terms: vec![],
            term: 0,
            refs: vec![],
            repos: vec![],
            repo: 0,
            git_busy: false,
            git_again: false,
            git_kinds: HashMap::new(),
            git_dirs: HashMap::new(),
            git_ignored: HashSet::new(),
            git_unpushed: HashSet::new(),
            git_by: git::Grouping::None,
            git_closed: HashSet::new(),
            log: vec![],
            graph: vec![],
            history_open: true,
            history_h: 330,
            log_all: true,
            fetched: None,
            as_picture: true,
            llama: None,
            log_open: None,
            git_task: None,
            git_locked: false,
            timeline_h: 250,
            clients: vec![],
            server_failed: HashSet::new(),
            projects: vec![],
            pio_env: 0,
            pio_project: 0,
            pio_port: None,
            find: Find::default(),
            search: SearchState::default(),
            timeline: Timeline { open: true, path: None, list: vec![], busy: false },
            agents: Default::default(),
            manager: Default::default(),
            media: Default::default(),
            latex: None,
            ext_open: [true, false],
            ext_watch: None,
            market: vec![],
            market_note: String::new(),
            focus: Focus::Editor,
            inputs: HashMap::new(),
            palette: None,
            menu: None,
            notes: vec![],
            suggest: None,
            tip: None,
            hits: vec![],
            areas: vec![],
            scroll: HashMap::new(),
            over: vec![],
            over_next: vec![],
            floating: false,
            mouse: (-1, -1),
            mods: (false, false, false),
            hot: None,
            cursor: win::Cursor::Arrow,
            bar_x: vec![],
            menu_rect: Rect::default(),
            menu_was: None,
            max_button: Rect::default(),
            tab_rects: vec![],
            icon_rects: vec![],
            boxes: HashMap::new(),
            web_at: HashMap::new(),
            web_zoom: HashMap::new(),
            packing: None,
            layouts: vec![],
            grip: (0, 0),
            conflicts: ((0, -1), vec![]),
            sections: ((0, -1), vec![]),
            clicks: 0,
            drag: None,
            caret: None,
            caret_on: true,
            blinks: 0,
            later: vec![],
            wheel_rest: 0.0,
            theme_before: None,
            quitting: false,
            secondary: false,
            data,
        };
        app.apply_settings();
        app.watch_extensions();
        let old = app.data.clone();
        std::thread::spawn(move || crate::history::clean(&old));
        Ok(app)
    }

    // --- settings ---

    pub fn px(&self, n: f32) -> i32 {
        (n * self.scale * self.zoom).round() as i32
    }

    pub fn color(&self, key: &str) -> u32 {
        self.reg.theme.color(key)
    }

    pub fn load_settings(&mut self) {
        let work = self.workspace.clone().or_else(|| self.folders.first().map(|f| f.join(".vscode/settings.json")));
        self.settings = Settings::load(&self.data.join("settings.json"), work.as_deref());
        self.apply_settings();
    }

    pub fn apply_settings(&mut self) {
        let s = &self.settings;
        self.zoom = ZOOMS[(s.num("codeStudio.zoomLevel", 0.0).round() as i32 + 6).clamp(0, 15) as usize] as f32 / 100.0;
        let k = self.scale * self.zoom;
        let font = s.num("editor.fontSize", 16.0).clamp(6.0, 60.0) * k;
        let line = s.num("editor.lineHeight", 0.0);
        let line = if line <= 0.0 { font * 1.45 } else if line < 8.0 { font * line } else { line * k };
        let term_font = s.num("terminal.integrated.fontSize", 15.0).clamp(6.0, 60.0) * k;
        let ui = s.num("window.fontSize", 15.0).clamp(9.0, 30.0) * k;
        let mono = s.str("editor.fontFamily", "Consolas, 'Courier New'").to_string();
        let names = |k: &str| s.get(k).as_array().into_iter().flatten().filter_map(|v| v.as_str()).map(String::from).collect::<Vec<_>>();
        self.cfg = Cfg {
            font,
            line: line.round() as i32,
            ui,
            small: ui * 0.88,
            term_font,
            term_line: (term_font * 1.25).round() as i32,
            wrap: s.str("editor.wordWrap", "off") != "off",
            map: s.bool("codeStudio.codeMap", true),
            numbers: s.str("editor.lineNumbers", "on") != "off",
            bar: crate::ui::bar_order(&names("codeStudio.sideBarOrder")),
            bar_hidden: names("codeStudio.sideBarHidden").iter().filter_map(|n| crate::ui::BAR.iter().position(|b| b.0 == n)).collect(),
            section_colors: s.bool("codeStudio.latexSectionColors", true),
            inline_problems: s.bool("codeStudio.inlineProblems", s.bool("errorLens.enabled", true)),
            guides: s.bool("editor.guides.indentation", true),
            bracket_colors: s.bool("editor.bracketPairColorization.enabled", true),
            auto_close: s.str("editor.autoClosingBrackets", "languageDefined") != "never",
            autosave: s.str("files.autoSave", "off") != "off",
            rulers: s.get("editor.rulers").as_array().into_iter().flatten().filter_map(|r| r.as_u64().or(r["column"].as_u64())).map(|r| r as u32).collect(),
            font_name: mono.clone(),
            term_font_name: s.str("terminal.integrated.fontFamily", "").to_string(),
        };
        let theme = s.str("workbench.colorTheme", "Dark Modern").to_string();
        let icons = s.str("workbench.iconTheme", "vs-seti").to_string();
        if let Some(g) = &mut self.gfx {
            g.set_fonts("Segoe UI", &mono);
        }
        self.keys = crate::keys::load(&self.data.join("keybindings.json"));
        self.set_theme(&theme);
        self.set_icons(&icons);
        self.redraw();
    }

    pub fn set_theme(&mut self, name: &str) {
        let find = |n: &str| self.index.themes.iter().find(|t| t.id == n || t.label == n);
        let t = find(name).or_else(|| find("Dark Modern")).or_else(|| find("Default Dark Modern")).or(self.index.themes.first());
        let theme = Theme::load(t, &json!({"workbench.colorCustomizations": self.settings.get("workbench.colorCustomizations"), "editor.tokenColorCustomizations": self.settings.get("editor.tokenColorCustomizations")}));
        win::dark_frame(self.hwnd, theme.dark);
        self.reg.set_theme(theme);
        self.redraw();
    }

    pub fn set_icons(&mut self, id: &str) {
        let entry = self.index.icon_themes.iter().find(|t| t.id == id).cloned();
        self.icons = entry.map_or_else(IconTheme::default, |e| IconTheme::load(&e.path));
        if let (Some(f), Some(g)) = (self.icons.font.as_ref().and_then(|p| ext::read(p)), &mut self.gfx) {
            g.load_font(Family::Files, &f);
        }
        self.redraw();
    }

    pub fn setting(&mut self, key: &str, value: Value) {
        if let Err(e) = self.settings.write(key, &value) {
            return self.note(&format!("The setting was not saved: {e}"));
        }
        self.load_settings();
        self.reload_from_disk();
    }

    pub fn redraw(&self) {
        win::invalidate(self.hwnd, None);
    }

    pub fn note(&mut self, text: &str) {
        self.notes.retain(|n| n.0 != text);
        self.notes.push((text.chars().take(400).collect(), Instant::now()));
        if self.notes.len() > 4 {
            self.notes.remove(0);
        }
        self.later(Later::Notes, 8000);
        self.redraw();
    }

    // --- timers ---

    /// Does something in `ms` milliseconds. Asking again moves it back.
    pub fn later(&mut self, what: Later, ms: u64) {
        self.later.retain(|l| l.1 != what);
        self.later.push((Instant::now() + Duration::from_millis(ms), what));
        self.set_timer();
    }

    fn set_timer(&self) {
        let next = self.later.iter().map(|l| l.0.saturating_duration_since(Instant::now()).as_millis() as u32).min();
        win::timer(self.hwnd, win::LATER, next.map(|n| n.max(10)));
    }

    pub fn timer(&mut self) {
        let now = Instant::now();
        let (due, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.later).into_iter().partition(|l| l.0 <= now);
        self.later = rest;
        for (_, what) in due {
            match what {
                Later::Sync(d) => self.server_sync(d),
                Later::Marks(d) => {
                    if let Some(d) = self.docs.get_mut(&d) {
                        d.update_marks();
                        self.redraw();
                    }
                }
                Later::Autosave => self.autosave(),
                Later::Hover => self.hover_now(),
                Later::Colour => self.redraw(),
                Later::Git => self.git_refresh(),
                Later::Notes => {
                    self.notes.retain(|n| n.1.elapsed().as_secs() < 7);
                    if !self.notes.is_empty() {
                        self.later(Later::Notes, 2000);
                    }
                    self.redraw();
                }
                Later::DragScroll => self.drag_scroll(),
                Later::Preview(d) => self.refresh_preview(d),
                Later::Search => self.search_now(),
                Later::Session => self.save_session(),
                Later::Timeline => self.load_timeline(),
                Later::Extensions => self.extensions_changed(),
                Later::Packing => {
                    if self.packing.is_some() {
                        self.later(Later::Packing, 300);
                        self.redraw();
                    }
                }
                Later::Tree => {
                    self.refresh_tree();
                    self.names = None;
                }
            }
        }
        self.set_timer();
    }

    pub fn blink(&mut self) {
        self.blinks += 1;
        self.caret_on = !self.caret_on;
        if self.blinks > 40 {
            // Nobody is typing: stand still and let the processor sleep.
            self.caret_on = true;
            win::timer(self.hwnd, win::BLINK, None);
        }
        if let Some(r) = self.caret {
            win::invalidate(self.hwnd, Some(r));
        }
    }

    pub fn wake_caret(&mut self) {
        self.caret_on = true;
        self.blinks = 0;
        win::timer(self.hwnd, win::BLINK, self.active.then_some(530));
    }

    // --- tabs and documents ---

    pub fn tab(&self) -> Option<&Tab> {
        let g = self.groups.get(self.group)?;
        g.tabs.get(g.active)
    }

    pub fn tab_mut(&mut self) -> Option<&mut Tab> {
        let g = self.groups.get_mut(self.group)?;
        g.tabs.get_mut(g.active)
    }

    pub fn view(&self) -> Option<&View> {
        match &self.tab()?.body {
            Body::Text(v) => Some(v),
            _ => None,
        }
    }

    pub fn doc(&self) -> Option<&Doc> {
        self.docs.get(&self.view()?.doc)
    }

    pub fn path(&self) -> Option<PathBuf> {
        self.tab()?.path.clone()
    }

    pub fn config(&mut self, lang: &str) -> Rc<lang::Config> {
        if let Some(c) = self.langs.get(lang) {
            return c.clone();
        }
        let c = Rc::new(lang::Config::load(&self.index, lang));
        self.langs.insert(lang.into(), c.clone());
        c
    }

    /// Changes the active text and everything that depends on it.
    pub fn edit(&mut self, f: impl FnOnce(&mut View, &mut Doc, &lang::Config, &Registry) -> Moves) {
        let Some(lang) = self.doc().map(|d| d.lang.clone()) else { return };
        let cfg = self.config(&lang);
        let (gi, reg) = (self.group, &self.reg);
        let g = &mut self.groups[gi];
        let Some(Tab { body: Body::Text(v), preview, .. }) = g.tabs.get_mut(g.active) else { return };
        let id = v.doc;
        let Some(d) = self.docs.get_mut(&id) else { return };
        v.settle(d);
        let version = d.version;
        let fixed = d.readonly.then(|| v.sels.clone());
        let moves = f(v, d, &cfg, reg);
        if let Some(s) = fixed.filter(|_| !moves.is_empty()) {
            v.sels = s;
        }
        g.reveal = Some(false);
        let at = g.active;
        if d.version != version {
            *preview = false;
            self.follow(id, &moves, Some((gi, at)));
            self.changed(id);
        }
        self.wake_caret();
        self.redraw();
    }

    /// Moves carets in other views of a text that was edited.
    fn follow(&mut self, id: u32, moves: &Moves, but: Option<(usize, usize)>) {
        let Some(d) = self.docs.get(&id) else { return };
        for (gi, g) in self.groups.iter_mut().enumerate() {
            for (ti, t) in g.tabs.iter_mut().enumerate() {
                if let Body::Text(v) = &mut t.body
                    && v.doc == id
                    && Some((gi, ti)) != but
                {
                    v.follow(moves, d);
                }
            }
        }
    }

    pub fn changed(&mut self, id: u32) {
        self.later(Later::Sync(id), 250);
        self.later(Later::Marks(id), 350);
        self.later(Later::Preview(id), 400);
        if self.cfg.autosave {
            self.later(Later::Autosave, 1000);
        }
    }

    pub fn open(&mut self, path: &Path) {
        self.open_at(path, None, false);
    }

    /// Opens a file, or shows it where it is open already. `at` is a line and column to go to.
    pub fn open_at(&mut self, path: &Path, at: Option<(usize, usize)>, preview: bool) {
        let path = std::path::absolute(path).unwrap_or(path.into());
        self.remember_place();
        let here = |g: &Group| g.tabs.iter().position(|t| t.path.as_ref().is_some_and(|p| lsp::same_path(p, &path)) && !matches!(t.body, Body::Diff(_)) && !matches!(&t.body, Body::Web(w) if matches!(w.kind, WebKind::Preview(_) | WebKind::Compare)));
        let found = here(&self.groups[self.group]).map(|t| (self.group, t)).or_else(|| self.groups.iter().enumerate().find_map(|(i, g)| Some((i, here(g)?))));
        match found {
            Some((g, t)) => {
                self.group = g;
                self.groups[g].active = t;
                if !preview {
                    self.groups[g].tabs[t].preview = false;
                }
            }
            None => {
                let Some(body) = self.body_for(&path) else { return };
                self.add_tab(Tab { body, title: file_name(&path), path: Some(path.clone()), preview });
            }
        }
        self.shown();
        if let Some((line, col)) = at {
            self.go_to(line, col);
        }
    }

    fn body_for(&mut self, path: &Path) -> Option<Body> {
        let name = file_name(path);
        if is_diagram(&name) {
            return Some(self.diagram_tab(path));
        }
        if is_picture(&name) {
            return Some(Body::Picture { pic: None, size: (0, 0), shown: (0, 0) });
        }
        if name.to_lowercase().ends_with(".pdf") {
            return Some(Body::Web(WebTab { wait: true, ..WebTab::new(self.new_id(), WebKind::File) }));
        }
        if crate::office::is(&name) {
            return Some(Body::Web(WebTab { wait: true, ..WebTab::new(self.new_id(), WebKind::Office) }));
        }
        if crate::office::is_foreign(&name) {
            self.note(&format!("{name} can only be shown by its own program: right click it, then Open in Its Own Program"));
            return None;
        }
        match std::fs::metadata(path) {
            Ok(m) if m.is_dir() => return None,
            Ok(m) if m.len() > 200_000_000 => {
                self.note(&format!("{name} is too large to edit"));
                return None;
            }
            Err(e) => {
                self.note(&format!("{name}: {e}"));
                return None;
            }
            _ => {}
        }
        self.text_body(path)
    }

    /// Opens a file as text, whatever its name says.
    fn text_body(&mut self, path: &Path) -> Option<Body> {
        let name = file_name(path);
        let mut head = [0; 8000];
        let n = std::fs::File::open(path).and_then(|mut f| std::io::Read::read(&mut f, &mut head)).unwrap_or(0);
        if crate::doc::is_binary(&head[..n]) {
            self.note(&format!("{name} is not a text file"));
            return None;
        }
        // A preview may have the text already, or another tab.
        if let Some(id) = self.doc_of(path) {
            if !self.has_text(id) {
                self.setup_doc(id);
            }
            return Some(Body::Text(View::new(id)));
        }
        let id = self.new_id();
        match Doc::load(id, path) {
            Ok(d) => {
                self.docs.insert(id, d);
                self.setup_doc(id);
                Some(Body::Text(View::new(id)))
            }
            Err(e) => {
                self.note(&format!("{name}: {e}"));
                None
            }
        }
    }

    fn doc_of(&self, path: &Path) -> Option<u32> {
        self.docs.values().find(|d| d.path.as_ref().is_some_and(|p| lsp::same_path(p, path))).map(|d| d.id)
    }

    /// Whether a tab shows this text to edit it.
    fn has_text(&self, id: u32) -> bool {
        self.groups.iter().flat_map(|g| &g.tabs).any(|t| matches!(&t.body, Body::Text(v) if v.doc == id))
    }

    /// The text of a file for its preview, without colours and language server.
    fn quiet_doc(&mut self, path: &Path) -> Option<u32> {
        if let Some(id) = self.doc_of(path) {
            return Some(id);
        }
        let id = self.new_id();
        let mut d = Doc::load(id, path).ok()?;
        d.lang = self.index.language_of(&d.name, &d.line_text(0), self.settings.get("files.associations"));
        self.docs.insert(id, d);
        Some(id)
    }

    /// Lets go of a text when its last tab is gone.
    fn release_doc(&mut self, id: u32) {
        if self.has_text(id) {
            return;
        }
        self.server_close(id);
        let seen = self.webs().any(|w| w.kind == WebKind::Preview(id));
        let Some(d) = self.docs.get(&id) else { return };
        let (dirty, path) = (d.dirty(), d.path.clone().filter(|_| seen));
        if let (Some(p), true) = (&path, dirty) {
            // The changes were thrown away, so the preview must not keep them.
            self.docs.remove(&id);
            if let Ok(mut d) = Doc::load(id, p) {
                d.lang = self.index.language_of(&d.name, &d.line_text(0), self.settings.get("files.associations"));
                self.docs.insert(id, d);
                self.later(Later::Preview(id), 100);
            }
        } else if path.is_none() {
            self.docs.remove(&id);
        }
    }

    /// Shows the active diagram as text, or its text as the diagram.
    pub fn swap_diagram(&mut self) {
        let (g, Some(path)) = (self.group, self.path()) else { return };
        let t = self.groups[g].active;
        if !can_be_text(&file_name(&path)) || !self.save_tab(g, t) {
            return;
        }
        if self.groups[g].tabs.get(t).is_none_or(|t| self.is_dirty(t)) {
            return self.note("The diagram is being saved. Try again in a moment");
        }
        let to_text = matches!(self.groups[g].tabs[t].body, Body::Web(_));
        let Some(body) = (if to_text { self.text_body(&path) } else { self.body_for(&path) }) else { return };
        self.drop_tab(g, t);
        self.groups[g].tabs.insert(t, Tab { body, title: file_name(&path), path: Some(path), preview: false });
        self.groups[g].active = t;
        self.shown();
    }

    pub fn new_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }

    /// Language, indentation, git marks and language server for a new document.
    fn setup_doc(&mut self, id: u32) {
        let Some(d) = self.docs.get_mut(&id) else { return };
        let first = d.line_text(0);
        let lang = self.index.language_of(&d.name, &first, self.settings.get("files.associations"));
        if d.len() < 20_000_000 {
            d.set_language(&lang, &mut self.reg, &self.index);
        } else {
            d.lang = lang.clone();
        }
        let tab = self.settings.lang(&lang, "editor.tabSize").as_u64().unwrap_or(4).clamp(1, 16) as u32;
        let spaces = self.settings.lang(&lang, "editor.insertSpaces").as_bool().unwrap_or(true);
        if self.settings.bool("editor.detectIndentation", true) { d.guess_indent(tab, spaces) } else { d.set_tab(tab, spaces) }
        self.load_committed(id);
        self.server_open(id);
    }

    pub fn load_committed(&mut self, id: u32) {
        let Some(path) = self.docs.get(&id).and_then(|d| d.path.clone()) else { return };
        let Some((root, rel)) = self.in_repo(&path) else { return };
        bg::run(
            move || git::show(&root, "", &rel),
            move |app, text| {
                if let Some(d) = app.docs.get_mut(&id) {
                    d.committed = text.map(|t| t.replace("\r\n", "\n").into());
                    d.update_marks();
                    app.redraw();
                }
            },
        );
    }

    /// The repository of a file and the file's name in it.
    pub fn in_repo(&self, path: &Path) -> Option<(PathBuf, String)> {
        let root = path.ancestors().skip(1).find(|a| a.join(".git").exists())?;
        Some((root.into(), path.strip_prefix(root).ok()?.to_string_lossy().replace('\\', "/")))
    }

    pub fn add_tab(&mut self, tab: Tab) {
        // What was edited stays.
        // Only a preview takes the place of a preview. What opens to stay closes nothing.
        let old = self.groups[self.group].tabs.iter().position(|t| tab.preview && t.preview && !self.is_dirty(t) || matches!(t.body, Body::Welcome));
        if let Some(i) = old {
            // A preview gives its place to the next file.
            self.drop_tab(self.group, i);
        }
        let g = &mut self.groups[self.group];
        let at = if g.tabs.is_empty() { 0 } else { (g.active + old.is_none() as usize).min(g.tabs.len()) };
        g.tabs.insert(at, tab);
        g.active = at;
        self.shown();
    }

    /// After another tab came to the front.
    pub fn shown(&mut self) {
        self.suggest = None;
        self.tip = None;
        let g = &mut self.groups[self.group];
        g.reveal.get_or_insert(false);
        g.show_tab = true;
        let web = matches!(g.tabs.get(g.active), Some(Tab { body: Body::Web(_), .. }));
        self.focus = if web { Focus::Web } else { Focus::Editor };
        if let Some(Tab { body: Body::Web(w), .. }) = self.tab() {
            web::focus(w.id);
        }
        if let Some(p) = self.path() {
            self.reveal_file(&p);
        }
        self.wake_caret();
        self.later(Later::Session, 3000);
        self.redraw();
    }

    fn drop_tab(&mut self, g: usize, t: usize) {
        let tab = self.groups[g].tabs.remove(t);
        if let Some(p) = &tab.path {
            self.closed.retain(|c| c != p);
            self.closed.push(p.clone());
        }
        match &tab.body {
            Body::Web(w) => {
                self.close_web(w);
                self.web_at.remove(&w.id);
                self.web_zoom.remove(&w.id);
                if let WebKind::Preview(doc) = w.kind {
                    self.release_doc(doc);
                }
            }
            Body::Text(v) => self.release_doc(v.doc),
            _ => {}
        }
    }

    fn close_web(&self, w: &WebTab) {
        web::close(w.id);
        if w.kind == WebKind::Office {
            let _ = std::fs::remove_dir_all(crate::office::folder(&self.data, w.id));
        }
    }

    pub fn is_dirty(&self, t: &Tab) -> bool {
        match &t.body {
            Body::Text(v) => self.docs.get(&v.doc).is_some_and(Doc::dirty),
            Body::Web(w) => w.dirty,
            _ => false,
        }
    }

    /// Asks about unsaved changes first. False when the user changed their mind.
    pub fn close_tab(&mut self, g: usize, t: usize) -> bool {
        let Some(tab) = self.groups.get(g).and_then(|g| g.tabs.get(t)) else { return true };
        let twice = match &tab.body {
            Body::Text(v) => self.groups.iter().flat_map(|g| &g.tabs).filter(|x| matches!(&x.body, Body::Text(w) if w.doc == v.doc)).count() > 1,
            _ => false,
        };
        if self.is_dirty(tab) && !twice {
            let q = format!("Save the changes to {}?", tab.title);
            match win::ask(self.hwnd, &q, "They are lost if you don't save them.", true) {
                Some(true) => {
                    (self.group, self.groups[g].active) = (g, t);
                    if !self.save_tab(g, t) {
                        return false;
                    }
                }
                Some(false) => {}
                None => return false,
            }
        }
        self.drop_tab(g, t);
        let group = &mut self.groups[g];
        if group.active > t || group.active >= group.tabs.len() {
            group.active = group.active.saturating_sub(1);
        }
        if group.tabs.is_empty() && self.groups.len() > 1 {
            self.groups.remove(g);
            if self.group >= g {
                self.group = self.group.saturating_sub(1);
            }
        }
        self.shown();
        true
    }

    pub fn close_all(&mut self) -> bool {
        while let Some(g) = self.groups.iter().position(|g| !g.tabs.is_empty()) {
            if !self.close_tab(g, 0) {
                return false;
            }
        }
        true
    }

    pub fn new_file(&mut self) {
        let id = self.new_id();
        let n = (1..).find(|n| !self.docs.values().any(|d| d.name == format!("Untitled-{n}"))).unwrap_or(1);
        let mut d = Doc::new(id, &format!("Untitled-{n}"), "");
        d.crlf = true;
        d.set_tab(self.settings.num("editor.tabSize", 4.0) as u32, self.settings.bool("editor.insertSpaces", true));
        self.docs.insert(id, d);
        self.add_tab(Tab { body: Body::Text(View::new(id)), path: None, title: format!("Untitled-{n}"), preview: false });
    }

    /// Shows text that is not a file.
    pub fn show_text(&mut self, title: &str, text: &str, lang: &str) {
        let id = self.new_id();
        let mut d = Doc::new(id, title, text);
        d.set_language(lang, &mut self.reg, &self.index);
        self.docs.insert(id, d);
        self.add_tab(Tab { body: Body::Text(View::new(id)), path: None, title: title.into(), preview: false });
    }

    pub fn save_tab(&mut self, g: usize, t: usize) -> bool {
        let tab = &self.groups[g].tabs[t];
        match &tab.body {
            Body::Text(v) => {
                let id = v.doc;
                self.save_doc(id, None)
            }
            Body::Web(w) if w.kind == WebKind::Diagram => {
                let id = w.id;
                self.save_diagram(id);
                true
            }
            _ => true,
        }
    }

    pub fn save_doc(&mut self, id: u32, to: Option<PathBuf>) -> bool {
        let Some(d) = self.docs.get(&id) else { return true };
        if d.readonly {
            return true;
        }
        let new = to.is_some() || d.path.is_none();
        let Some(path) = to.or(d.path.clone()).or_else(|| win::save_dialog(self.hwnd, &d.name, self.folders.first())) else { return false };
        let changed_outside = !new && d.disk_time.is_some() && std::fs::metadata(&path).and_then(|m| m.modified()).ok().is_some_and(|t| Some(t) != d.disk_time);
        if changed_outside && win::ask(self.hwnd, &format!("Another program changed {}. Overwrite it?", d.name), "Its changes would be lost.", false) != Some(true) {
            return false;
        }
        let settings = &self.settings;
        let (trim, last) = (settings.bool("files.trimTrailingWhitespace", false), settings.bool("files.insertFinalNewline", false));
        if (trim || last) && !new {
            self.tidy(id, trim, last);
        }
        let Some(d) = self.docs.get_mut(&id) else { return true };
        let keep = d.len() <= crate::history::LARGEST && self.settings.bool("workbench.localHistory.enabled", true);
        let old = if keep { std::fs::read(&path).ok() } else { None };
        if let Err(e) = d.save(&path) {
            self.note(&format!("{} was not saved: {e}", file_name(&path)));
            return false;
        }
        if keep && let Ok(now) = std::fs::read(&path) {
            self.keep_copy(&path, old, now);
        }
        if new {
            self.server_close(id);
            if let Some(d) = self.docs.get_mut(&id) {
                d.name = file_name(&path);
                d.path = Some(path.clone());
            }
            for t in self.groups.iter_mut().flat_map(|g| &mut g.tabs) {
                if matches!(&t.body, Body::Text(v) if v.doc == id) {
                    (t.path, t.title) = (Some(path.clone()), file_name(&path));
                }
            }
            self.setup_doc(id);
            self.later(Later::Tree, 50);
        }
        self.server_saved(id);
        self.later(Later::Preview(id), 100);
        self.later(Later::Git, 300);
        self.file_saved(&path);
        self.redraw();
        true
    }

    /// Settings and the like take effect when they are saved.
    fn file_saved(&mut self, path: &Path) {
        let name = file_name(path);
        if name == "settings.json" && (path.starts_with(&self.data) || path.parent().is_some_and(|p| p.ends_with(".vscode"))) {
            self.load_settings();
        } else if path == self.data.join("keybindings.json") {
            self.keys = crate::keys::load(path);
        } else if name == "platformio.ini" {
            self.find_projects();
        }
    }

    fn tidy(&mut self, id: u32, trim: bool, last: bool) {
        let Some(d) = self.docs.get(&id) else { return };
        let mut edits = vec![];
        if trim {
            for l in 0..d.line_count() {
                let t = d.line_text(l);
                let keep = t.trim_end_matches([' ', '\t']).chars().count();
                let all = t.chars().count();
                if keep < all {
                    edits.push((d.line_start(l) + keep..d.line_start(l) + all, String::new()));
                }
            }
        }
        if last && d.len() > 0 && d.char(d.len() - 1) != Some('\n') {
            edits.push((d.len()..d.len(), "\n".into()));
        }
        self.edit_doc(id, edits);
    }

    /// Edits a document that may be shown anywhere, or nowhere.
    pub fn edit_doc(&mut self, id: u32, edits: Vec<(std::ops::Range<usize>, String)>) {
        for t in self.groups.iter_mut().flat_map(|g| &mut g.tabs) {
            if matches!(&t.body, Body::Text(v) if v.doc == id) {
                t.preview = false;
            }
        }
        self.take_edits(id, edits);
    }

    fn take_edits(&mut self, id: u32, edits: Vec<(std::ops::Range<usize>, String)>) {
        if edits.is_empty() {
            return;
        }
        let Some(d) = self.docs.get_mut(&id).filter(|d| !d.readonly) else { return };
        let sels = self.groups.iter().flat_map(|g| &g.tabs).find_map(|t| match &t.body {
            Body::Text(v) if v.doc == id => Some(v.sels.clone()),
            _ => None,
        });
        let mut v = View::new(id);
        v.sels = sels.unwrap_or(v.sels);
        let moves = v.change_around(d, edits);
        self.follow(id, &moves, None);
        self.changed(id);
        self.redraw();
    }

    pub fn save(&mut self) {
        let (g, t) = (self.group, self.groups[self.group].active);
        let Some(tab) = self.groups[g].tabs.get(t) else { return };
        if let Body::Text(v) = &tab.body {
            let id = v.doc;
            let lang = self.docs.get(&id).map(|d| d.lang.clone()).unwrap_or_default();
            let on = self.settings.lang(&lang, "editor.formatOnSave").as_bool().unwrap_or(false);
            if on && self.docs.get(&id).is_some_and(|d| d.path.is_some() && d.dirty()) {
                return self.format(id, move |app| _ = app.save_doc(id, None));
            }
        }
        self.save_tab(g, t);
    }

    pub fn save_as(&mut self) {
        let Some((id, name)) = self.doc().map(|d| (d.id, d.name.clone())) else { return };
        let start = self.path().and_then(|p| p.parent().map(PathBuf::from)).or(self.folders.first().cloned());
        if let Some(p) = win::save_dialog(self.hwnd, &name, start.as_ref()) {
            self.save_doc(id, Some(p));
        }
    }

    /// `new`: also texts without a file, which asks for a name.
    pub fn save_all(&mut self, new: bool) {
        for g in 0..self.groups.len() {
            for t in 0..self.groups[g].tabs.len() {
                let tab = &self.groups[g].tabs[t];
                if self.is_dirty(tab) && (new || tab.path.is_some()) {
                    self.save_tab(g, t);
                }
            }
        }
    }

    fn autosave(&mut self) {
        let due: Vec<u32> = self.docs.values().filter(|d| d.dirty() && d.path.is_some()).map(|d| d.id).collect();
        for id in due {
            // Never ask from a timer: a file that changed outside waits for a real save.
            let clash = self.docs.get(&id).is_some_and(|d| d.disk_time != d.path.as_ref().and_then(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok()));
            if !clash {
                self.save_doc(id, None);
            }
        }
        let webs: Vec<u32> = self.webs().filter(|w| w.dirty).map(|w| w.id).collect();
        webs.into_iter().for_each(|w| self.save_diagram(w));
    }

    /// Takes over changes other programs made to open files.
    pub fn reload_from_disk(&mut self) {
        let mut stale = vec![];
        for d in self.docs.values() {
            if let Some(p) = &d.path
                && !d.dirty()
                && let Ok(t) = std::fs::metadata(p).and_then(|m| m.modified())
                && d.disk_time != Some(t)
            {
                stale.push((d.id, p.clone(), t));
            }
        }
        for (id, p, t) in stale {
            let Ok(bytes) = std::fs::read(&p) else { continue };
            let (text, encoding) = crate::doc::decode(&bytes);
            let text = text.replace("\r\n", "\n");
            let Some(d) = self.docs.get_mut(&id) else { continue };
            d.disk_time = Some(t);
            d.encoding = encoding;
            let old = d.text.to_string();
            if old == text {
                continue;
            }
            // Only the part that differs, so that carets elsewhere stay.
            let (a, b): (Vec<char>, Vec<char>) = (old.chars().collect(), text.chars().collect());
            let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
            let tail = a[same..].iter().rev().zip(b[same..].iter().rev()).take_while(|(x, y)| x == y).count();
            let new: String = b[same..b.len() - tail].iter().collect();
            self.take_edits(id, vec![(same..a.len() - tail, new)]);
            self.keep_copy(&p, Some(old.into_bytes()), bytes);
            if let Some(d) = self.docs.get_mut(&id) {
                d.mark_saved();
            }
        }
        let webs: Vec<(u32, PathBuf)> = self.groups.iter().flat_map(|g| &g.tabs).filter_map(|t| match &t.body {
            Body::Web(w) if w.kind == WebKind::Diagram && !w.dirty => {
                let p = t.path.clone()?;
                let now = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
                (now.is_some() && now != w.disk_time).then_some((w.id, p))
            }
            _ => None,
        }).collect();
        for (id, _) in webs {
            self.web_message(id, json!({"t": "hello"}));
        }
        let changed = |t: &Tab| match (&t.body, &t.path) {
            (Body::Web(w), Some(p)) if w.kind == WebKind::Office && !w.wait => time_of(p).filter(|t| Some(*t) != w.disk_time).map(|_| (w.id, p.clone())),
            _ => None,
        };
        let changed: Vec<(u32, PathBuf)> = self.groups.iter().flat_map(|g| &g.tabs).filter_map(changed).collect();
        changed.into_iter().for_each(|(id, p)| self.make_office(id, p));
    }

    // --- places ---

    fn remember_place(&mut self) {
        if let (Some(p), Some(v)) = (self.path(), self.view()) {
            let at = v.main().head;
            if self.back.last() != Some(&(p.clone(), at)) {
                self.back.push((p, at));
                self.forward.clear();
            }
            if self.back.len() > 60 {
                self.back.remove(0);
            }
        }
    }

    pub fn navigate(&mut self, back: bool) {
        let from = if back { &mut self.back } else { &mut self.forward };
        let Some((path, at)) = from.pop() else { return };
        let now = self.path().zip(self.view().map(|v| v.main().head));
        let (b, f) = (self.back.clone(), self.forward.clone());
        self.open_at(&path, None, false);
        (self.back, self.forward) = (b, f);
        if let Some(n) = now {
            if back { self.forward.push(n) } else { self.back.push(n) }
        }
        self.select(Sel::at(at), true);
    }

    /// Puts the caret somewhere and shows it.
    pub fn select(&mut self, s: Sel, middle: bool) {
        let gi = self.group;
        let g = &mut self.groups[gi];
        if let Some(Tab { body: Body::Text(v), .. }) = g.tabs.get_mut(g.active)
            && let Some(d) = self.docs.get(&v.doc)
        {
            v.set(s);
            v.clamp(d);
            v.unfold_carets(d);
            g.reveal = Some(middle);
        }
        self.wake_caret();
        self.redraw();
    }

    /// Goes to a zero-based line and char.
    pub fn go_to(&mut self, line: usize, col: usize) {
        if let Some(d) = self.doc() {
            let line = line.min(d.line_count() - 1);
            let at = (d.line_start(line) + col).min(d.line_end(line));
            self.select(Sel::at(at), true);
        }
    }

    pub fn go_location(&mut self, l: &lsp::Location) {
        self.open_at(&l.path, None, false);
        if let Some(d) = self.doc() {
            let at = d.from_lsp(l.line, l.col);
            self.select(Sel::at(at), true);
        }
    }

    /// Applies edits of a language server to open and closed files.
    pub fn apply_file_edits(&mut self, all: lsp::FileEdits) {
        let mut files = 0;
        for (path, edits) in all {
            files += 1;
            let open = self.docs.values().find(|d| d.path.as_ref().is_some_and(|p| lsp::same_path(p, &path))).map(|d| d.id);
            let id = match open {
                Some(id) => id,
                None => {
                    let id = self.new_id();
                    let Ok(d) = Doc::load(id, &path) else { continue };
                    self.docs.insert(id, d);
                    id
                }
            };
            let Some(d) = self.docs.get(&id) else { continue };
            let list = edits.into_iter().map(|(a, b, t)| (d.from_lsp(a.0, a.1)..d.from_lsp(b.0, b.1), t)).collect();
            self.edit_doc(id, list);
            if open.is_none() {
                self.save_doc(id, None);
                self.docs.remove(&id);
            }
        }
        if files > 1 {
            self.note(&format!("Changed {files} files"));
        }
    }

    pub fn format(&mut self, id: u32, done: impl FnOnce(&mut App) + Send + 'static) {
        let Some(d) = self.docs.get(&id) else { return };
        if ["xml", "xsl"].contains(&d.lang.as_str()) {
            let tab = if d.spaces { " ".repeat(d.tab as usize) } else { "\t".into() };
            let old = d.text.to_string();
            match crate::xml::format(&old, &tab) {
                Some(new) => self.edit_doc(id, line_edits(&old, &new)),
                None => self.note("Not formatted: the tags of this XML don't fit together"),
            }
            return done(self);
        }
        // VS Code's own HTML formatter leaves texts that are spread over several lines.
        let html = d.lang == "html";
        let done = move |app: &mut App| {
            if html {
                app.tidy_html(id);
            }
            done(app)
        };
        let Some(d) = self.docs.get(&id) else { return };
        let Some(path) = d.path.clone().or_else(|| Some(PathBuf::from(&d.name))) else { return };
        let root = self.root_for(&path);
        let version = d.version;
        let Some(c) = crate::tools::formatter(&d.lang, &path, &root, &self.data, &self.settings) else {
            let done = std::cell::Cell::new(Some(done));
            let slot = Rc::new(done);
            let s2 = slot.clone();
            if !self.ask_format(id, move |app| {
                if let Some(f) = s2.take() {
                    f(app)
                }
            }) && let Some(f) = slot.take()
            {
                f(self);
            }
            return;
        };
        let text = d.text.to_string();
        bg::run(
            move || bg::output(c, Some(text.as_bytes())),
            move |app, out| {
                match out {
                    Ok(new) => {
                        let new = String::from_utf8_lossy(&new).replace("\r\n", "\n");
                        if let Some(d) = app.docs.get(&id)
                            && d.version == version
                            && !new.trim().is_empty()
                        {
                            let old = d.text.to_string();
                            app.edit_doc(id, line_edits(&old, &new));
                        }
                    }
                    Err(e) => app.note(&format!("Not formatted: {}", e.lines().next().unwrap_or(""))),
                }
                done(app);
            },
        );
    }

    fn tidy_html(&mut self, id: u32) {
        let max = self.settings.num("html.format.wrapLineLength", 120.0) as usize;
        let Some(old) = self.docs.get(&id).map(|d| d.text.to_string()) else { return };
        let new = crate::html::tidy(&old, max);
        self.edit_doc(id, line_edits(&old, &new));
    }

    // --- folders ---

    pub fn open_folder(&mut self, folders: Vec<PathBuf>, workspace: Option<PathBuf>) {
        let before = (self.layout_key(), self.layout());
        if !self.close_all() {
            return;
        }
        if !before.0.is_empty() {
            self.keep_layout(before.0, before.1);
        }
        self.clients.clear();
        self.server_failed.clear();
        let folders: Vec<PathBuf> = folders.into_iter().filter(|f| f.is_dir()).collect();
        self.files = Files::default();
        self.files.open.extend(folders.iter().cloned());
        self.folders = folders;
        self.workspace = workspace;
        if let Some(r) = self.workspace.clone().or(self.folders.first().cloned()) {
            self.recent.retain(|x| !lsp::same_path(x, &r));
            self.recent.insert(0, r);
            self.recent.truncate(30);
        }
        self.search = SearchState { no_replace: self.search.no_replace, ..Default::default() };
        self.media = crate::media::Media { job: self.media.job.take(), looking: self.media.looking, ..Default::default() };
        self.folders_changed();
        self.load_settings();
        match self.side {
            // Another project was chosen: now its files matter.
            None | Some(Side::Projects) => self.side = Some(Side::Files),
            Some(Side::Media) => self.load_media(),
            _ => {}
        }
        let key = self.layout_key();
        if let Some((_, l)) = self.layouts.iter().find(|l| l.0 == key).cloned() {
            self.open_layout(&l);
            self.shown();
        }
    }

    fn folders_changed(&mut self) {
        self.names = None;
        (self.repos, self.repo, self.log) = (vec![], 0, vec![]);
        (self.git_kinds, self.git_dirs) = Default::default();
        (self.git_ignored, self.git_unpushed) = Default::default();
        self.timeline.path = None;
        self.refresh_tree();
        self.start_watching();
        self.git_refresh();
        self.find_projects();
        let t = self.title();
        win::set_title(self.hwnd, &t);
        self.later(Later::Session, 1000);
        self.redraw();
    }

    pub fn title(&self) -> String {
        match (&self.workspace, self.folders.first()) {
            (Some(w), _) => format!("{} (Workspace)", file_name(w).trim_end_matches(".code-workspace")),
            (None, Some(f)) => file_name(f),
            _ => "Code Studio".into(),
        }
    }

    pub fn add_folder(&mut self, f: PathBuf) {
        if self.folders.contains(&f) {
            return;
        }
        self.files.open.insert(f.clone());
        self.folders.push(f);
        if let Some(w) = &self.workspace {
            self.write_workspace(&w.clone());
        }
        self.folders_changed();
    }

    pub fn remove_folder(&mut self, f: &Path) {
        self.folders.retain(|x| x != f);
        if let Some(w) = &self.workspace {
            self.write_workspace(&w.clone());
        }
        self.folders_changed();
    }

    pub fn open_workspace(&mut self, file: &Path) {
        let Some(v) = std::fs::read(file).ok().and_then(|b| crate::json::parse_bytes(&b)) else { return self.note("The workspace file can't be read") };
        let base = file.parent().unwrap_or(file);
        let folders = v["folders"].as_array().into_iter().flatten().filter_map(|f| f["path"].as_str()).map(|p| std::path::absolute(base.join(p)).unwrap_or_default()).collect();
        self.open_folder(folders, Some(file.into()));
    }

    fn write_workspace(&mut self, file: &Path) {
        // Settings and whatever else is in the file stay.
        let mut v = match std::fs::read(file).map(|b| crate::json::parse_bytes(&b)) {
            Err(_) => json!({}),
            Ok(Some(v)) if v.is_object() => v,
            Ok(_) => return self.note(&format!("{} was not changed: there is a mistake in it", file_name(file))),
        };
        let base = file.parent().unwrap_or(file);
        v["folders"] = self.folders.iter().map(|f| json!({"path": f.strip_prefix(base).map_or_else(|_| bg::show(f), bg::show).replace('\\', "/")})).collect();
        if v["folders"].as_array().is_some_and(|a| a.iter().any(|f| f["path"] == "")) {
            for f in v["folders"].as_array_mut().into_iter().flatten().filter(|f| f["path"] == "") {
                f["path"] = ".".into();
            }
        }
        if let Err(e) = std::fs::write(file, serde_json::to_string_pretty(&v).unwrap_or_default()) {
            self.note(&format!("The workspace was not saved: {e}"));
        }
    }

    pub fn save_workspace_as(&mut self) {
        let name = format!("{}.code-workspace", self.folders.first().map_or("project".into(), |f| file_name(f)));
        if let Some(p) = win::save_dialog(self.hwnd, &name, self.folders.first()) {
            self.write_workspace(&p);
            self.workspace = Some(p);
            self.redraw();
        }
    }

    /// Opens whatever was given on the command line or dropped on the window.
    pub fn open_any(&mut self, p: &Path) {
        if p.is_dir() {
            self.open_folder(vec![p.into()], None);
        } else if p.extension().is_some_and(|e| e == "code-workspace") {
            self.open_workspace(p);
        } else if p.extension().is_some_and(|e| e == "vsix") {
            self.install_vsix(p.into());
        } else {
            self.open(p);
        }
    }

    pub fn refresh_tree(&mut self) {
        fn fill(dir: &Path, depth: u32, open: &HashSet<PathBuf>, out: &mut Vec<Row>) {
            let mut all: Vec<(bool, String, String, PathBuf)> = std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    (!e.file_type().is_ok_and(|t| t.is_dir()), name.to_lowercase(), name, e.path())
                })
                .filter(|e| e.2 != ".git" && e.2 != ".DS_Store" && e.2 != "Thumbs.db")
                .collect();
            all.sort_by(|a, b| (a.0, natural(&a.1)).cmp(&(b.0, natural(&b.1))));
            for (file, _, name, path) in all {
                let dive = !file && open.contains(&path);
                out.push(Row { path: path.clone(), name, depth, dir: !file, root: false });
                if dive {
                    fill(&path, depth + 1, open, out);
                }
            }
        }
        let mut rows = vec![];
        for f in &self.folders {
            rows.push(Row { path: f.clone(), name: file_name(f), depth: 0, dir: true, root: true });
            if self.files.open.contains(f) {
                fill(f, 1, &self.files.open, &mut rows);
            }
        }
        self.files.rows = rows;
        self.redraw();
    }

    pub fn toggle_dir(&mut self, p: &Path) {
        if !self.files.open.remove(p) {
            self.files.open.insert(p.into());
        }
        self.refresh_tree();
    }

    /// Opens the folders above a file and selects it.
    pub fn reveal_file(&mut self, p: &Path) {
        if self.files.edit.is_some() || self.files.sel.as_deref() == Some(p) {
            return;
        }
        let Some(root) = self.folders.iter().find(|f| p.starts_with(f)).cloned() else { return };
        let mut new = false;
        for a in p.ancestors().skip(1).take_while(|a| a.starts_with(&root)) {
            new |= self.files.open.insert(a.into());
        }
        self.files.sel = Some(p.into());
        if new {
            self.refresh_tree();
        }
        self.scroll_to_file();
    }

    pub fn scroll_to_file(&mut self) {
        let Some(i) = self.files.rows.iter().position(|r| Some(&r.path) == self.files.sel.as_ref()) else { return };
        let row = self.px(26.0) as f32;
        let h = self.areas.iter().find(|a| a.1 == Area::Files).map_or(400.0, |a| a.0.h as f32);
        let top = self.scroll.entry(Area::Files).or_default();
        let y = i as f32 * row;
        if y < *top || y + row > *top + h {
            *top = (y - h / 2.0).max(0.0);
        }
    }

    fn start_watching(&mut self) {
        use notify::{EventKind, RecursiveMode, Watcher};
        self.watch = None;
        let waiting: std::sync::Arc<std::sync::Mutex<Vec<PathBuf>>> = Default::default();
        let handler = move |e: Result<notify::Event, notify::Error>| {
            let Ok(e) = e else { return };
            if matches!(e.kind, EventKind::Access(_)) {
                return;
            }
            let quiet = |p: &PathBuf| {
                let s = p.to_string_lossy();
                // Git keeps files of its own there, and some change whenever it is asked for the state.
                if let Some((_, inner)) = s.split_once("\\.git\\") {
                    return inner.ends_with(".lock") || !["HEAD", "MERGE_HEAD", "index", "packed-refs", "config", "refs\\"].iter().any(|x| inner == *x || x.ends_with('\\') && inner.starts_with(x));
                }
                // Builds write thousands of files that nobody looks at here.
                ["\\node_modules\\", "\\target\\", "\\.pio\\"].iter().any(|x| s.contains(x))
            };
            let paths: Vec<PathBuf> = e.paths.into_iter().filter(|p| !quiet(p)).collect();
            if paths.is_empty() {
                return;
            }
            let mut w = waiting.lock().unwrap();
            let first = w.is_empty();
            if w.len() < 1000 {
                w.extend(paths);
            }
            if first {
                let waiting = waiting.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(300));
                    let all = std::mem::take(&mut *waiting.lock().unwrap());
                    bg::post(move |app| app.files_changed(all));
                });
            }
        };
        let Ok(mut w) = notify::recommended_watcher(handler) else { return };
        for f in &self.folders {
            let _ = w.watch(f, RecursiveMode::Recursive);
        }
        self.watch = Some(w);
    }

    pub fn files_changed(&mut self, paths: Vec<PathBuf>) {
        let git_only = paths.iter().all(|p| p.components().any(|c| c.as_os_str() == ".git"));
        if !git_only {
            self.reload_from_disk();
            if self.files.edit.is_none() {
                let known: HashSet<&PathBuf> = self.files.rows.iter().map(|r| &r.path).collect();
                let new_or_gone = paths.iter().any(|p| known.contains(p) != p.exists() && p.parent().is_some_and(|d| self.files.open.contains(d)));
                if new_or_gone {
                    self.refresh_tree();
                }
            }
            self.names = None;
        }
        if self.active {
            self.later(Later::Git, 500);
        }
    }

    pub fn activated(&mut self, on: bool) {
        self.active = on;
        if on {
            self.reload_from_disk();
            self.later(Later::Git, 200);
        } else if self.settings.str("files.autoSave", "off") == "onWindowChange" || self.settings.str("files.autoSave", "off") == "onFocusChange" {
            self.autosave();
        }
        self.menu = None;
        self.tip = None;
        self.wake_caret();
        self.redraw();
    }

    pub fn finish_name(&mut self) {
        let Some(e) = self.files.edit.take() else { return };
        let name = self.inputs.get(&Field::FileName).map(Input::get).unwrap_or_default();
        let name = name.trim();
        self.focus = Focus::Files;
        if name.is_empty() {
            return self.refresh_tree();
        }
        let to = e.dir.join(name.replace('/', "\\"));
        let done = match &e.old {
            Some(old) if *old == to => Ok(()),
            // Only the case changes: on Windows the "other" file is this one.
            Some(old) if to.exists() && !lsp::same_path(old, &to) => Err(format!("{name} exists already")),
            Some(old) => std::fs::rename(old, &to).map_err(|e| e.to_string()),
            None if to.exists() => Err(format!("{name} exists already")),
            None if e.folder => std::fs::create_dir_all(&to).map_err(|e| e.to_string()),
            None => to.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&to, "")).map_err(|e| e.to_string()),
        };
        if let Err(e) = done {
            self.note(&e);
            return self.refresh_tree();
        }
        if let Some(old) = &e.old {
            self.moved(old, &to);
        }
        self.files.sel = Some(to.clone());
        self.names = None;
        self.refresh_tree();
        if e.old.is_none() && !e.folder {
            self.open(&to);
        }
        self.later(Later::Git, 300);
    }

    /// Open tabs follow a file or folder that got another name.
    fn moved(&mut self, old: &Path, new: &Path) {
        let to = |p: &Path| p.strip_prefix(old).ok().map(|rest| if rest.as_os_str().is_empty() { new.to_path_buf() } else { new.join(rest) });
        let mut docs = vec![];
        for t in self.groups.iter_mut().flat_map(|g| &mut g.tabs) {
            if let Some(p) = t.path.as_deref().and_then(to) {
                t.title = file_name(&p);
                if let Body::Text(v) = &t.body {
                    docs.push((v.doc, p.clone()));
                }
                t.path = Some(p);
            }
        }
        for (id, p) in docs {
            self.server_close(id);
            if let Some(d) = self.docs.get_mut(&id) {
                d.name = file_name(&p);
                d.path = Some(p);
            }
            self.setup_doc(id);
        }
        let open: Vec<PathBuf> = self.files.open.iter().filter_map(|p| to(p)).collect();
        self.files.open.extend(open);
    }

    pub fn move_file(&mut self, from: &Path, dir: &Path) {
        if from.parent() == Some(dir) || dir.starts_with(from) {
            return;
        }
        let to = dir.join(file_name(from));
        if to.exists() {
            return self.note(&format!("{} exists already in {}", file_name(from), file_name(dir)));
        }
        match std::fs::rename(from, &to) {
            Ok(()) => {
                self.moved(from, &to);
                self.files.open.insert(dir.into());
                self.files.sel = Some(to);
            }
            Err(e) => self.note(&format!("Not moved: {e}")),
        }
        self.refresh_tree();
        self.later(Later::Git, 300);
    }

    pub fn paste_file(&mut self, dir: &Path) {
        let Some((from, cut)) = self.files.cut.clone() else { return };
        if cut {
            self.files.cut = None;
            return self.move_file(&from, dir);
        }
        let mut to = dir.join(file_name(&from));
        let (stem, ext) = (from.file_stem().unwrap_or_default().to_string_lossy().into_owned(), from.extension().map_or(String::new(), |e| format!(".{}", e.to_string_lossy())));
        let mut n = 1;
        while to.exists() {
            to = dir.join(if n == 1 { format!("{stem} copy{ext}") } else { format!("{stem} copy {n}{ext}") });
            n += 1;
        }
        fn copy(a: &Path, b: &Path) -> std::io::Result<()> {
            if a.is_dir() {
                std::fs::create_dir_all(b)?;
                for e in std::fs::read_dir(a)? {
                    let e = e?;
                    copy(&e.path(), &b.join(e.file_name()))?;
                }
                return Ok(());
            }
            std::fs::copy(a, b).map(|_| ())
        }
        if to.starts_with(&from) && from.is_dir() {
            return self.note("A folder can't be copied into itself");
        }
        self.files.sel = Some(to.clone());
        bg::run(
            move || copy(&from, &to),
            |app, r| {
                if let Err(e) = r {
                    app.note(&format!("Not copied: {e}"));
                }
                app.refresh_tree();
            },
        );
    }

    pub fn delete_file(&mut self, p: &Path) {
        if self.folders.iter().any(|f| f == p) {
            return self.remove_folder(&p.to_path_buf());
        }
        if win::ask(self.hwnd, &format!("Delete {}?", file_name(p)), "You can get it back from the Recycle Bin.", false) != Some(true) {
            return;
        }
        if !win::recycle(self.hwnd, p) {
            return self.note(&format!("{} was not deleted", file_name(p)));
        }
        for g in (0..self.groups.len()).rev() {
            for t in (0..self.groups.get(g).map_or(0, |g| g.tabs.len())).rev() {
                let Some(tab) = self.groups.get(g).and_then(|g| g.tabs.get(t)) else { continue };
                if tab.path.as_ref().is_some_and(|x| x.starts_with(p)) && !self.is_dirty(tab) {
                    self.close_tab(g, t);
                }
            }
        }
        self.files.sel = p.parent().map(Into::into);
        self.focus = Focus::Files;
        self.names = None;
        self.refresh_tree();
        self.later(Later::Git, 300);
    }

    pub fn start_name(&mut self, old: Option<PathBuf>, folder: bool) {
        if self.folders.is_empty() {
            return self.run("workbench.action.files.openFolder");
        }
        self.side = Some(Side::Files);
        let dir = match &old {
            Some(o) => o.parent().unwrap_or(o).to_path_buf(),
            None => match &self.files.sel {
                Some(s) if s.is_dir() => s.clone(),
                Some(s) => s.parent().unwrap_or(s).to_path_buf(),
                None => self.folders[0].clone(),
            },
        };
        let dir = if self.folders.iter().any(|f| dir.starts_with(f)) { dir } else { self.folders[0].clone() };
        if old.is_none() {
            self.files.open.insert(dir.clone());
            self.refresh_tree();
        }
        let name = old.as_deref().map(file_name).unwrap_or_default();
        let mut i = Input::of(&name);
        if !old.as_ref().is_some_and(|o| o.is_dir())
            && let Some(dot) = name.rfind('.').filter(|d| *d > 0)
        {
            i.caret = name[..dot].chars().count();
        }
        self.inputs.insert(Field::FileName, i);
        self.files.edit = Some(NameEdit { dir, old, folder });
        self.focus = Focus::Field(Field::FileName);
        self.wake_caret();
        self.redraw();
    }

    // --- git ---

    pub fn git_refresh(&mut self) {
        if self.folders.is_empty() {
            return;
        }
        if self.git_busy {
            self.git_again = true;
            return;
        }
        self.git_busy = true;
        let folders = self.folders.clone();
        bg::run(
            move || {
                let mut roots: Vec<PathBuf> = vec![];
                for r in folders.iter().flat_map(|f| git::find(f)) {
                    if !roots.contains(&r) {
                        roots.push(r);
                    }
                }
                roots.iter().filter_map(|r| git::status(r).ok()).collect::<Vec<_>>()
            },
            |app, repos| {
                app.git_busy = false;
                if app.repos != repos {
                    let index_changed = app.repos.iter().map(|r| (&r.staged, &r.branch)).ne(repos.iter().map(|r| (&r.staged, &r.branch)));
                    app.repo = app.repo.min(repos.len().saturating_sub(1));
                    app.repos = repos;
                    app.git_colors();
                    app.later(Later::Timeline, 200);
                    if index_changed {
                        app.docs.keys().copied().collect::<Vec<_>>().into_iter().for_each(|d| app.load_committed(d));
                    }
                    app.redraw();
                }
                if app.side == Some(Side::Git) {
                    app.load_log();
                }
                if std::mem::take(&mut app.git_again) {
                    app.later(Later::Git, 500);
                }
            },
        );
    }

    fn git_colors(&mut self) {
        (self.git_kinds, self.git_dirs) = Default::default();
        (self.git_ignored, self.git_unpushed) = Default::default();
        for r in &self.repos {
            self.git_ignored.extend(r.ignored.iter().map(|p| path_key(&r.root.join(p.trim_end_matches('/')))));
            self.git_unpushed.extend(r.unpushed.iter().map(|p| path_key(&r.root.join(p))));
            for c in r.staged.iter().chain(&r.changes).chain(&r.conflicts) {
                let p = r.root.join(&c.path);
                for a in p.ancestors().skip(1).take_while(|a| a.starts_with(&r.root)) {
                    self.git_dirs.entry(path_key(a)).or_insert(c.kind);
                }
                self.git_kinds.insert(path_key(&p), c.kind);
            }
        }
    }

    pub fn load_log(&mut self) {
        let Some(root) = self.repos.get(self.repo).map(|r| r.root.clone()) else { return };
        self.auto_fetch(&root);
        let all = self.log_all;
        bg::run(
            move || {
                let log = git::log(&root, None, all);
                (git::lanes(&log), log, root)
            },
            move |app, (graph, log, root)| {
                if app.repos.get(app.repo).is_some_and(|r| r.root == root) && app.log_all == all {
                    (app.graph, app.log) = (graph, log);
                    app.redraw();
                }
            },
        );
    }

    /// Asks the server now and then what others pushed, for those who want that.
    fn auto_fetch(&mut self, root: &Path) {
        let set = self.settings.get("git.autofetch");
        if !(*set == true || *set == "all") {
            return;
        }
        let every = self.settings.num("git.autofetchPeriod", 180.0).max(60.0);
        if self.fetched.is_some_and(|t| t.elapsed().as_secs_f32() < every) {
            return;
        }
        self.fetched = Some(Instant::now());
        let root = root.to_path_buf();
        bg::run(
            move || git::fetch_quietly(&root),
            |app, new| {
                if new {
                    app.git_refresh();
                }
            },
        );
    }

    /// Runs a git command in the current repository and shows what went wrong.
    pub fn git(&mut self, what: &str, args: &[&str]) {
        let Some(root) = self.repos.get(self.repo).map(|r| r.root.clone()) else { return self.note("There is no Git repository here") };
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        if self.git_is_locked() {
            return;
        }
        self.git_task = Some(what.into());
        self.git_locked = true;
        self.redraw();
        let what = what.to_string();
        bg::run(
            move || git::git(&root, &args.iter().map(|a| a.as_str()).collect::<Vec<_>>()),
            move |app, r| {
                (app.git_task, app.git_locked) = (None, false);
                if let Err(e) = r {
                    app.note(&format!("{what}: {e}"));
                }
                app.reload_from_disk();
                app.git_refresh();
                app.redraw();
            },
        );
    }

    /// Whether a Git command is at work, which is then said.
    pub fn git_is_locked(&mut self) -> bool {
        if self.git_locked {
            let what = self.git_task.clone().unwrap_or("Git".into());
            self.note(&format!("{what} is still running"));
        }
        self.git_locked
    }

    pub fn nothing_to_commit(&self) -> bool {
        self.repos.get(self.repo).is_none_or(|r| r.staged.is_empty() && r.changes.is_empty() && r.conflicts.is_empty() && !r.merging)
    }

    pub fn commit(&mut self) {
        if self.git_is_locked() {
            return;
        }
        let Some(r) = self.repos.get(self.repo) else { return };
        let text = self.inputs.get(&Field::Commit).map(Input::get).unwrap_or_default();
        if !r.conflicts.is_empty() {
            return self.note("Resolve and stage the merge conflicts first");
        }
        if r.staged.is_empty() && r.changes.is_empty() && !r.merging {
            return self.note("There is nothing to commit");
        }
        if text.trim().is_empty() && !r.merging {
            self.focus = Focus::Field(Field::Commit);
            return self.note("Write a message for the commit first");
        }
        let all = r.staged.is_empty() && !r.merging;
        if all && !self.settings.bool("git.enableSmartCommit", false) && win::ask(self.hwnd, "Nothing is staged. Commit all changes?", "", false) != Some(true) {
            return;
        }
        let root = r.root.clone();
        self.save_all(false);
        self.git_task = Some("Commit".into());
        self.git_locked = true;
        self.redraw();
        bg::run(
            move || {
                if all {
                    git::git(&root, &["add", "-A"])?;
                }
                if text.trim().is_empty() { git::git(&root, &["commit", "--no-edit"]) } else { git::git_input(&root, &["commit", "-F", "-"], Some(text.as_bytes())) }
            },
            |app, r| {
                (app.git_task, app.git_locked) = (None, false);
                match r {
                    Ok(_) => _ = app.inputs.remove(&Field::Commit),
                    Err(e) => app.note(&format!("Commit: {e}")),
                }
                app.git_refresh();
                app.redraw();
            },
        );
    }

    /// Pull and push, or publish a branch that is not on the server yet.
    pub fn sync(&mut self) {
        if self.git_is_locked() {
            return;
        }
        let Some(r) = self.repos.get(self.repo) else { return };
        if r.upstream.is_none() {
            return self.publish();
        }
        let root = r.root.clone();
        self.git_task = Some("Sync".into());
        self.git_locked = true;
        self.redraw();
        bg::run(
            move || {
                git::git(&root, &["pull", "--no-edit"])?;
                git::git(&root, &["push"])
            },
            |app, r| {
                (app.git_task, app.git_locked) = (None, false);
                if let Err(e) = r {
                    app.note(&format!("Sync: {e}"));
                }
                app.reload_from_disk();
                app.git_refresh();
                app.redraw();
            },
        );
    }

    pub fn publish(&mut self) {
        if self.git_is_locked() {
            return;
        }
        let Some(root) = self.repos.get(self.repo).map(|r| r.root.clone()) else { return };
        let remotes = git::git(&root, &["remote"]).unwrap_or_default();
        match remotes.lines().find(|r| *r == "origin").or(remotes.lines().next()) {
            Some(r) => self.publish_to(root, r.into()),
            None if bg::which("gh").is_some() => {
                let items = vec![Item::new("New Private Repository on GitHub", "only you see it", 0xea75).data("private"), Item::new("New Public Repository on GitHub", "everybody sees it", 0xeb01).data("public"), Item::new("An Address…", "of an empty repository somewhere else", 0xea62)];
                self.pick("Where this project goes", items, move |app, i| if i.data.is_empty() { app.publish_to_address() } else { app.look_before_github(vec![root.clone()], i.data == "private") });
            }
            None => self.publish_to_address(),
        }
    }

    fn publish_to_address(&mut self) {
        self.ask_text("Address of the remote repository", "", |app, url| {
                let Some(root) = app.repos.get(app.repo).map(|r| r.root.clone()) else { return };
                match git::git(&root, &["remote", "add", "origin", "--", url.trim()]) {
                    Ok(_) => app.publish_to(root, "origin".into()),
                    Err(e) => app.note(&e),
                }
            });
    }

    pub fn discard(&mut self, list: Vec<git::Change>) {
        let Some(root) = self.repos.get(self.repo).map(|r| r.root.clone()) else { return };
        let q = if let [one] = &list[..] { format!("Discard the changes in {}?", one.path) } else { format!("Discard the changes in {} files?", list.len()) };
        if list.is_empty() || win::ask(self.hwnd, &q, "This can't be undone. New files go to the Recycle Bin.", false) != Some(true) {
            return;
        }
        let (new, old): (Vec<_>, Vec<_>) = list.into_iter().partition(|c| c.kind == git::Kind::Untracked);
        for c in new {
            win::recycle(self.hwnd, &root.join(c.path));
        }
        if old.is_empty() {
            return self.later(Later::Git, 100);
        }
        let mut args = vec!["restore", "--worktree", "--"];
        args.extend(old.iter().map(|c| c.path.as_str()));
        self.git("Discard", &args);
    }

    /// Shows what changed in a file. `staged` compares the index with the last commit.
    pub fn open_change(&mut self, c: &git::Change, staged: bool, preview: bool) {
        let Some(root) = self.repos.get(self.repo).map(|r| r.root.clone()) else { return };
        let path = root.join(&c.path);
        if matches!(c.kind, git::Kind::Untracked | git::Kind::Conflict) {
            return self.open_at(&path, None, preview);
        }
        let name = file_name(&path);
        let old = c.from.clone().unwrap_or(c.path.clone());
        if is_visual(&name) {
            let left = git::bytes(&root, if staged { "HEAD" } else { "" }, &old);
            let right = if staged { git::bytes(&root, "", &c.path) } else { std::fs::read(&path).ok() };
            let names = if staged { ("Last commit", "Staged") } else { ("Before", "Now") };
            let title = format!("{name} ({})", if staged { "Staged" } else { "Changes" });
            return self.open_versions(Versions { title, name, left, right, names: (names.0.into(), names.1.into()), file: Some(path) }, preview);
        }
        let left = git::show(&root, if staged { "HEAD" } else { "" }, &old).unwrap_or_default();
        let right = if staged { git::show(&root, "", &c.path) } else { std::fs::read(&path).ok().map(|b| crate::doc::decode(&b).0) }.unwrap_or_default();
        self.open_diff(&format!("{name} ({})", if staged { "Staged" } else { "Changes" }), &name, &left, &right, Some(path), preview);
    }

    pub fn open_commit_file(&mut self, hash: &str, c: &git::Change) {
        let Some(root) = self.repos.get(self.repo).map(|r| r.root.clone()) else { return };
        let name = file_name(Path::new(&c.path));
        if is_visual(&name) {
            let (left, right) = (git::bytes(&root, &format!("{hash}^"), &c.path), git::bytes(&root, hash, &c.path));
            return self.open_versions(Versions { title: format!("{name} ({hash})"), name, left, right, names: (format!("Before {hash}"), hash.into()), file: Some(root.join(&c.path)) }, true);
        }
        let left = git::show(&root, &format!("{hash}^"), &c.path).unwrap_or_default();
        let right = git::show(&root, hash, &c.path).unwrap_or_default();
        self.open_diff(&format!("{name} ({hash})"), &name, &left, &right, Some(root.join(&c.path)), true);
    }

    /// Compares versions of a diagram or picture, the way that was chosen last.
    fn open_versions(&mut self, v: Versions, preview: bool) {
        let v = Rc::new(v);
        if !self.as_picture && !is_picture(&v.name) {
            return self.text_versions(&v, preview);
        }
        let app = self.drawio();
        let c = |k: &str| crate::theme::over(self.color(k), self.color("editor.background"));
        let colors = [c("editor.background"), c("foreground"), c("panel.border")];
        let id = self.new_id();
        web::open(id, self.hwnd, &self.data, web::Page::Compare { app, colors }, rect(0, 0, 10, 10));
        let g = self.group;
        // The same comparison again gives a fresh look at it.
        if let Some(i) = self.groups[g].tabs.iter().position(|t| t.title == v.title) {
            self.drop_tab(g, i);
            let n = self.groups[g].tabs.len();
            self.groups[g].active = self.groups[g].active.min(n.saturating_sub(1));
        }
        self.add_tab(Tab { path: v.file.clone(), title: v.title.clone(), preview, body: Body::Web(WebTab { versions: Some(v), ..WebTab::new(id, WebKind::Compare) }) });
    }

    fn text_versions(&mut self, v: &Rc<Versions>, preview: bool) {
        let text = |b: &Option<Vec<u8>>| b.as_ref().map(|b| crate::doc::decode(b).0.replace("\r\n", "\n")).unwrap_or_default();
        self.open_diff(&v.title, &v.name, &text(&v.left), &text(&v.right), v.file.clone(), preview);
        if let Some(Tab { body: Body::Diff(d), .. }) = self.tab_mut() {
            d.versions = Some(v.clone());
        }
    }

    /// The versions the active tab compares, and whether they can also be read as text.
    pub fn versions(&self, g: usize) -> Option<(Rc<Versions>, bool)> {
        let g = self.groups.get(g)?;
        let v = match &g.tabs.get(g.active)?.body {
            Body::Diff(d) => d.versions.clone(),
            Body::Web(w) => w.versions.clone(),
            _ => None,
        }?;
        let text = !is_picture(&v.name);
        Some((v, text))
    }

    /// Text or picture.
    pub fn swap_versions(&mut self) {
        let Some((v, true)) = self.versions(self.group) else { return };
        self.as_picture = matches!(self.tab(), Some(Tab { body: Body::Diff(_), .. }));
        let g = self.group;
        let (t, preview) = (self.groups[g].active, self.tab().is_some_and(|t| t.preview));
        self.drop_tab(g, t);
        self.groups[g].active = t.saturating_sub(1);
        if self.as_picture {
            let v = Versions { title: v.title.clone(), name: v.name.clone(), left: v.left.clone(), right: v.right.clone(), names: v.names.clone(), file: v.file.clone() };
            self.open_versions(v, preview);
        } else {
            self.text_versions(&v, preview);
        }
    }

    pub fn open_diff(&mut self, title: &str, name: &str, left: &str, right: &str, file: Option<PathBuf>, preview: bool) {
        let make = |app: &mut App, text: &str| {
            let mut d = Doc::new(0, name, text);
            d.readonly = true;
            let lang = app.index.language_of(name, &d.line_text(0), app.settings.get("files.associations"));
            d.set_language(&lang, &mut app.reg, &app.index);
            d
        };
        let (l, r) = (make(self, left), make(self, right));
        let (a, b) = (l.text.to_string(), r.text.to_string());
        let diff = similar::TextDiff::configure().algorithm(similar::Algorithm::Patience).timeout(Duration::from_millis(500)).diff_lines(&a, &b);
        let mut rows = vec![];
        let mut first = None;
        for op in diff.ops() {
            let (tag, o, n) = op.as_tag_tuple();
            let same = tag == similar::DiffTag::Equal;
            if !same && first.is_none() {
                first = Some(rows.len());
            }
            for i in 0..o.len().max(n.len()) {
                rows.push(((i < o.len()).then(|| o.start + i), (i < n.len()).then(|| n.start + i), !same));
            }
        }
        let top = first.map_or(0.0, |f| (f as f32 - 5.0).max(0.0) * self.cfg.line as f32);
        let g = &mut self.groups[self.group];
        if let Some(i) = g.tabs.iter().position(|t| t.title == title && matches!(t.body, Body::Diff(_))) {
            g.active = i;
            g.tabs[i].body = Body::Diff(Box::new(DiffTab { left: l, right: r, rows, top, across: 0.0, file, versions: None }));
            return self.shown();
        }
        self.add_tab(Tab { body: Body::Diff(Box::new(DiffTab { left: l, right: r, rows, top, across: 0.0, file: file.clone(), versions: None })), path: file, title: title.into(), preview });
    }

    pub fn resolve_conflict(&mut self, c: git::Conflict, ours: bool, theirs: bool) {
        self.edit(|v, d, _, _| {
            let part = |a: usize, b: usize| d.slice(d.line_start(a)..d.line_start(b));
            let mut new = String::new();
            if ours {
                new += &part(c.start + 1, c.base.unwrap_or(c.middle));
            }
            if theirs {
                new += &part(c.middle + 1, c.end);
            }
            let end = if c.end + 1 < d.line_count() { d.line_start(c.end + 1) } else { d.len() };
            v.change(d, vec![(d.line_start(c.start)..end, new)], false)
        });
    }

    // --- terminals ---

    pub fn shell(&self) -> (String, Vec<String>, String) {
        let which = self.settings.str("terminal.integrated.defaultProfile.windows", "PowerShell");
        let git_bash = || {
            let git = PathBuf::from(bg::which("git")?);
            git.ancestors().map(|a| a.join("bin/bash.exe")).find(|p| p.is_file())
        };
        match which {
            "Command Prompt" => ("cmd.exe".into(), vec![], "cmd".into()),
            "Git Bash" if git_bash().is_some() => (format!("\"{}\"", bg::show(&git_bash().unwrap_or_default())), vec!["--login".into(), "-i".into()], "bash".into()),
            _ => match bg::which("pwsh").filter(|_| which != "Windows PowerShell") {
                Some(p) => (format!("\"{p}\""), vec!["-NoLogo".into()], "pwsh".into()),
                None => ("powershell.exe".into(), vec!["-NoLogo".into()], "powershell".into()),
            },
        }
    }

    fn term_env(&self) -> HashMap<String, String> {
        let mut env = HashMap::from([("TERM_PROGRAM".to_string(), "vscode".to_string()), ("COLORTERM".into(), "truecolor".into())]);
        for (k, v) in self.settings.trusted("terminal.integrated.env.windows").as_object().into_iter().flatten() {
            let Some(v) = v.as_str() else { continue };
            let mut out = String::new();
            let mut rest = v;
            while let Some(i) = rest.find("${env:") {
                out += &rest[..i];
                let end = rest[i..].find('}').map_or(rest.len(), |e| i + e);
                out += &std::env::var(&rest[(i + 6).min(end)..end]).unwrap_or_default();
                rest = rest.get(end + 1..).unwrap_or("");
            }
            env.insert(k.clone(), out + rest);
        }
        if let Some(c) = crate::tools::conda(&self.settings) {
            let key = env.keys().find(|k| k.eq_ignore_ascii_case("PATH")).cloned().unwrap_or("PATH".into());
            let old = env.get(&key).cloned().or_else(|| std::env::var("PATH").ok()).unwrap_or_default();
            // First, because other environments on the PATH have an "activate" too.
            env.insert(key, format!("{c};{old}"));
        }
        env
    }

    pub fn new_terminal(&mut self, dir: Option<PathBuf>) {
        let (program, args, title) = self.shell();
        let dir = dir.or(self.folders.first().cloned()).or_else(|| std::env::var_os("USERPROFILE").map(Into::into));
        self.start_terminal(term::Start { program, args, dir, env: self.term_env(), title, task: None });
    }

    /// Runs a command in a terminal of its own.
    pub fn run_task(&mut self, name: &str, command: &str, dir: PathBuf) {
        self.run_task_with(name, command, dir, &[]);
    }

    pub fn run_task_with(&mut self, name: &str, command: &str, dir: PathBuf, more: &[(&str, String)]) {
        self.save_all(false);
        self.terms.retain(|t| t.task.as_deref() != Some(name));
        let mut env = self.term_env();
        env.insert("PYTHONIOENCODING".into(), "utf-8".into());
        // TeX would break its messages, and the file names in them, after 79 characters.
        env.insert("max_print_line".into(), "10000".into());
        env.extend(more.iter().map(|(k, v)| (k.to_string(), v.clone())));
        let args = vec!["/d".into(), "/s".into(), "/c".into(), format!("\"{command}\"")];
        self.start_terminal(term::Start { program: "cmd.exe".into(), args, dir: Some(dir), env, title: name.into(), task: Some(name.into()) });
    }

    fn start_terminal(&mut self, s: term::Start) {
        let id = self.new_id();
        let size = self.terms.last().map_or(term::Size { cols: 120, rows: 15 }, |t| t.size);
        match Terminal::start(id, s, size) {
            Ok(t) => {
                self.terms.push(t);
                self.term = self.terms.len() - 1;
                self.panel = Some(Panel::Terminal);
                self.focus = Focus::Terminal;
            }
            Err(e) => self.note(&format!("The terminal did not start: {e}")),
        }
        self.redraw();
    }

    pub fn close_terminal(&mut self, i: usize) {
        if i < self.terms.len() {
            self.terms.remove(i);
            if self.term >= i {
                self.term = self.term.saturating_sub(1);
            }
            if self.terms.is_empty() {
                self.panel = None;
                self.focus = Focus::Editor;
            }
            self.redraw();
        }
    }

    pub fn terminal_changed(&mut self, id: u32) {
        if self.panel == Some(Panel::Terminal) && self.terms.get(self.term).is_some_and(|t| t.id == id) {
            match self.areas.iter().find(|a| a.1 == Area::Terminal) {
                Some((r, _)) => win::invalidate(self.hwnd, Some(*r)),
                None => self.redraw(),
            }
        }
    }

    pub fn terminal_title(&mut self, id: u32, title: String) {
        if let Some(t) = self.terms.iter_mut().find(|t| t.id == id && t.task.is_none()) {
            let short = title.rsplit(['\\', '/']).next().unwrap_or(&title).trim_end_matches(".exe").to_string();
            if !short.trim().is_empty() {
                t.title = short;
                self.redraw();
            }
        }
    }

    pub fn terminal_ended(&mut self, id: u32, code: i32) {
        let Some(i) = self.terms.iter().position(|t| t.id == id) else { return };
        if self.terms[i].task.is_none() {
            return self.close_terminal(i);
        }
        self.terms[i].ended = Some(code);
        if code == 0 && self.terms[i].task.as_deref() == Some(crate::github::SIGN_IN) {
            self.clone_repository();
        }
        self.reload_from_disk();
        if let Some((_, doc)) = self.latex.take_if(|l| Some(&l.0) == self.terms[i].task.as_ref()) {
            self.latex_built(&doc, code == 0);
        }
        self.later(Later::Tree, 200);
        self.redraw();
    }

    pub fn set_clipboard(&mut self, s: &str, line: bool) {
        win::set_clipboard(self.hwnd, s, line);
    }

    // --- PlatformIO ---

    pub fn find_projects(&mut self) {
        let folders = self.folders.clone();
        bg::run(
            move || folders.iter().flat_map(|f| pio::find(f)).collect::<Vec<_>>(),
            |app, p| {
                app.projects = p;
                app.pio_project = app.pio_project.min(app.projects.len().saturating_sub(1));
                app.pio_env = 0;
                app.redraw();
            },
        );
    }

    /// The project of the active file, or the chosen one.
    pub fn pio_current(&self) -> Option<&pio::Project> {
        self.projects.get(self.pio_project)
    }

    pub fn pio_task(&mut self, name: &str, args: &str) {
        let Some(p) = self.pio_current().cloned() else { return self.note("There is no platformio.ini in this folder") };
        let Some(pio) = pio::program() else { return self.note("PlatformIO was not found. Install it from platformio.org") };
        let mut cmd = format!("\"{pio}\" {args}");
        if self.pio_env > 0
            && let Some(e) = p.envs.get(self.pio_env - 1)
        {
            cmd += &format!(" -e \"{}\"", e.name);
        }
        if let Some(port) = &self.pio_port {
            if args.contains("upload") {
                cmd += &format!(" --upload-port {port}");
            }
            if args.contains("monitor") {
                cmd += &if args.starts_with("device") { format!(" -p {port}") } else { format!(" --monitor-port {port}") };
            }
        }
        self.run_task(&format!("PlatformIO: {name}"), &cmd, p.dir);
    }

    pub fn pio_index(&mut self) {
        let Some(p) = self.pio_current().cloned() else { return };
        let env = self.pio_env.checked_sub(1).and_then(|i| p.envs.get(i)).or(p.envs.first()).map(|e| e.name.clone());
        self.note("Collecting compiler settings for code completion…");
        bg::run(
            move || pio::index(&p.dir, env.as_deref()),
            |app, r| match r {
                Ok(()) => {
                    app.note("Code completion now knows this project's libraries");
                    app.servers_restart();
                }
                Err(e) => app.note(&format!("PlatformIO: {}", e.lines().last().unwrap_or(""))),
            },
        );
    }

    pub fn pio_new(&mut self) {
        self.note("Loading the list of boards…");
        bg::run(pio::boards, |app, r| {
            app.notes.clear();
            let boards = match r {
                Ok(b) => b,
                Err(e) => return app.note(&e),
            };
            let items = boards.into_iter().map(|(id, name, fw)| Item::new(id, name, 0xeabe).data(fw.join(","))).collect();
            app.pick("Board for the new PlatformIO project", items, |app, i| {
                let board = i.label.clone();
                let fw = i.data.split(',').filter(|f| !f.is_empty()).map(|f| Item::new(f, "", 0xeb6d)).collect();
                app.pick("Framework", fw, move |app, f| {
                    let Some(dir) = win::folder_dialog(app.hwnd, "Choose an empty folder for the project") else { return };
                    let (board, fw) = (board.clone(), f.label.clone());
                    app.note("Creating the project…");
                    bg::run(
                        move || {
                            let mut c = bg::command(&pio::program().ok_or("PlatformIO was not found")?);
                            c.args(["project", "init", "-b", &board, "-O", &format!("framework={fw}"), "-d"]).arg(&dir);
                            bg::output(c, None)?;
                            let main = dir.join("src/main.cpp");
                            if fw == "arduino" && !main.exists() {
                                std::fs::write(main, "#include <Arduino.h>\n\nvoid setup() {\n    Serial.begin(115200);\n}\n\nvoid loop() {\n}\n").map_err(|e| e.to_string())?;
                            }
                            Ok::<_, String>(dir)
                        },
                        |app, r| match r {
                            Ok(d) => app.open_folder(vec![d], None),
                            Err(e) => app.note(&format!("PlatformIO: {e}")),
                        },
                    );
                });
            });
        });
    }

    // --- web tabs ---

    pub fn webs(&self) -> impl Iterator<Item = &WebTab> {
        self.groups.iter().flat_map(|g| &g.tabs).filter_map(|t| match &t.body {
            Body::Web(w) => Some(w),
            _ => None,
        })
    }

    fn web_tab(&mut self, id: u32) -> Option<(&mut WebTab, Option<PathBuf>)> {
        self.groups.iter_mut().flat_map(|g| &mut g.tabs).find_map(|t| match &mut t.body {
            Body::Web(w) if w.id == id => Some((w, t.path.clone())),
            _ => None,
        })
    }

    /// The folder of draw.io inside its extension for VS Code.
    fn drawio(&self) -> Option<PathBuf> {
        ext::find("hediet.vscode-drawio", &self.data.join("extensions")).map(|d| d.join("drawio/src/main/webapp")).filter(|d| d.join("index.html").is_file())
    }

    /// The names of the looks of draw.io, and whether it is dark.
    pub fn drawio_look(&self) -> (String, bool) {
        let ui = self.settings.str("hediet.vscode-drawio.theme", "kennedy");
        let (ui, forced) = match ui {
            "automatic" | "auto" | "Kennedy" => ("kennedy", false),
            "dark" => ("dark", true),
            u => (u, false),
        };
        let dark = forced
            || match self.settings.str("hediet.vscode-drawio.appearance", "automatic") {
                "light" => false,
                "dark" => true,
                _ => self.reg.theme.dark,
            };
        (ui.to_string(), dark)
    }

    fn open_drawio(&mut self, id: u32) {
        let (ui, dark) = self.drawio_look();
        let params = format!("ui={ui}&dark={}&lang=en", dark as u8);
        web::open(id, self.hwnd, &self.data, web::Page::Diagram { app: self.drawio(), params }, rect(0, 0, 10, 10));
    }

    pub fn pick_drawio_theme(&mut self) {
        let (ui, _) = self.drawio_look();
        let look = self.settings.str("hediet.vscode-drawio.appearance", "automatic").to_string();
        let mark = |on: bool| if on { "in use" } else { "" };
        let themes = [("kennedy", "Kennedy", "the classic one, with a menu bar"), ("atlas", "Atlas", "blue bar at the top"), ("min", "Minimal", "small floating bars"), ("simple", "Simple", "one bar"), ("sketch", "Sketch", "like a whiteboard")];
        let mut items: Vec<Item> = themes.iter().map(|(id, name, what)| Item::new(*name, format!("{what}{}{}", if *id == ui { " · " } else { "" }, mark(*id == ui)), 0xeac6).data(format!("theme:{id}"))).collect();
        items.extend([("automatic", "Light or Dark Like the Editor"), ("light", "Always Light"), ("dark", "Always Dark")].iter().map(|(id, name)| Item::new(*name, mark(*id == look), 0xeb51).data(format!("appearance:{id}"))));
        self.pick("Look of draw.io", items, |app, i| {
            let Some((key, value)) = i.data.split_once(':') else { return };
            if key == "appearance" && app.settings.str("hediet.vscode-drawio.theme", "") == "dark" {
                app.setting("hediet.vscode-drawio.theme", "kennedy".into());
            }
            app.setting(&format!("hediet.vscode-drawio.{key}"), value.into());
            // Unsaved changes are in `xml`, and the page asks for them.
            let open: Vec<u32> = app.webs().filter(|w| w.kind == WebKind::Diagram && !w.wait).map(|w| w.id).collect();
            for id in open {
                web::close(id);
                app.web_at.remove(&id);
                app.open_drawio(id);
            }
            app.redraw();
        });
    }

    fn diagram_tab(&mut self, path: &Path) -> Body {
        Body::Web(WebTab { wait: true, disk_time: time_of(path), ..WebTab::new(self.new_id(), WebKind::Diagram) })
    }

    pub fn web_message(&mut self, id: u32, m: Value) {
        let Some((w, path)) = self.web_tab(id) else { return };
        if let Some(v) = &w.versions {
            return web::send(id, &web::compare(v));
        }
        let Some(path) = path else { return };
        let name = file_name(&path).to_lowercase();
        match m["t"].as_str() {
            Some("hello") if w.dirty && w.xml.is_some() => web::send(id, &json!({"t": "load", "xml": w.xml, "title": name})),
            Some("hello") => {
                w.disk_time = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                match std::fs::read(&path) {
                    Ok(b) => web::send(id, &web::diagram(&b, &name)),
                    Err(e) => self.note(&format!("{name}: {e}")),
                }
            }
            Some("change") => {
                w.xml = m["xml"].as_str().map(Into::into);
                w.dirty = true;
                self.keep_tab(id);
                if self.cfg.autosave {
                    self.later(Later::Autosave, 1000);
                }
                self.redraw();
            }
            Some("save") => {
                w.xml = m["xml"].as_str().map(Into::into);
                w.dirty = true;
                self.save_diagram(id);
            }
            Some("export") => {
                let data = m["data"].as_str().unwrap_or("");
                let bytes = web::unbase64(data.split_once("base64,").map_or("", |d| d.1));
                if bytes.is_empty() {
                    return self.note(&format!("{name} was not saved: draw.io sent no picture"));
                }
                self.write_diagram(id, &path, &bytes);
            }
            _ => {}
        }
    }

    pub fn save_diagram(&mut self, id: u32) {
        let Some((w, Some(path))) = self.web_tab(id) else { return };
        let Some(xml) = w.xml.clone().filter(|_| w.dirty) else { return };
        let name = file_name(&path).to_lowercase();
        // Pictures with a diagram inside are drawn by draw.io itself.
        if name.ends_with(".svg") || name.ends_with(".png") {
            return web::send(id, &json!({"t": "export", "format": if name.ends_with(".svg") { "xmlsvg" } else { "xmlpng" }, "xml": xml}));
        }
        self.write_diagram(id, &path, xml.as_bytes());
    }

    /// The tab of an edited page no longer gives way to the next file.
    fn keep_tab(&mut self, web: u32) {
        for t in self.groups.iter_mut().flat_map(|g| &mut g.tabs) {
            t.preview &= !matches!(&t.body, Body::Web(w) if w.id == web);
        }
    }

    /// Puts a copy of what is on the disk now into the history on this computer.
    fn keep_copy(&mut self, path: &Path, old: Option<Vec<u8>>, now: Vec<u8>) {
        if !self.settings.bool("workbench.localHistory.enabled", true) {
            return;
        }
        let (data, file) = (self.data.clone(), path.to_path_buf());
        bg::run(move || crate::history::keep(&data, &file, old.as_deref(), &now, crate::history::now()), |app, ()| app.later(Later::Timeline, 200));
    }

    fn write_diagram(&mut self, id: u32, path: &Path, bytes: &[u8]) {
        let old = std::fs::read(path).ok();
        let r = std::fs::write(path, bytes);
        if r.is_ok() {
            self.keep_copy(path, old, bytes.to_vec());
        }
        if let Some((w, _)) = self.web_tab(id)
            && r.is_ok()
        {
            w.dirty = false;
            w.disk_time = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        }
        if let Err(e) = r {
            self.note(&format!("{} was not saved: {e}", file_name(path)));
        }
        self.later(Later::Git, 300);
        self.redraw();
    }

    pub fn web_focused(&mut self, id: u32) {
        // A page that was only now ready for the keyboard must not take it from the list opened meanwhile.
        if self.palette.is_some() && !win::mouse_is_down() {
            return win::take_keyboard(self.hwnd);
        }
        let at = self.groups.iter().position(|g| matches!(g.tabs.get(g.active), Some(Tab { body: Body::Web(w), .. }) if w.id == id));
        if let Some(g) = at {
            self.group = g;
            self.focus = Focus::Web;
            self.menu = None;
            if let Some(c) = self.palette.take().and_then(|p| p.cancel) {
                c(self);
            }
            self.redraw();
        }
    }

    /// A link in the page of a tab was pressed.
    pub fn open_link(&mut self, web: u32, url: &str) {
        let Some(to) = web::local_link(url) else {
            if ["http://", "https://", "mailto:"].iter().any(|s| url.starts_with(s)) {
                win::open_external(url);
            }
            return;
        };
        let (file, part) = to.split_once('#').unwrap_or((&to, ""));
        let file = file.split('?').next().unwrap_or("");
        if file.is_empty() {
            return web::scroll_to(web, part);
        }
        let Some((_, Some(page))) = self.web_tab(web) else { return };
        // A slash at the start means the project, as on GitHub.
        let base = match file.strip_prefix('/') {
            Some(_) => self.root_for(&page),
            None => page.parent().map(Into::into).unwrap_or_default(),
        };
        let p = std::path::absolute(base.join(file.trim_start_matches('/'))).unwrap_or_default();
        if p.is_dir() {
            if !self.folders.iter().any(|f| p.starts_with(f)) {
                return win::reveal(&p);
            }
            self.side = Some(Side::Files);
            self.files.open.insert(p.clone());
            self.refresh_tree();
            self.reveal_file(&p);
        } else if !p.is_file() {
            self.note(&format!("{file} is not there"));
        } else if web::is_markdown(&p) {
            self.open_preview(&p, false);
        } else {
            self.open(&p);
        }
    }

    /// The page of a file alone, without its text beside it.
    pub fn open_preview(&mut self, path: &Path, passing: bool) {
        let Some(doc) = self.quiet_doc(path) else { return self.note(&format!("{} can't be read", file_name(path))) };
        if !self.show_preview_of(doc) {
            self.add_preview(doc, path, passing);
        }
    }

    fn show_preview_of(&mut self, doc: u32) -> bool {
        let found = self.groups.iter().enumerate().find_map(|(g, x)| Some((g, x.tabs.iter().position(|t| matches!(&t.body, Body::Web(w) if w.kind == WebKind::Preview(doc)))?)));
        if let Some((g, t)) = found {
            (self.group, self.groups[g].active) = (g, t);
            self.shown();
        }
        found.is_some()
    }

    fn add_preview(&mut self, doc: u32, path: &Path, passing: bool) {
        let w = WebTab { wait: true, ..WebTab::new(self.new_id(), WebKind::Preview(doc)) };
        self.add_tab(Tab { body: Body::Web(w), path: Some(path.into()), title: format!("Preview {}", file_name(path)), preview: passing });
    }

    /// Shows what the README of a project says.
    pub fn open_readme(&mut self, dir: &Path) {
        let mut all: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file() && file_name(p).to_lowercase().starts_with("readme")).collect();
        all.sort_by_key(|p| (!file_name(p).eq_ignore_ascii_case("readme.md"), !web::is_markdown(p), file_name(p).len(), p.clone()));
        match all.first() {
            None => self.note(&format!("{} has no README", file_name(dir))),
            Some(p) if web::is_markdown(p) => self.open_preview(p, true),
            Some(p) => self.open_at(p, None, true),
        }
    }

    /// Makes the page of a tab that is seen for the first time.
    pub fn start_web(&mut self, id: u32) {
        let Some((w, path)) = self.web_tab(id) else { return };
        if !std::mem::take(&mut w.wait) {
            return;
        }
        let kind = w.kind;
        let page = match (kind, path) {
            (WebKind::Diagram, _) => {
                self.web_at.remove(&id);
                self.open_drawio(id);
                return self.redraw();
            }
            (WebKind::Office, Some(p)) => return self.make_office(id, p),
            (WebKind::File, Some(p)) => web::Page::Url(lsp::to_uri(&p)),
            (WebKind::Preview(d), Some(p)) if self.docs.get(&d).is_some_and(|d| d.lang == "markdown") => web::Page::Html { html: self.markdown(d), folder: p.parent().map_or(self.data.clone(), Into::into) },
            (WebKind::Preview(_), Some(p)) => web::Page::Url(lsp::to_uri(&p)),
            (WebKind::Site, _) => {
                let title = self.groups.iter().flat_map(|g| &g.tabs).find(|t| matches!(&t.body, Body::Web(w) if w.id == id)).map(|t| t.title.clone()).unwrap_or_default();
                web::Page::Web(self.page_url(&title))
            }
            _ => return,
        };
        self.web_at.remove(&id);
        web::open(id, self.hwnd, &self.data, page, rect(0, 0, 10, 10));
        self.redraw();
    }

    /// Turns a Word or Excel file into pages, again when it was changed.
    fn make_office(&mut self, id: u32, path: PathBuf) {
        let to = crate::office::folder(&self.data, id);
        let Some((w, _)) = self.web_tab(id) else { return };
        w.disk_time = time_of(&path);
        bg::run(
            move || (crate::office::make(&path, &to), to),
            move |app, (r, to)| {
                let Some((w, _)) = app.web_tab(id) else {
                    let _ = std::fs::remove_dir_all(to);
                    return;
                };
                w.why = r.err().unwrap_or_default();
                if !w.why.is_empty() {
                    web::close(id);
                } else if web::has(id) {
                    return web::reload(id);
                } else {
                    app.web_at.remove(&id);
                    web::open(id, app.hwnd, &app.data, web::Page::Folder(to), rect(0, 0, 10, 10));
                }
                app.redraw();
            },
        );
    }

    /// A copy button in a preview was pressed.
    pub fn copy_block(&mut self, web: u32, n: usize) {
        let Some(WebKind::Preview(doc)) = self.webs().find(|w| w.id == web).map(|w| w.kind) else { return };
        if let Some(t) = self.docs.get(&doc).and_then(|d| web::code_block(&d.text.to_string(), n)) {
            self.set_clipboard(&t, false);
            self.note("Copied");
        }
    }

    /// Markdown and HTML beside their source, or the source of the preview in front.
    pub fn preview(&mut self) {
        if let Some(Tab { body: Body::Web(WebTab { kind: WebKind::Preview(_), .. }), path: Some(p), .. }) = self.tab() {
            let p = p.clone();
            return self.open(&p);
        }
        let Some((id, lang, path, name)) = self.doc().map(|d| (d.id, d.lang.clone(), d.path.clone(), d.name.clone())) else { return self.note("Open a Markdown, HTML, LaTeX or SVG file first") };
        let path = match (lang.as_str(), path) {
            ("latex", _) => return self.build_latex(),
            ("markdown" | "html", Some(p)) => p,
            ("xml", Some(p)) if name.to_lowercase().ends_with(".svg") => p,
            ("markdown" | "html", None) => return self.note("Save the file first"),
            _ => return self.note("There is a preview for Markdown, HTML, LaTeX and SVG files"),
        };
        if self.show_preview_of(id) {
            return;
        }
        if self.groups.len() == 1 {
            self.groups.push(Group { weight: 1.0, ..Default::default() });
        }
        self.group = (self.group + 1) % self.groups.len();
        self.add_preview(id, &path, false);
    }

    fn markdown(&self, id: u32) -> String {
        let text = self.docs.get(&id).map(|d| d.text.to_string()).unwrap_or_default();
        let c = |k: &str| crate::theme::over(self.color(k), self.color("editor.background"));
        web::markdown(&text, &web::Css { bg: c("editor.background"), fg: c("editor.foreground"), link: c("textLink.foreground"), code: c("editorWidget.background"), line: c("panel.border"), size: self.settings.num("markdown.preview.fontSize", 16.0) })
    }

    fn refresh_preview(&mut self, doc: u32) {
        let Some((web, _)) = self.webs().find(|w| w.kind == WebKind::Preview(doc)).map(|w| (w.id, ())) else { return };
        match self.docs.get(&doc) {
            Some(d) if d.lang == "markdown" => web::set_html(web, &self.markdown(doc)),
            // This page comes from the disk.
            Some(d) if !d.dirty() => web::reload(web),
            _ => {}
        }
    }

    // --- LaTeX ---

    pub fn build_latex(&mut self) {
        let Some(path) = self.path() else { return self.note("Save the file first") };
        let doc = crate::latex::root(&path, &self.root_for(&path));
        match crate::latex::command(&doc) {
            Err(e) => self.note(&e),
            Ok(c) => {
                let name = format!("LaTeX: {}", file_name(&doc));
                let dir = doc.parent().unwrap_or(&doc).to_path_buf();
                self.latex = Some((name.clone(), doc));
                self.run_task(&name, &c, dir);
                self.focus = Focus::Editor;
            }
        }
    }

    /// Errors go to the texts they are in, and the PDF beside them.
    fn latex_built(&mut self, doc: &Path, good: bool) {
        for d in self.docs.values_mut() {
            d.problems.retain(|p| p.source != "LaTeX");
        }
        for (file, line, message) in if good { vec![] } else { crate::latex::errors(doc) } {
            if let Some(d) = self.docs.values_mut().find(|d| d.path.as_ref().is_some_and(|p| lsp::same_path(p, &file))) {
                let l = line.saturating_sub(1).min(d.line_count() - 1);
                d.problems.push(crate::doc::Problem { start: d.line_start(l), end: d.line_end(l), severity: Severity::Error, message, source: "LaTeX".into(), raw: Value::Null });
            }
        }
        let pdf = doc.with_extension("pdf");
        if !good || !pdf.is_file() {
            return self.redraw();
        }
        let open = self.groups.iter().flat_map(|g| &g.tabs).find_map(|t| match &t.body {
            Body::Web(w) if t.path.as_ref().is_some_and(|p| lsp::same_path(p, &pdf)) => Some(w.id),
            _ => None,
        });
        if let Some(id) = open {
            return web::reload(id);
        }
        let (from, focus) = (self.group, self.focus);
        if self.groups.len() == 1 {
            self.groups.push(Group { weight: 1.0, ..Default::default() });
        }
        self.group = (self.group + 1) % self.groups.len();
        self.open(&pdf);
        (self.group, self.focus) = (from, focus);
    }

    // --- timeline ---

    /// The file whose earlier versions are shown: the active one, or the selected one.
    pub fn timeline_file(&self) -> Option<PathBuf> {
        let sel = || self.files.sel.as_ref().filter(|s| self.files.rows.iter().any(|r| !r.dir && r.path == **s));
        self.path().or_else(|| sel().cloned())
    }

    fn load_timeline(&mut self) {
        if !self.timeline.open || self.side != Some(Side::Files) {
            self.timeline.path = None;
            return;
        }
        let Some(path) = self.timeline_file() else { return };
        self.timeline.path = Some(path.clone());
        self.timeline.busy = true;
        let (data, repo, p) = (self.data.clone(), self.in_repo(&path), path.clone());
        bg::run(
            move || {
                let mut all: Vec<Moment> = crate::history::list(&data, &p).into_iter().map(|(t, f)| Moment { time: t / 1000, label: "Saved".into(), detail: crate::history::ago(t), what: Version::Copy(f) }).collect();
                all.extend(crate::history::vscode(&p).into_iter().map(|(t, f)| Moment { time: t / 1000, label: "Saved in VS Code".into(), detail: crate::history::ago(t), what: Version::Copy(f) }));
                if let Some((root, rel)) = repo {
                    let log = git::file_log(&root, &rel);
                    for (i, (c, name)) in log.iter().enumerate() {
                        let before = log.get(i + 1).map_or(name, |n| &n.1).clone();
                        all.push(Moment { time: c.time, label: c.subject.clone(), detail: format!("{}, {}", c.author, c.when), what: Version::Commit { root: root.clone(), hash: c.hash.clone(), path: name.clone(), before } });
                    }
                }
                all.sort_by_key(|m| -m.time);
                all
            },
            move |app, list| {
                if app.timeline.path.as_ref() == Some(&path) {
                    (app.timeline.list, app.timeline.busy) = (list, false);
                    app.redraw();
                }
            },
        );
    }

    /// The text of the active timeline's file now, as edited or as on the disk.
    fn text_now(&self, path: &Path) -> String {
        let open = self.docs.values().find(|d| d.path.as_ref().is_some_and(|p| lsp::same_path(p, path))).map(|d| d.text.to_string());
        open.unwrap_or_else(|| std::fs::read(path).map(|b| crate::doc::decode(&b).0.replace("\r\n", "\n")).unwrap_or_default())
    }

    fn version_text(v: &Version) -> Option<String> {
        let t = match v {
            Version::Copy(p) => std::fs::read(p).ok().filter(|b| !crate::doc::is_binary(b)).map(|b| crate::doc::decode(&b).0),
            Version::Commit { root, hash, path, .. } => git::show(root, hash, path),
        };
        t.map(|t| t.replace("\r\n", "\n"))
    }

    pub fn open_moment(&mut self, m: &Moment) {
        let Some(path) = self.timeline.path.clone() else { return };
        let name = file_name(&path);
        if is_visual(&name) {
            let v = match &m.what {
                Version::Copy(f) => Versions { title: format!("{name} ({}, and now)", m.detail), name, left: std::fs::read(f).ok(), right: std::fs::read(&path).ok(), names: (format!("Saved {}", m.detail), "Now".into()), file: Some(path) },
                Version::Commit { root, hash, path: p, before } => Versions { title: format!("{name} ({hash})"), name, left: git::bytes(root, &format!("{hash}^"), before), right: git::bytes(root, hash, p), names: (format!("Before {hash}"), format!("{hash} · {}", m.label)), file: Some(path) },
            };
            return self.open_versions(v, true);
        }
        let Some(then) = Self::version_text(&m.what) else { return self.note(&format!("{name} has no text in this version")) };
        match &m.what {
            Version::Copy(_) => {
                let now = self.text_now(&path);
                self.open_diff(&format!("{name} ({}, and now)", m.detail), &name, &then, &now, Some(path), true)
            }
            Version::Commit { root, hash, before, .. } => {
                let old = git::show(root, &format!("{hash}^"), before).unwrap_or_default();
                self.open_diff(&format!("{name} ({hash})"), &name, &old, &then, Some(path), true)
            }
        }
    }

    /// Puts an earlier version back into the editor, where it can be undone.
    pub fn restore_moment(&mut self, m: &Moment) {
        let Some(path) = self.timeline.path.clone() else { return };
        if is_diagram(&file_name(&path)) || is_picture(&file_name(&path)) {
            return self.restore_file(&path, m);
        }
        let Some(then) = Self::version_text(&m.what) else { return self.note("This version has no text") };
        self.open(&path);
        let Some(id) = self.doc().filter(|d| d.path.as_ref().is_some_and(|p| lsp::same_path(p, &path))).map(|d| d.id) else { return self.note("Only text files can be put back") };
        let now = self.text_now(&path);
        self.edit_doc(id, line_edits(&now, &then));
        self.note("The earlier version is in the editor. Ctrl+Z takes it back");
    }

    /// Diagrams and pictures have no text to undo in, so the file is replaced and its present state kept.
    fn restore_file(&mut self, path: &Path, m: &Moment) {
        let then = match &m.what {
            Version::Copy(f) => std::fs::read(f).ok(),
            Version::Commit { root, hash, path, .. } => git::bytes(root, hash, path),
        };
        let Some(then) = then else { return self.note("The file is not in this version") };
        let name = file_name(path);
        if win::ask(self.hwnd, &format!("Replace {name} with its version from {}?", m.detail), "Its present state stays in the timeline.", false) != Some(true) {
            return;
        }
        let open: Vec<u32> = self.groups.iter().flat_map(|g| &g.tabs).filter_map(|t| match &t.body {
            Body::Web(w) if w.kind == WebKind::Diagram && t.path.as_ref().is_some_and(|p| lsp::same_path(p, path)) => Some(w.id),
            _ => None,
        }).collect();
        let old = std::fs::read(path).ok();
        if let Err(e) = std::fs::write(path, &then) {
            return self.note(&format!("{name}: {e}"));
        }
        // Each state is kept before the next one comes.
        let (data, file, at) = (self.data.clone(), path.to_path_buf(), crate::history::now());
        bg::run(
            move || {
                if let Some(o) = old {
                    crate::history::keep(&data, &file, None, &o, at);
                }
                crate::history::keep(&data, &file, None, &then, at + crate::history::APART);
            },
            |app, ()| app.later(Later::Timeline, 200),
        );
        for id in open {
            if let Some((w, _)) = self.web_tab(id) {
                (w.dirty, w.xml) = (false, None);
            }
            self.web_message(id, json!({"t": "hello"}));
        }
        for t in self.groups.iter_mut().flat_map(|g| &mut g.tabs) {
            if let Body::Picture { shown, .. } = &mut t.body {
                *shown = (0, 0);
            }
        }
        self.later(Later::Git, 300);
    }

    // --- extensions ---

    /// Notices what VS Code installs and uninstalls while this runs.
    fn watch_extensions(&mut self) {
        use notify::{RecursiveMode, Watcher};
        let Some(dir) = ext::vscode_dir() else { return };
        let Ok(mut w) = notify::recommended_watcher(|e: Result<notify::Event, notify::Error>| {
            if e.is_ok_and(|e| !matches!(e.kind, notify::EventKind::Access(_))) {
                bg::post(|app| app.later(Later::Extensions, 1500));
            }
        }) else { return };
        if w.watch(&dir, RecursiveMode::NonRecursive).is_ok() {
            self.ext_watch = Some(w);
        }
    }

    fn extensions_changed(&mut self) {
        let now = ext::installed(&self.data.join("extensions"), self.settings.bool("codeStudio.useVscodeExtensions", true));
        let old: HashMap<String, String> = self.index.infos.iter().map(|i| (i.id.clone(), i.version.clone())).collect();
        if now == old {
            return;
        }
        let names = |a: &HashMap<String, String>, b: &HashMap<String, String>| {
            let mut n: Vec<&str> = a.keys().filter(|k| !b.contains_key(*k)).map(|k| k.as_str()).collect();
            n.sort();
            n.join(", ")
        };
        let (gone, new) = (names(&old, &now), names(&now, &old));
        self.reload_extensions();
        if !gone.is_empty() {
            self.note(&format!("Uninstalled in VS Code, and no longer used here: {gone}"));
        }
        if !new.is_empty() {
            self.note(&format!("New extensions from VS Code: {new}"));
        }
    }

    pub fn reload_extensions(&mut self) {
        self.index = Index::load(&self.data.join("extensions"), &self.data.join("cache/extensions.json"), self.settings.bool("codeStudio.useVscodeExtensions", true));
        self.reg = Registry::new(Theme::load(None, &Value::Null));
        self.langs.clear();
        self.apply_settings();
        let all: Vec<(u32, String)> = self.docs.values().map(|d| (d.id, d.lang.clone())).collect();
        for (id, lang) in all {
            if let Some(d) = self.docs.get_mut(&id) {
                d.set_language(&lang, &mut self.reg, &self.index);
            }
        }
        for t in self.groups.iter_mut().flat_map(|g| &mut g.tabs) {
            if let Body::Diff(x) = &mut t.body {
                for d in [&mut x.left, &mut x.right] {
                    let l = d.lang.clone();
                    d.set_language(&l, &mut self.reg, &self.index);
                }
            }
        }
        self.server_failed.clear();
        self.redraw();
    }

    pub fn install_vsix(&mut self, file: PathBuf) {
        self.note(&format!("Installing {}…", file_name(&file)));
        let own = self.data.join("extensions");
        bg::run(move || crate::market::unpack(&file, &own), |app, r| app.installed(r));
    }

    pub fn installed(&mut self, r: Result<String, String>) {
        self.notes.clear();
        match r {
            Ok(id) => {
                self.reload_extensions();
                let uses = self.index.infos.iter().find(|i| i.id == id).map(|i| i.uses.clone()).unwrap_or_default();
                self.note(&if uses.is_empty() { format!("{id} is installed, but it has nothing that Code Studio can use") } else { format!("{id} is installed: {uses}") });
            }
            Err(e) => self.note(&format!("Not installed: {e}")),
        }
    }

    // --- search ---

    pub fn search_now(&mut self) {
        let get = |f| self.inputs.get(&f).map(Input::get).unwrap_or_default();
        self.search.q = Query { text: get(Field::Search), include: get(Field::Include), exclude: get(Field::Exclude), ..self.search.q.clone() };
        self.search.files.clear();
        self.search.note.clear();
        self.scroll.remove(&Area::Search);
        search::cancel();
        if self.search.q.text.is_empty() || self.folders.is_empty() {
            self.search.busy = false;
            return self.redraw();
        }
        self.search.busy = true;
        search::start(
            self.search.q.clone(),
            self.folders.clone(),
            |app, mut hits| {
                app.search.files.append(&mut hits);
                app.redraw();
            },
            |app, note| {
                app.search.files.sort_by(|a, b| a.path.cmp(&b.path));
                app.search.busy = false;
                let n: usize = app.search.files.iter().map(|f| f.hits.len()).sum();
                app.search.note = note.unwrap_or_else(|| if n == 0 { "No results".into() } else { format!("{n} results in {} files", app.search.files.len()) });
                app.redraw();
            },
        );
        self.redraw();
    }

    pub fn replace_everywhere(&mut self) {
        let with = self.inputs.get(&Field::SearchReplace).map(Input::get).unwrap_or_default();
        let n: usize = self.search.files.iter().map(|f| f.hits.len()).sum();
        if n == 0 || self.search.busy || win::ask(self.hwnd, &format!("Replace {n} matches in {} files?", self.search.files.len()), &format!("Every match becomes “{with}”."), false) != Some(true) {
            return;
        }
        let files: Vec<PathBuf> = self.search.files.iter().map(|f| f.path.clone()).collect();
        let failed = files.iter().filter(|f| self.replace_in(f, None).is_none()).count();
        self.note(&if failed == 0 { format!("Replaced {n} matches") } else { format!("{failed} files could not be written") });
        self.search_now();
    }

    /// Replaces in one file of the search, all of it or only the match at a line and char, and shows what is left.
    pub fn replace_here(&mut self, path: &Path, only: Option<(usize, usize)>) {
        let Some(text) = self.replace_in(path, only) else { return self.note(&format!("{} could not be written", file_name(path))) };
        let Ok(re) = self.search.q.pattern() else { return };
        let hits = search::in_text(&re, &text);
        if let Some(f) = self.search.files.iter_mut().find(|f| f.path == path) {
            f.hits = hits;
        }
        self.search.files.retain(|f| !f.hits.is_empty());
        self.count_hits();
        self.redraw();
    }

    /// Takes a file off the list, so that Replace All leaves it alone.
    pub fn dismiss_hits(&mut self, path: &Path) {
        self.search.files.retain(|f| f.path != path);
        self.count_hits();
        self.redraw();
    }

    fn count_hits(&mut self) {
        let n: usize = self.search.files.iter().map(|f| f.hits.len()).sum();
        self.search.note = if n == 0 { "No results".into() } else { format!("{n} results in {} files", self.search.files.len()) };
    }

    /// The new text of the file, or None when it could not be written.
    fn replace_in(&mut self, path: &Path, only: Option<(usize, usize)>) -> Option<String> {
        let with = self.inputs.get(&Field::SearchReplace).map(Input::get).unwrap_or_default();
        let re = self.search.q.pattern().ok()?;
        let regex = self.search.q.regex;
        if let Some(d) = self.docs.values().find(|d| d.path.as_ref().is_some_and(|p| lsp::same_path(p, path))) {
            let (id, old) = (d.id, d.text.to_string());
            let text = search::replace(&re, &old, &with, regex, only);
            self.edit_doc(id, line_edits(&old, &text));
            self.save_doc(id, None);
            return Some(text);
        }
        let (old, e) = crate::doc::decode(&std::fs::read(path).ok()?);
        let text = search::replace(&re, &old, &with, regex, only);
        std::fs::write(path, crate::doc::encode(&text, e)).ok()?;
        Some(text)
    }

    // --- session ---

    /// The open tabs, to open them again later.
    fn layout(&self) -> Value {
        let one = |t: &Tab| {
            let path = || t.path.as_ref().map(|p| bg::show(p));
            Some(match &t.body {
                Body::Text(v) => json!({"path": path()?, "at": v.main().head, "preview": t.preview}),
                Body::Picture { .. } => json!({"path": path()?, "preview": t.preview}),
                Body::Web(w) => match w.kind {
                    WebKind::Compare => return None,
                    WebKind::Preview(_) => json!({"path": path()?, "page": true, "preview": t.preview}),
                    // Pages of local programs need the program first.
                    WebKind::Site if ["GitHub", "Portfolio"].contains(&t.title.as_str()) => json!({"site": t.title}),
                    WebKind::Site => return None,
                    _ => json!({"path": path()?, "preview": t.preview}),
                },
                Body::Diff(_) | Body::Welcome => return None,
            })
        };
        let groups: Vec<Value> = self
            .groups
            .iter()
            .map(|g| {
                let tabs: Vec<(usize, Value)> = g.tabs.iter().enumerate().filter_map(|(i, t)| Some((i, one(t)?))).collect();
                let active = tabs.iter().filter(|t| t.0 < g.active).count().min(tabs.len().saturating_sub(1));
                json!({"tabs": tabs.into_iter().map(|t| t.1).collect::<Vec<_>>(), "active": active, "weight": g.weight})
            })
            .collect();
        json!({"groups": groups, "group": self.group})
    }

    /// The name under which the tabs of what is open now are kept.
    fn layout_key(&self) -> String {
        match &self.workspace {
            Some(w) => path_key(w),
            None => self.folders.iter().map(|f| path_key(f)).collect::<Vec<_>>().join("|"),
        }
    }

    fn keep_layout(&mut self, key: String, v: Value) {
        self.layouts.retain(|l| l.0 != key);
        let any = v["groups"].as_array().is_some_and(|g| g.iter().any(|g| g["tabs"].as_array().is_some_and(|t| !t.is_empty())));
        if any && !key.is_empty() {
            self.layouts.insert(0, (key, v));
            self.layouts.truncate(30);
        }
    }

    fn open_layout(&mut self, v: &Value) {
        for g in v["groups"].as_array().into_iter().flatten() {
            let tabs = g["tabs"].as_array().cloned().unwrap_or_default();
            if self.groups.last().is_some_and(|g| !g.tabs.is_empty()) {
                self.groups.push(Group { weight: 1.0, ..Default::default() });
            }
            self.group = self.groups.len() - 1;
            self.groups[self.group].weight = g["weight"].as_f64().unwrap_or(1.0).clamp(0.05, 10.0) as f32;
            let (mut active, front) = (0, g["active"].as_u64().unwrap_or(0) as usize);
            for (i, t) in tabs.iter().enumerate() {
                let p = PathBuf::from(t["path"].as_str().unwrap_or(""));
                let body = if let Some(s) = t["site"].as_str().filter(|s| ["GitHub", "Portfolio"].contains(s)) {
                    let w = WebTab { wait: true, ..WebTab::new(self.new_id(), WebKind::Site) };
                    Some((Body::Web(w), s.to_string(), None))
                } else if !p.is_file() {
                    None
                } else if t["page"] == true {
                    self.quiet_doc(&p).map(|d| (Body::Web(WebTab { wait: true, ..WebTab::new(self.new_id(), WebKind::Preview(d)) }), format!("Preview {}", file_name(&p)), Some(p)))
                } else {
                    self.body_for(&p).map(|b| (b, file_name(&p), Some(p)))
                };
                let Some((body, title, path)) = body else { continue };
                let g = &mut self.groups[self.group];
                g.tabs.push(Tab { body, title, path, preview: t["preview"] == true });
                g.active = g.tabs.len() - 1;
                if i <= front {
                    active = g.active;
                }
                self.select(Sel::at(t["at"].as_u64().unwrap_or(0) as usize), true);
            }
            self.groups[self.group].active = active;
        }
        // A group whose files are all gone.
        if self.groups.len() > 1 {
            self.groups.retain(|g| !g.tabs.is_empty());
        }
        if self.groups.is_empty() {
            self.groups.push(Group { weight: 1.0, ..Default::default() });
        }
        self.group = (v["group"].as_u64().unwrap_or(0) as usize).min(self.groups.len() - 1);
    }

    pub fn save_session(&mut self) {
        if self.secondary {
            return;
        }
        let now = self.layout();
        let key = self.layout_key();
        self.keep_layout(key, now.clone());
        let side = self.side.map(|s| format!("{s:?}"));
        let v = json!({
            "folders": self.folders.iter().map(|f| bg::show(f)).collect::<Vec<_>>(),
            "workspace": self.workspace.as_ref().map(|w| bg::show(w)),
            "open": self.files.open.iter().take(300).map(|f| bg::show(f)).collect::<Vec<_>>(),
            "recent": self.recent.iter().map(|f| bg::show(f)).collect::<Vec<_>>(),
            "groups": now["groups"], "group": now["group"], "side": side,
            "layouts": self.layouts,
            "sideWidth": self.side_w, "panelHeight": self.panel_h,
            "changes": format!("{:?}", self.git_by), "timeline": self.timeline.open, "timelineHeight": self.timeline_h,
            "history": self.history_open, "historyHeight": self.history_h, "allBranches": self.log_all,
            "window": win::placement(self.hwnd),
        });
        let _ = std::fs::write(self.data.join("session.json"), v.to_string());
    }

    pub fn read_session(data: &Path) -> Value {
        std::fs::read(data.join("session.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn restore(&mut self, v: &Value, files: bool) {
        let paths = |v: &Value| v.as_array().into_iter().flatten().filter_map(|p| p.as_str()).map(PathBuf::from).collect::<Vec<_>>();
        self.recent = paths(&v["recent"]);
        self.layouts = serde_json::from_value(v["layouts"].clone()).unwrap_or_default();
        self.side_w = v["sideWidth"].as_i64().unwrap_or(300) as i32;
        self.panel_h = v["panelHeight"].as_i64().unwrap_or(280) as i32;
        self.timeline.open = v["timeline"] != false;
        (self.history_open, self.log_all) = (v["history"] != false, v["allBranches"] != false);
        self.history_h = v["historyHeight"].as_i64().unwrap_or(330) as i32;
        self.timeline_h = v["timelineHeight"].as_i64().unwrap_or(250) as i32;
        self.git_by = match v["changes"].as_str() {
            Some("Folder") => git::Grouping::Folder,
            Some("Kind") => git::Grouping::Kind,
            _ => git::Grouping::None,
        };
        if files {
            let folders = paths(&v["folders"]);
            if !folders.is_empty() {
                // Files of before this was kept for each project.
                if self.layouts.is_empty() {
                    (self.folders, self.workspace) = (folders.clone(), v["workspace"].as_str().map(PathBuf::from));
                    let key = self.layout_key();
                    (self.folders, self.workspace) = (vec![], None);
                    self.keep_layout(key, json!({"groups": v["groups"], "group": v["group"]}));
                }
                self.open_folder(folders, v["workspace"].as_str().map(PathBuf::from));
                self.files.open.extend(paths(&v["open"]));
                self.refresh_tree();
            }
            if self.folders.is_empty() {
                self.open_layout(v);
            }
            if v["side"].is_null() && !v["folders"].is_null() {
                self.side = None;
            }
        }
        if self.groups.iter().all(|g| g.tabs.is_empty()) {
            self.groups[0].tabs.push(Tab { body: Body::Welcome, path: None, title: "Welcome".into(), preview: false });
        }
        self.shown();
    }

    /// False when the user wants to stay.
    pub fn quit(&mut self) -> bool {
        let dirty: Vec<String> = self.groups.iter().flat_map(|g| &g.tabs).filter(|t| self.is_dirty(t)).map(|t| t.title.clone()).collect();
        if !dirty.is_empty() {
            let q = if let [one] = &dirty[..] { format!("Save the changes to {one}?") } else { format!("Save the changes to {} files?", dirty.len()) };
            match win::ask(self.hwnd, &q, &dirty.join("\n"), true) {
                Some(true) => {
                    self.save_all(true);
                    let left = self.docs.values().any(Doc::dirty);
                    // draw.io still has to answer for pictures.
                    if left || self.webs().any(|w| w.dirty) {
                        return false;
                    }
                }
                Some(false) => {}
                None => return false,
            }
        }
        self.quitting = true;
        self.save_session();
        self.terms.clear();
        self.clients.clear();
        self.webs().for_each(|w| self.close_web(w));
        true
    }

    pub fn problem_counts(&self) -> (usize, usize) {
        let all = || self.docs.values().flat_map(|d| &d.problems);
        (all().filter(|p| p.severity == Severity::Error).count(), all().filter(|p| p.severity == Severity::Warning).count())
    }

    pub fn open_settings(&mut self, file: &str, template: &str) {
        let p = self.data.join(file);
        if !p.exists() {
            let _ = std::fs::write(&p, template);
        }
        self.open(&p);
    }

    pub fn settings_file(&mut self) {
        self.open_settings("settings.json", settings::TEMPLATE);
    }
}

/// Digits compare as numbers: `a2` before `a10`.
pub fn natural(s: &str) -> Vec<(u64, String)> {
    let mut out: Vec<(u64, String)> = vec![];
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_ascii_digit() {
            let mut n = c as u64 - 48;
            while let Some(d) = chars.next_if(|c| c.is_ascii_digit()) {
                n = n.saturating_mul(10).saturating_add(d as u64 - 48);
            }
            out.push((n, String::new()));
        } else {
            match out.last_mut() {
                Some(l) if !l.1.is_empty() => l.1.push(c),
                _ => out.push((u64::MAX, c.to_string())),
            }
        }
    }
    out
}

/// The edits that turn one text into another, line by line, so that carets keep their place.
pub fn line_edits(old: &str, new: &str) -> Vec<(std::ops::Range<usize>, String)> {
    let diff = similar::TextDiff::configure().timeout(Duration::from_millis(500)).diff_lines(old, new);
    let count = |lines: &[&str]| lines.iter().map(|l| l.chars().count()).sum::<usize>();
    let (a, b) = (diff.old_slices(), diff.new_slices());
    let mut out = vec![];
    let mut at = 0;
    for op in diff.ops() {
        let (tag, o, n) = op.as_tag_tuple();
        let len = count(&a[o.clone()]);
        if tag != similar::DiffTag::Equal {
            out.push((at..at + len, b[n].concat()));
        }
        at += len;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edits_between_texts() {
        let (a, b) = ("a\nb\nc\nd\n", "a\nX\nc\nd\ne\n");
        let mut t: Vec<char> = a.chars().collect();
        for (r, s) in line_edits(a, b).into_iter().rev() {
            t.splice(r, s.chars());
        }
        assert_eq!(t.into_iter().collect::<String>(), b);
    }

    #[test]
    fn names_sort_like_people_do() {
        let mut v = vec!["a10", "a2", "b1", "a"];
        v.sort_by_key(|s| natural(s));
        assert_eq!(v, ["a", "a2", "a10", "b1"]);
    }
}
