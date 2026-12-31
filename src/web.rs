//! Web pages inside a tab: the draw.io editor, PDF files, and previews of Markdown and HTML.
//! The web view (part of Windows) starts with such a tab and is gone when the tab closes.

use crate::{bg, gfx::Rect};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    Win32::{
        Foundation::{E_POINTER, HWND, POINT, RECT},
        Graphics::Gdi::{ClientToScreen, CombineRgn, CreateRectRgn, DeleteObject, RGN_DIFF, SetWindowRgn},
        System::Com::CoTaskMemFree,
        UI::{
            Input::KeyboardAndMouse::GetKeyState,
            WindowsAndMessaging::{GW_CHILD, GW_HWNDNEXT, GetWindow, GetWindowRect},
        },
    },
    core::{HSTRING, Interface, PCWSTR, PWSTR},
};

pub enum Page {
    /// draw.io from this folder, or from the internet without one.
    Diagram { app: Option<PathBuf>, params: String },
    /// Two versions of a diagram or picture side by side. `colors`: back, text, lines.
    Compare { app: Option<PathBuf>, colors: [u32; 3] },
    Url(String),
    /// A program of its own, which goes on working while its tab is hidden.
    Site(String),
    /// A page on the internet, where links stay in the tab.
    Web(String),
    /// Pages in a folder, which run no scripts.
    Folder(PathBuf),
    /// A page with relative links into a folder.
    Html { html: String, folder: PathBuf },
}

struct View {
    window: Option<HWND>,
    controller: ICoreWebView2Controller,
    web: ICoreWebView2,
    /// Sleeps while nobody sees it.
    sleeps: bool,
}

enum Slot {
    Starting { rect: Rect, visible: bool, holes: Vec<Rect> },
    Ready(View),
}

thread_local! {
    static VIEWS: RefCell<HashMap<u32, Slot>> = RefCell::new(HashMap::new());
    static ENVIRONMENT: RefCell<Option<ICoreWebView2Environment>> = const { RefCell::new(None) };
}

/// Where the copy buttons of a preview lead. Pages there run no scripts, so a button is a link that never leaves.
const COPY: &str = "https://copy.example/";

/// Where links to files lead, with the whole link as its author wrote it: the web view would take `..` out of it.
const FILE: &str = "https://file.example/";
/// Where a preview seems to be, for its pictures and for links written in HTML.
const HERE: &str = "https://preview.example/";

/// What a link of a preview says when it leads to a file or to a part of the page.
pub fn local_link(url: &str) -> Option<String> {
    url.strip_prefix(FILE).or(url.strip_prefix(HERE)).map(plain)
}

/// Undoes `%20` and the like.
fn plain(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let hex = |i: usize| b.get(i).and_then(|c| (*c as char).to_digit(16));
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (c, ..) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The name GitHub gives a heading, for links to it.
fn slug(title: &str) -> String {
    title.trim().to_lowercase().chars().filter_map(|c| if c == ' ' { Some('-') } else if c.is_alphanumeric() || c == '-' || c == '_' { Some(c) } else { None }).collect()
}

pub fn is_markdown(p: &Path) -> bool {
    p.extension().is_some_and(|e| ["md", "markdown", "mdown"].iter().any(|m| e.eq_ignore_ascii_case(m)))
}

const DIAGRAM: &str = r#"<!DOCTYPE html><meta charset="utf-8"><style>html,body,iframe{margin:0;border:0;width:100%;height:100%;overflow:hidden;display:block;background:BG}</style>
<iframe id="f" src="SRC"></iframe><script>
const f=document.getElementById('f'),host=chrome.webview;let ready=false,load=null,format=null;
const send=m=>f.contentWindow.postMessage(JSON.stringify(m),'*');
const open=()=>{if(ready&&load)send({action:'load',xml:load.xml,autosave:1,noExitBtn:1})};
host.addEventListener('message',e=>{const m=e.data;
 if(m.t==='load'){load=m;open()}
 if(m.t==='export'){send({action:'export',format:m.format,xml:m.xml||undefined,spinKey:'saving'})}});
window.addEventListener('message',e=>{if(e.source!==f.contentWindow||typeof e.data!=='string')return;let d;try{d=JSON.parse(e.data)}catch{return}
 // Name and Save button only take room: the tab has the name, and Save stays in draw.io's menu and on Ctrl+S.
 if(d.event==='configure')send({action:'configure',config:{compressXml:false,css:'.geEmbedBtn{display:none!important}'}});
 if(d.event==='init'){ready=true;open()}
 if(d.event==='autosave')host.postMessage({t:'change',xml:d.xml});
 if(d.event==='save')host.postMessage({t:'save',xml:d.xml});
 if(d.event==='export')host.postMessage({t:'export',data:d.data})});
host.postMessage({t:'hello'});
</script>"#;

fn taken(p: PWSTR) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        s
    }
}

pub fn open(id: u32, window: HWND, data: &Path, page: Page, rect: Rect) {
    VIEWS.with_borrow_mut(|v| v.insert(id, Slot::Starting { rect, visible: true, holes: vec![] }));
    if let Some(e) = ENVIRONMENT.with_borrow(|e| e.clone()) {
        return create(id, window, &e, page);
    }
    let folder = HSTRING::from(data.join("webview").as_path());
    let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, env| {
        match (result, env) {
            (Ok(()), Some(env)) => {
                ENVIRONMENT.with_borrow_mut(|e| *e = Some(env.clone()));
                create(id, window, &env, page);
            }
            (r, _) => failed(id, r.err()),
        }
        Ok(())
    }));
    if let Err(e) = unsafe { CreateCoreWebView2EnvironmentWithOptions(PCWSTR::null(), &folder, None, &handler) } {
        failed(id, Some(e));
    }
}

fn failed(id: u32, e: Option<windows::core::Error>) {
    VIEWS.with_borrow_mut(|v| v.remove(&id));
    let why = e.map_or(String::new(), |e| e.message());
    bg::post(move |app| app.note(&format!("The page could not be shown. Is the WebView2 Runtime installed? {why}")));
}

fn create(id: u32, window: HWND, env: &ICoreWebView2Environment, page: Page) {
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |result, controller| {
        let Some(controller) = controller else {
            failed(id, result.err());
            return Ok(());
        };
        // The tab may have been closed in the meantime.
        if !VIEWS.with_borrow(|v| v.contains_key(&id)) {
            unsafe { controller.Close()? };
            return Ok(());
        }
        match unsafe { setup(id, &controller, &page) } {
            Ok(web) => {
                let old = VIEWS.with_borrow_mut(|v| v.insert(id, Slot::Ready(View { window: window_of(id, &controller), controller, web, sleeps: !matches!(page, Page::Site(_)) })));
                if let Some(Slot::Starting { rect, visible, holes }) = old {
                    place(id, rect, visible, !visible, &holes);
                }
            }
            Err(e) => failed(id, Some(e)),
        }
        Ok(())
    }));
    if let Err(e) = unsafe { env.CreateCoreWebView2Controller(window, &handler) } {
        failed(id, Some(e));
    }
}

unsafe fn setup(id: u32, controller: &ICoreWebView2Controller, page: &Page) -> windows::core::Result<ICoreWebView2> {
    unsafe {
        let web = controller.CoreWebView2()?;
        let s = web.Settings()?;
        s.SetIsStatusBarEnabled(false)?;
        s.SetAreDevToolsEnabled(cfg!(debug_assertions))?;
        let mut token = 0;
        web.add_WebMessageReceived(
            &WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                let args = args.ok_or(windows::core::Error::from(E_POINTER))?;
                let mut text = PWSTR::null();
                args.WebMessageAsJson(&mut text)?;
                if let Ok(v) = serde_json::from_str::<Value>(&taken(text)) {
                    bg::post(move |app| app.web_message(id, v));
                }
                Ok(())
            })),
            &mut token,
        )?;
        let inside = matches!(page, Page::Web(_));
        // Nobody on the internet has anything to say to the editor.
        s.SetIsWebMessageEnabled(!inside)?;
        // Links leave the preview for the real browser. Those of the copy buttons are for the editor itself.
        web.add_NewWindowRequested(
            &NewWindowRequestedEventHandler::create(Box::new(move |from, args| {
                let args = args.ok_or(windows::core::Error::from(E_POINTER))?;
                args.SetHandled(true)?;
                let mut uri = PWSTR::null();
                args.Uri(&mut uri)?;
                let uri = taken(uri);
                if let (true, Some(web)) = (inside && uri.starts_with("http"), from) {
                    return web.Navigate(&HSTRING::from(uri.as_str()));
                }
                if inside {
                    return Ok(());
                }
                bg::post(move |app| match uri.strip_prefix(COPY).map(|n| n.parse()) {
                    Some(n) => app.copy_block(id, n.unwrap_or(usize::MAX)),
                    None => app.open_link(id, &uri),
                });
                Ok(())
            })),
            &mut token,
        )?;
        controller.add_AcceleratorKeyPressed(
            &AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
                let args = args.ok_or(windows::core::Error::from(E_POINTER))?;
                let (mut kind, mut vk) = (COREWEBVIEW2_KEY_EVENT_KIND_KEY_UP, 0);
                args.KeyEventKind(&mut kind)?;
                args.VirtualKey(&mut vk)?;
                let down = |k: i32| GetKeyState(k) < 0;
                let (ctrl, shift, alt) = (down(0x11), down(0x10), down(0x12));
                // P, W, Tab, `, N, O, and with Shift also E, F, G, X: the rest belongs to the page.
                let ours = ctrl && !alt && ([0x50, 0x57, 0x09, 0xc0].contains(&vk) || shift && [0x45, 0x46, 0x47, 0x58].contains(&vk)) || vk == 0x70;
                if ours && kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN {
                    args.SetHandled(true)?;
                    bg::post(move |app| _ = app.key(vk as u16, ctrl, shift, alt));
                }
                Ok(())
            })),
            &mut token,
        )?;
        controller.add_GotFocus(
            &FocusChangedEventHandler::create(Box::new(move |_, _| {
                bg::post(move |app| app.web_focused(id));
                Ok(())
            })),
            &mut token,
        )?;
        controller.add_ZoomFactorChanged(
            &ZoomFactorChangedEventHandler::create(Box::new(move |from, _| {
                let mut f = 1.0;
                if let Some(c) = from {
                    c.ZoomFactor(&mut f)?;
                }
                bg::post(move |app| {
                    app.web_zoom.insert(id, f as f32);
                    app.redraw();
                });
                Ok(())
            })),
            &mut token,
        )?;
        let web3: ICoreWebView2_3 = web.cast()?;
        match page {
            Page::Diagram { app, params } => {
                let (base, bg) = match app {
                    Some(dir) => {
                        web3.SetVirtualHostNameToFolderMapping(&HSTRING::from("drawio.example"), &HSTRING::from(dir.as_path()), COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW)?;
                        ("https://drawio.example/index.html", if params.contains("dark=1") { "#1e1e1e" } else { "#fff" })
                    }
                    None => ("https://embed.diagrams.net/", "#fff"),
                };
                let src = format!("{base}?embed=1&proto=json&configure=1&spin=1&libraries=1&noExitBtn=1&noSaveBtn=0&saveAndExit=0&splash=0&{params}");
                web.NavigateToString(&HSTRING::from(DIAGRAM.replace("SRC", &src).replace("BG", bg)))?;
            }
            Page::Compare { app, colors: [bg, fg, line] } => {
                let base = match app {
                    Some(dir) => {
                        web3.SetVirtualHostNameToFolderMapping(&HSTRING::from("drawio.example"), &HSTRING::from(dir.as_path()), COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW)?;
                        "https://drawio.example"
                    }
                    None => "https://viewer.diagrams.net",
                };
                let h = |c: &u32| format!("#{:06x}", c & 0xffffff);
                let page = include_str!("compare.html").replace("%BASE%", base).replace("%BACK%", &h(bg)).replace("%FORE%", &h(fg)).replace("%LINE%", &h(line));
                web.NavigateToString(&HSTRING::from(page))?;
            }
            Page::Url(u) | Page::Site(u) | Page::Web(u) => web.Navigate(&HSTRING::from(u.as_str()))?,
            Page::Folder(folder) => {
                s.SetIsScriptEnabled(false)?;
                web3.SetVirtualHostNameToFolderMapping(&HSTRING::from("office.example"), &HSTRING::from(folder.as_path()), COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW)?;
                web.Navigate(&HSTRING::from("https://office.example/index.html"))?;
            }
            Page::Html { html, folder } => {
                // Markdown may hold any HTML, but a preview has no need to run it.
                s.SetIsScriptEnabled(false)?;
                web3.SetVirtualHostNameToFolderMapping(&HSTRING::from("preview.example"), &HSTRING::from(folder.as_path()), COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW)?;
                web.NavigateToString(&HSTRING::from(html.as_str()))?;
            }
        }
        Ok(web)
    }
}

/// Tells the page something. Pages say `hello` first, when they are ready to listen.
pub fn send(id: u32, m: &Value) {
    VIEWS.with_borrow(|v| {
        if let Some(Slot::Ready(v)) = v.get(&id) {
            let _ = unsafe { v.web.PostWebMessageAsJson(&HSTRING::from(m.to_string())) };
        }
    });
}

/// Runs a script in every page, for tests.
#[cfg(debug_assertions)]
pub fn script(js: &str) {
    VIEWS.with_borrow(|v| {
        for s in v.values() {
            if let Slot::Ready(v) = s {
                let _ = unsafe { v.web.ExecuteScript(&HSTRING::from(js), &ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())))) };
            }
        }
    });
}

pub fn set_html(id: u32, html: &str) {
    VIEWS.with_borrow(|v| {
        if let Some(Slot::Ready(v)) = v.get(&id) {
            let _ = unsafe { v.web.NavigateToString(&HSTRING::from(html)) };
        }
    });
}

pub fn has(id: u32) -> bool {
    VIEWS.with_borrow(|v| v.contains_key(&id))
}

/// Whether the page has its window, though a menu may cover it now.
pub fn ready(id: u32) -> bool {
    VIEWS.with_borrow(|v| matches!(v.get(&id), Some(Slot::Ready(_))))
}

pub fn zoom(id: u32, to: f64) {
    // It tells its new size at once, and that asks for the views again.
    let c = VIEWS.with_borrow(|v| if let Some(Slot::Ready(v)) = v.get(&id) { Some(v.controller.clone()) } else { None });
    if let Some(c) = c {
        let _ = unsafe { c.SetZoomFactor(to) };
    }
}

/// Brings a heading into view. The page itself runs no scripts, but the editor may.
pub fn scroll_to(id: u32, part: &str) {
    let js = format!("(n=>{{const e=document.getElementById(n)||document.getElementById(n.toLowerCase())||document.getElementsByName(n)[0];if(e)e.scrollIntoView();else if(!n)scrollTo(0,0)}})({})", json!(part));
    VIEWS.with_borrow(|v| {
        if let Some(Slot::Ready(v)) = v.get(&id) {
            let _ = unsafe { v.web.ExecuteScript(&HSTRING::from(js), &ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())))) };
        }
    });
}

pub fn go(id: u32, url: &str) {
    VIEWS.with_borrow(|v| {
        if let Some(Slot::Ready(v)) = v.get(&id) {
            let _ = unsafe { v.web.Navigate(&HSTRING::from(url)) };
        }
    });
}

pub fn reload(id: u32) {
    VIEWS.with_borrow(|v| {
        if let Some(Slot::Ready(v)) = v.get(&id) {
            let _ = unsafe { v.web.Reload() };
        }
    });
}

/// The window a page is in. For a moment it gets a place that no other page has.
fn window_of(id: u32, c: &ICoreWebView2Controller) -> Option<HWND> {
    let mut parent = HWND::default();
    let mut corner = POINT { x: -20000 - id as i32, y: -20000 };
    unsafe {
        c.ParentWindow(&mut parent).ok()?;
        c.SetBounds(RECT { left: corner.x, top: corner.y, right: corner.x + 9, bottom: corner.y + 9 }).ok()?;
        _ = ClientToScreen(parent, &mut corner);
        let mut next = GetWindow(parent, GW_CHILD);
        while let Ok(w) = next {
            let mut at = RECT::default();
            _ = GetWindowRect(w, &mut at);
            if (at.left, at.top) == (corner.x, corner.y) {
                return Some(w);
            }
            next = GetWindow(w, GW_HWNDNEXT);
        }
    }
    None
}

/// Cuts menus, notifications and the like out of a page, which would cover them: it is a window of its own.
fn cut(w: HWND, r: Rect, holes: &[Rect]) {
    unsafe {
        if holes.is_empty() {
            SetWindowRgn(w, None, true);
            return;
        }
        let all = CreateRectRgn(0, 0, r.w, r.h);
        for h in holes {
            let hole = CreateRectRgn(h.x - r.x, h.y - r.y, h.right() - r.x, h.bottom() - r.y);
            CombineRgn(Some(all), Some(all), Some(hole), RGN_DIFF);
            _ = DeleteObject(hole.into());
        }
        // The window owns the region from now on.
        SetWindowRgn(w, Some(all), true);
    }
}

/// Shows or hides a page. With `sleep` it also stops working, which makes it draw itself anew later.
pub fn place(id: u32, r: Rect, show: bool, sleep: bool, holes: &[Rect]) {
    VIEWS.with_borrow_mut(|v| match v.get_mut(&id) {
        Some(Slot::Starting { rect, visible, holes: old }) => (*rect, *visible, *old) = (r, show, holes.to_vec()),
        Some(Slot::Ready(v)) => unsafe {
            let _ = v.controller.SetBounds(RECT { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() });
            let _ = v.controller.SetIsVisible(show);
            if let Some(w) = v.window {
                cut(w, r, holes);
            }
            if v.sleeps && (show || sleep) && let Ok(w) = v.web.cast::<ICoreWebView2_3>() {
                // A hidden page gives its processor time back.
                let _ = if show { w.Resume() } else { w.TrySuspend(&TrySuspendCompletedHandler::create(Box::new(|_, _| Ok(())))) };
            }
        },
        None => {}
    });
}

pub fn focus(id: u32) {
    VIEWS.with_borrow(|v| {
        if let Some(Slot::Ready(v)) = v.get(&id) {
            let _ = unsafe { v.controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) };
        }
    });
}

pub fn close(id: u32) {
    let slot = VIEWS.with_borrow_mut(|v| v.remove(&id));
    if let Some(Slot::Ready(v)) = slot {
        let _ = unsafe { v.controller.Close() };
    }
    // Without any view, the browser's processes end too.
    if VIEWS.with_borrow(|v| v.is_empty()) {
        ENVIRONMENT.with_borrow_mut(|e| *e = None);
    }
}

/// What to tell the diagram page to show.
pub fn diagram(bytes: &[u8], name: &str) -> Value {
    let xml = if name.ends_with(".png") {
        format!("data:image/png;base64,{}", base64(bytes))
    } else if name.ends_with(".svg") {
        format!("data:image/svg+xml;base64,{}", base64(bytes))
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    json!({"t": "load", "xml": xml, "title": name})
}

/// What to tell the page that compares.
pub fn compare(v: &crate::app::Versions) -> Value {
    let name = v.name.to_lowercase();
    let kind = [(".svg", "svg+xml"), (".jpg", "jpeg"), (".jpeg", "jpeg"), (".gif", "gif"), (".bmp", "bmp"), (".ico", "x-icon"), (".webp", "webp"), (".png", "png")].iter().find(|k| name.ends_with(k.0)).map(|k| k.1);
    let one = |b: &Option<Vec<u8>>| {
        b.as_ref().map(|b| match kind {
            Some(k) => format!("data:image/{k};base64,{}", base64(b)),
            None => crate::doc::decode(b).0,
        })
    };
    json!({"t": "compare", "picture": kind.is_some(), "left": one(&v.left), "right": one(&v.right), "from": v.names.0, "to": v.names.1})
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64(b: &[u8]) -> String {
    let mut out = String::with_capacity(b.len() * 4 / 3 + 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= c.len() { B64[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

pub fn unbase64(s: &str) -> Vec<u8> {
    let (mut n, mut bits, mut out) = (0u32, 0, vec![]);
    for c in s.bytes() {
        let Some(v) = B64.iter().position(|b| *b == c) else { continue };
        n = n << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
            n &= (1 << bits) - 1;
        }
    }
    out
}

pub struct Css {
    pub bg: u32,
    pub fg: u32,
    pub link: u32,
    pub code: u32,
    pub line: u32,
    pub size: f32,
}

fn events(text: &str) -> pulldown_cmark::Parser<'_> {
    use pulldown_cmark::Options;
    // Front matter is for programs.
    let text = text.strip_prefix("---\n").and_then(|t| t.split_once("\n---")).map_or(text, |t| t.1);
    pulldown_cmark::Parser::new_ext(text, Options::ENABLE_TABLES | Options::ENABLE_TASKLISTS | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_FOOTNOTES | Options::ENABLE_GFM)
}

/// The text of the `n`th code block.
pub fn code_block(text: &str, n: usize) -> Option<String> {
    use pulldown_cmark::{Event, Tag, TagEnd};
    let mut inside = events(text).skip_while({
        let mut left = n + 1;
        move |e| {
            left -= matches!(e, Event::Start(Tag::CodeBlock(_))) as usize;
            left > 0
        }
    });
    inside.next()?;
    let text: String = inside.take_while(|e| !matches!(e, Event::End(TagEnd::CodeBlock))).filter_map(|e| if let Event::Text(t) = e { Some(t.into_string()) } else { None }).collect();
    Some(text.strip_suffix('\n').map(Into::into).unwrap_or(text))
}

pub fn markdown(text: &str, c: &Css) -> String {
    use pulldown_cmark::{Event, Tag, TagEnd, html};
    let mut body = String::new();
    let mut blocks = 0;
    let mut all: Vec<Event> = events(text).collect();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for i in 0..all.len() {
        if !matches!(&all[i], Event::Start(Tag::Heading { id: None, .. })) {
            continue;
        }
        let title: String = all[i..].iter().take_while(|e| !matches!(e, Event::End(TagEnd::Heading(_)))).filter_map(|e| if let Event::Text(t) | Event::Code(t) = e { Some(&**t) } else { None }).collect();
        let name = slug(&title);
        let n = seen.entry(name.clone()).or_default();
        let name = if *n == 0 { name } else { format!("{name}-{n}") };
        *n += 1;
        if let Event::Start(Tag::Heading { id, .. }) = &mut all[i] {
            *id = Some(name.into());
        }
    }
    for e in &mut all {
        if let Event::Start(Tag::Link { dest_url, .. }) = e
            && !dest_url.starts_with("//")
            && !dest_url.split(['/', '#', '?']).next().unwrap_or("").contains(':')
        {
            // Written once more as one plain word, so that the link comes back as it is here.
            let whole: String = plain(dest_url).bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
            *dest_url = format!("{FILE}{whole}").into();
        }
    }
    let with_buttons = all.into_iter().flat_map(|e| match e {
        Event::Start(Tag::CodeBlock(_)) => {
            blocks += 1;
            [Some(Event::Html(format!("<div class=block><a class=copy title='Copy this code' href='{COPY}{}'>Copy</a>", blocks - 1).into())), Some(e)]
        }
        Event::End(TagEnd::CodeBlock) => [Some(e), Some(Event::Html("</div>".into()))],
        e => [Some(e), None],
    });
    html::push_html(&mut body, with_buttons.flatten());
    let h = |c: u32| format!("#{:06x}", c & 0xffffff);
    format!(
        "<!DOCTYPE html><meta charset=utf-8><base href='https://preview.example/' target=_blank><style>body{{background:{bg};color:{fg};font:{size}px/1.6 'Segoe UI',sans-serif;max-width:900px;margin:0 auto;padding:16px 32px 60px}}a{{color:{link}}}code,pre{{background:{code};font-family:Consolas,monospace;border-radius:4px}}code{{padding:.15em .35em;font-size:.93em}}pre{{padding:12px 14px;overflow:auto}}pre code{{padding:0;background:none}}h1,h2{{border-bottom:1px solid {line};padding-bottom:.25em}}h1,h2,h3{{line-height:1.25}}table{{border-collapse:collapse}}td,th{{border:1px solid {line};padding:6px 12px}}blockquote{{margin:0;padding:0 1em;border-left:4px solid {line}}}img{{max-width:100%}}hr{{border:0;border-top:1px solid {line}}}.block{{position:relative}}.copy{{position:absolute;top:6px;right:6px;padding:2px 10px;font-size:13px;line-height:1.5;text-decoration:none;color:{fg};background:{bg};border:1px solid {line};border-radius:4px;opacity:.55}}.block:hover .copy{{opacity:1}}.copy:hover,.copy:focus{{border-color:{link};color:{link}}}.copy:active{{background:{link};color:{bg}}}</style>{body}",
        bg = h(c.bg),
        fg = h(c.fg),
        link = h(c.link),
        code = h(c.code),
        line = h(c.line),
        size = c.size,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_blocks_can_be_copied() {
        let t = "---\na: 1\n---\nText `no`\n\n```sh\na <b>\n\n  c\n```\n\n- x\n\n  ~~~\n  in a list\n  ~~~\n\n    indented\n";
        assert_eq!(code_block(t, 0).as_deref(), Some("a <b>\n\n  c"));
        assert_eq!(code_block(t, 1).as_deref(), Some("in a list"));
        assert_eq!(code_block(t, 9), None);
        assert_eq!(code_block(t, usize::MAX - 1), None);
        let h = markdown(t, &Css { bg: 0, fg: 0, link: 0, code: 0, line: 0, size: 16.0 });
        assert_eq!(h.matches("class=copy ").count(), h.matches("<pre>").count());
        assert!(h.contains("href='https://copy.example/0'>Copy</a>\n<pre><code class=\"language-sh\">a &lt;b&gt;"), "{h}");
    }

    #[test]
    fn links_in_previews() {
        let h = markdown("# Một `x` & Two!\n# A\n# A\n[a](../b%20c.md#d) [b](#một-x--two) [c](https://x.org/a) [d](mailto:a@b.c) ![p](docs/p.png)\n", &Css { bg: 0, fg: 0, link: 0, code: 0, line: 0, size: 16.0 });
        assert!(h.contains("id=\"một-x--two\"") && h.contains("id=\"a\"") && h.contains("id=\"a-1\""), "{h}");
        let links: Vec<Option<String>> = h.split("href=\"").skip(1).map(|l| local_link(l.split('"').next().unwrap())).collect();
        assert_eq!(links, [Some("../b c.md#d".into()), Some("#một-x--two".into()), None, None]);
        assert!(h.contains("src=\"docs/p.png\""));
        assert_eq!(local_link("https://preview.example/docs/a%20b"), Some("docs/a b".into()));
    }

    #[test]
    fn base64_both_ways() {
        for b in [&b""[..], b"a", b"ab", b"abc", &[0, 255, 128, 7]] {
            assert_eq!(unbase64(&base64(b)), b);
        }
        assert_eq!(base64(b"ab"), "YWI=");
    }
}
