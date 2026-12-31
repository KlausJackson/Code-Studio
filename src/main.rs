#![windows_subsystem = "windows"]

mod agents;
mod app;
mod bg;
mod cmd;
mod doc;
#[cfg(debug_assertions)]
mod drive;
mod editor;
mod excel;
mod ext;
mod gfx;
mod git;
mod github;
mod grammar;
mod history;
mod html;
mod icons;
mod json;
mod keys;
mod lang;
mod latex;
mod llama;
mod lsp;
mod market;
mod media;
mod office;
mod pack;
mod pio;
mod project;
mod projects;
mod publish;
mod search;
mod settings;
mod side;
mod term;
mod theme;
mod tools;
mod ui;
mod view;
mod web;
mod win;
mod word;
mod xml;

use app::{App, Focus};
use gfx::rect;
use std::{
    cell::{Cell, RefCell},
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
            DataExchange::COPYDATASTRUCT,
            LibraryLoader::GetModuleHandleW,
        },
        UI::{
            Controls::WM_MOUSELEAVE,
            HiDpi::*,
            Input::{Ime::*, KeyboardAndMouse::*},
            Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR},
};

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// Something came while a dialog was open.
    static MISSED: Cell<bool> = const { Cell::new(false) };
    /// Time, place and number of the last click.
    static CLICK: Cell<(i32, i32, i32, u32)> = const { Cell::new((0, 0, 0, 0)) };
    static HIGH: Cell<u16> = const { Cell::new(0) };
}

/// Gives `f` the app, unless a dialog is open over it.
fn with<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    let out = APP.with(|a| match a.try_borrow_mut() {
        Ok(mut a) => a.as_mut().map(|a| (f(a), a.hwnd)),
        Err(_) => {
            MISSED.set(true);
            None
        }
    });
    let (out, hwnd) = out?;
    if MISSED.replace(false) {
        win::invalidate(hwnd, None);
        unsafe { _ = PostMessageW(Some(hwnd), WM_APP, WPARAM(0), LPARAM(0)) };
    }
    Some(out)
}

pub fn quit(app: &mut App) {
    if app.quit() {
        unsafe { _ = DestroyWindow(app.hwnd) };
    }
}

pub fn minimize(h: HWND) {
    unsafe { _ = ShowWindow(h, SW_MINIMIZE) };
}

pub fn is_maximized(h: HWND) -> bool {
    unsafe { IsZoomed(h).as_bool() }
}

/// The char on a key without Shift.
pub fn plain_key(vk: u16) -> Option<char> {
    let c = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_CHAR) };
    char::from_u32(c & 0xffff).filter(|c| *c > ' ')
}

fn mods() -> (bool, bool, bool) {
    let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
    (down(VK_CONTROL), down(VK_SHIFT), down(VK_MENU))
}

fn place(l: LPARAM) -> (i32, i32) {
    (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32)
}

fn client(h: HWND, l: LPARAM) -> (i32, i32) {
    let (x, y) = place(l);
    let mut p = POINT { x, y };
    unsafe { _ = ScreenToClient(h, &mut p) };
    (p.x, p.y)
}

fn track(h: HWND, flags: TRACKMOUSEEVENT_FLAGS) {
    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: flags, hwndTrack: h, dwHoverTime: 0 };
    unsafe { _ = TrackMouseEvent(&mut t) };
}

/// How thick the part of the border is that resizes.
fn border(h: HWND) -> i32 {
    unsafe {
        let dpi = GetDpiForWindow(h);
        GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

extern "system" fn window_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let zero = LRESULT(0);
    let default = || unsafe { DefWindowProcW(h, m, w, l) };
    match m {
        WM_NCCALCSIZE if w.0 != 0 => {
            // The title bar is drawn here: only its height goes away, the borders stay.
            let p = unsafe { &mut *(l.0 as *mut NCCALCSIZE_PARAMS) };
            let top = p.rgrc[0].top;
            let r = default();
            let p = unsafe { &mut *(l.0 as *mut NCCALCSIZE_PARAMS) };
            p.rgrc[0].top = top + if is_maximized(h) { border(h) } else { 0 };
            r
        }
        WM_NCHITTEST => {
            let r = default();
            if r.0 != HTCLIENT as isize {
                return r;
            }
            let (x, y) = client(h, l);
            if y < border(h) && !is_maximized(h) {
                return LRESULT(HTTOP as isize);
            }
            let hit = with(|app| {
                if app.max_button.has(x, y) {
                    HTMAXBUTTON
                } else if y < app.px(36.0) && !app.hits.iter().any(|k| k.r.has(x, y)) {
                    HTCAPTION
                } else {
                    HTCLIENT
                }
            });
            LRESULT(hit.unwrap_or(HTCLIENT) as isize)
        }
        WM_NCMOUSEMOVE if w.0 == HTMAXBUTTON as usize => {
            let (x, y) = client(h, l);
            with(|app| app.mouse_move(x, y));
            track(h, TME_LEAVE | TME_NONCLIENT);
            zero
        }
        WM_NCMOUSEMOVE => {
            with(|app| app.mouse_left());
            default()
        }
        WM_NCMOUSELEAVE | WM_MOUSELEAVE => {
            with(|app| app.mouse_left());
            zero
        }
        WM_NCLBUTTONDOWN if w.0 == HTMAXBUTTON as usize => zero,
        WM_NCLBUTTONDOWN => {
            with(|app| {
                app.menu = None;
                app.redraw();
            });
            default()
        }
        WM_NCLBUTTONUP if w.0 == HTMAXBUTTON as usize => {
            unsafe { _ = ShowWindow(h, if is_maximized(h) { SW_RESTORE } else { SW_MAXIMIZE }) };
            zero
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let dc = BeginPaint(h, &mut ps);
                let r = ps.rcPaint;
                with(|app| {
                    app.paint(rect(r.left, r.top, r.right - r.left, r.bottom - r.top));
                    if let Some(g) = &app.gfx {
                        g.present(dc, r);
                    }
                });
                _ = EndPaint(h, &ps);
            }
            zero
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            if w.0 != SIZE_MINIMIZED as usize {
                with(|app| {
                    app.size = place(l);
                    app.redraw();
                });
            }
            zero
        }
        WM_DPICHANGED => {
            let r = unsafe { *(l.0 as *const RECT) };
            with(|app| {
                app.scale = (w.0 & 0xffff) as f32 / 96.0;
                app.apply_settings();
            });
            unsafe { _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE) };
            zero
        }
        WM_ACTIVATE => {
            let on = w.0 & 0xffff != 0;
            with(|app| app.activated(on));
            default()
        }
        WM_SETFOCUS => {
            // A page keeps the keyboard when the window comes back.
            bg::post(|app| {
                // A click that opened a menu also brought the keyboard here, and the menu needs it.
                if app.focus == Focus::Web
                    && app.menu.is_none()
                    && app.palette.is_none()
                    && let Some(app::Tab { body: app::Body::Web(w), .. }) = app.tab()
                {
                    web::focus(w.id);
                }
            });
            zero
        }
        WM_SETCURSOR if l.0 & 0xffff == HTCLIENT as isize => {
            win::set_cursor(with(|app| app.cursor).unwrap_or(win::Cursor::Arrow));
            LRESULT(1)
        }
        WM_MOUSEMOVE => {
            let (x, y) = place(l);
            with(|app| {
                app.mods = mods();
                app.mouse_move(x, y);
            });
            track(h, TME_LEAVE);
            zero
        }
        WM_LBUTTONDOWN => {
            let (x, y) = place(l);
            let now = unsafe { GetMessageTime() };
            let (t, a, b, n) = CLICK.get();
            let near = (a - x).abs() < 5 && (b - y).abs() < 5 && now.wrapping_sub(t) < unsafe { GetDoubleClickTime() } as i32;
            let n = if near { n + 1 } else { 1 };
            CLICK.set((now, x, y, n));
            unsafe {
                if GetFocus() != h {
                    _ = SetFocus(Some(h));
                }
                SetCapture(h);
            }
            with(|app| {
                app.mods = mods();
                app.mouse_down(x, y, n);
            });
            zero
        }
        WM_LBUTTONUP => {
            unsafe { _ = ReleaseCapture() };
            with(|app| app.mouse_up());
            zero
        }
        WM_RBUTTONDOWN => {
            let (x, y) = place(l);
            // Taken from a page, so that a click on the page is noticed and closes the menu.
            unsafe {
                if GetFocus() != h {
                    _ = SetFocus(Some(h));
                }
            }
            with(|app| app.mouse_right(x, y));
            zero
        }
        WM_MBUTTONDOWN => {
            let (x, y) = place(l);
            with(|app| app.mouse_middle(x, y));
            zero
        }
        WM_XBUTTONUP => {
            with(|app| app.navigate(w.0 >> 16 == 1));
            LRESULT(1)
        }
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let (x, y) = client(h, l);
            let n = (w.0 >> 16) as i16 as f32 / 120.0;
            with(|app| {
                app.mods = mods();
                app.wheel(x, y, n, m == WM_MOUSEHWHEEL);
            });
            zero
        }
        WM_CHAR => {
            let u = w.0 as u16;
            let units = if (0xd800..0xdc00).contains(&u) {
                HIGH.set(u);
                return zero;
            } else if (0xdc00..0xe000).contains(&u) {
                vec![HIGH.get(), u]
            } else {
                vec![u]
            };
            let s = String::from_utf16_lossy(&units);
            with(|app| app.text(&s));
            zero
        }
        WM_SYSCHAR => zero,
        WM_SYSCOMMAND if w.0 & 0xfff0 == SC_KEYMENU as usize => zero,
        WM_IME_STARTCOMPOSITION | WM_IME_COMPOSITION => {
            with(|app| {
                if let Some(c) = app.caret {
                    unsafe {
                        let i = ImmGetContext(h);
                        let at = POINT { x: c.x, y: c.y };
                        _ = ImmSetCompositionWindow(i, &COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: at, ..Default::default() });
                        _ = ImmSetCandidateWindow(i, &CANDIDATEFORM { dwStyle: CFS_CANDIDATEPOS, ptCurrentPos: POINT { x: c.x, y: c.bottom() }, ..Default::default() });
                        _ = ImmReleaseContext(h, i);
                    }
                }
            });
            default()
        }
        WM_TIMER => {
            with(|app| match w.0 {
                win::BLINK => app.blink(),
                _ => app.timer(),
            });
            zero
        }
        WM_APP => {
            with(|app| bg::take().into_iter().for_each(|j| j(app)));
            zero
        }
        WM_DROPFILES => {
            let d = HDROP(w.0 as _);
            let mut files = vec![];
            unsafe {
                for i in 0..DragQueryFileW(d, u32::MAX, None) {
                    let mut buf = vec![0u16; DragQueryFileW(d, i, None) as usize + 1];
                    let n = DragQueryFileW(d, i, Some(&mut buf));
                    files.push(PathBuf::from(String::from_utf16_lossy(&buf[..n as usize])));
                }
                DragFinish(d);
            }
            bg::post(move |app| files.iter().for_each(|f| app.open_any(f)));
            zero
        }
        WM_COPYDATA => {
            let d = unsafe { &*(l.0 as *const COPYDATASTRUCT) };
            let b = unsafe { std::slice::from_raw_parts(d.lpData as *const u8, d.cbData as usize) };
            let text = String::from_utf8_lossy(b).into_owned();
            #[cfg(debug_assertions)]
            if d.dwData == 2 {
                with(|app| drive::script(app, &text));
                return LRESULT(1);
            }
            bg::post(move |app| text.lines().for_each(|f| app.open_any(f.as_ref())));
            LRESULT(1)
        }
        WM_QUERYENDSESSION => LRESULT(with(|app| app.quit()).unwrap_or(false) as isize),
        WM_CLOSE => {
            with(quit);
            zero
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            zero
        }
        _ => default(),
    }
}

/// What the user passed: files and folders, and whether they want another window.
fn arguments() -> (Vec<PathBuf>, bool) {
    let mut new = false;
    let files = std::env::args_os()
        .skip(1)
        .filter(|a| {
            new |= a == "--new-window" || a == "-n";
            !a.to_string_lossy().starts_with('-')
        })
        .map(|a| std::path::absolute(&a).unwrap_or(a.into()))
        .collect();
    (files, new)
}

/// Where the window opens: where it was, or in the middle of the main screen. Always all of it on the screen.
fn opening(at: Option<RECT>, beside: bool) -> (i32, i32, i32, i32) {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let mut dpi = (96, 96);
    unsafe {
        let m = at.map_or_else(|| MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY), |r| MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST));
        if !GetMonitorInfoW(m, &mut info).as_bool() {
            return (CW_USEDEFAULT, CW_USEDEFAULT, 1500, 950);
        }
        _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dpi.0, &mut dpi.1);
    }
    let area = info.rcWork;
    let (aw, ah) = (area.right - area.left, area.bottom - area.top);
    let scaled = |n: i32| n * dpi.0 as i32 / 96;
    let (w, h) = at.map_or((scaled(1300), scaled(820)), |r| (r.right - r.left, r.bottom - r.top));
    let (w, h) = (w.min(aw), h.min(ah));
    let (x, y) = at.map_or((area.left + (aw - w) / 2, area.top + (ah - h) / 2), |r| (r.left, r.top));
    let step = if beside && at.is_some() { 40 } else { 0 };
    ((x + step).clamp(area.left, area.right - w), (y + step).clamp(area.top, area.bottom - h), w, h)
}

fn main() -> windows::core::Result<()> {
    let data = app::data_dir();
    {
        let log = data.join("crash.log");
        std::panic::set_hook(Box::new(move |p| {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&log) {
                let _ = writeln!(f, "{} {p}\n{}", env!("CARGO_PKG_VERSION"), std::backtrace::Backtrace::force_capture());
            }
        }));
    }
    let (files, new) = arguments();
    // One window per data folder, unless another is wanted.
    let mut hash = DefaultHasher::new();
    data.hash(&mut hash);
    let class = HSTRING::from(format!("CodeStudio{:x}", hash.finish()));
    unsafe {
        _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let other = FindWindowW(&class, PCWSTR::null()).ok();
        if let (Some(o), false) = (other, new) {
            let text = files.iter().map(|f| bg::show(f)).collect::<Vec<_>>().join("\n");
            let d = COPYDATASTRUCT { dwData: 1, cbData: text.len() as u32, lpData: text.as_ptr() as _ };
            if !text.is_empty() {
                SendMessageW(o, WM_COPYDATA, None, Some(LPARAM(&d as *const _ as isize)));
            }
            if IsIconic(o).as_bool() {
                _ = ShowWindow(o, SW_RESTORE);
            }
            _ = SetForegroundWindow(o);
            return Ok(());
        }
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let instance = GetModuleHandleW(None)?;
        let icon = LoadIconW(Some(instance.into()), PCWSTR(1 as _)).unwrap_or_default();
        RegisterClassW(&WNDCLASSW { style: CS_HREDRAW | CS_VREDRAW, lpfnWndProc: Some(window_proc), hInstance: instance.into(), hIcon: icon, lpszClassName: PCWSTR(class.as_ptr()), ..Default::default() });
        let session = App::read_session(&data);
        let w = &session["window"];
        let num = |k: &str| w[k].as_i64().map(|n| n as i32);
        let at = num("x").zip(num("y")).zip(num("w").zip(num("h"))).map(|((x, y), (w, h))| RECT { left: x, top: y, right: x + w.max(500), bottom: y + h.max(350) });
        // The screen it was on may be gone.
        let at = at.filter(|r| !MonitorFromRect(r, MONITOR_DEFAULTTONULL).is_invalid());
        let (x, y, cw, ch) = opening(at, new && other.is_some());
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), &class, windows::core::w!("Code Studio"), WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, x, y, cw, ch, None, None, Some(instance.into()), None)?;
        bg::set_window(hwnd);
        DragAcceptFiles(hwnd, true);
        // Gives dragged files a way in when this runs as administrator.
        let mut app = App::new(hwnd, GetDpiForWindow(hwnd) as f32 / 96.0)?;
        app.secondary = other.is_some();
        if !app.secondary {
            office::clean(&data);
        }
        let mut r = RECT::default();
        GetClientRect(hwnd, &mut r)?;
        app.size = (r.right, r.bottom);
        let only_files = files.iter().all(|f| !f.is_dir() && f.extension().is_none_or(|e| e != "code-workspace"));
        app.restore(&session, !new && only_files);
        files.iter().for_each(|f| app.open_any(f));
        APP.with(|a| *a.borrow_mut() = Some(app));
        _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        let quiet = std::env::var_os("CODE_STUDIO_QUIET").is_some();
        _ = ShowWindow(hwnd, if quiet { SW_SHOWNOACTIVATE } else if w["max"] == true { SW_MAXIMIZE } else { SW_SHOWDEFAULT });
        _ = PostMessageW(Some(hwnd), WM_APP, WPARAM(0), LPARAM(0));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let key = msg.message == WM_KEYDOWN || msg.message == WM_SYSKEYDOWN;
            if key && msg.hwnd == hwnd && msg.wParam.0 != 0xe5 && msg.wParam.0 != 0xe7 {
                let (c, s, a) = mods();
                if with(|app| app.key(msg.wParam.0 as u16, c, s, a)) == Some(true) {
                    continue;
                }
            }
            _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        // Language servers and terminals end with their owners.
        if let Some(mut app) = APP.with(|a| a.borrow_mut().take()) {
            app.end_llama();
        }
    }
    Ok(())
}
