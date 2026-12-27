//! Small pieces of Windows: timers, cursors, dialogs, the clipboard and the Recycle Bin.

use crate::gfx::Rect;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use windows::{
    Win32::{
        Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, RECT},
        Graphics::{
            Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
            Gdi::InvalidateRect,
        },
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
            DataExchange::*,
            Memory::*,
            Ole::CF_UNICODETEXT,
            Registry::*,
        },
        UI::{
            Input::KeyboardAndMouse::{GetAsyncKeyState, GetFocus, SetFocus, VK_LBUTTON},
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, HSTRING, PCWSTR, w},
};

pub const LATER: usize = 1;
pub const BLINK: usize = 2;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cursor {
    Arrow,
    Hand,
    Text,
    Across,
    UpDown,
}

pub fn set_cursor(c: Cursor) {
    let id = match c {
        Cursor::Arrow => IDC_ARROW,
        Cursor::Hand => IDC_HAND,
        Cursor::Text => IDC_IBEAM,
        Cursor::Across => IDC_SIZEWE,
        Cursor::UpDown => IDC_SIZENS,
    };
    unsafe {
        if let Ok(c) = LoadCursorW(None, id) {
            SetCursor(Some(c));
        }
    }
}

pub fn invalidate(h: HWND, r: Option<Rect>) {
    let r = r.map(|r| RECT { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() });
    unsafe { _ = InvalidateRect(Some(h), r.as_ref().map(|r| r as *const _), false) };
}

pub fn timer(h: HWND, id: usize, ms: Option<u32>) {
    unsafe {
        match ms {
            Some(ms) => _ = SetTimer(Some(h), id, ms, None),
            None => _ = KillTimer(Some(h), id),
        }
    }
}

pub fn dark_frame(h: HWND, dark: bool) {
    let on = BOOL::from(dark);
    unsafe { _ = DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE, &on as *const _ as _, 4) };
}

pub fn set_title(h: HWND, t: &str) {
    let t = if t == "Code Studio" { t.to_string() } else { format!("{t} - Code Studio") };
    unsafe { _ = SetWindowTextW(h, &HSTRING::from(t)) };
}

/// Yes, no, or None for "cancel".
pub fn ask(h: HWND, question: &str, detail: &str, cancelable: bool) -> Option<bool> {
    let text = if detail.is_empty() { question.to_string() } else { format!("{question}\n\n{detail}") };
    let kind = if cancelable { MB_YESNOCANCEL } else { MB_YESNO };
    match unsafe { MessageBoxW(Some(h), &HSTRING::from(text), w!("Code Studio"), kind | MB_ICONQUESTION) } {
        IDYES => Some(true),
        IDNO => Some(false),
        _ => None,
    }
}

unsafe fn chosen(item: &IShellItem) -> Option<PathBuf> {
    unsafe {
        let p = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as _));
        s.map(PathBuf::from)
    }
}

unsafe fn start_in(d: &IFileDialog, dir: Option<&PathBuf>) {
    unsafe {
        if let Some(i) = dir.and_then(|d| SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(d.as_path()), None).ok()) {
            let _ = d.SetFolder(&i);
        }
    }
}

pub fn save_dialog(h: HWND, name: &str, dir: Option<&PathBuf>) -> Option<PathBuf> {
    unsafe {
        let d: IFileSaveDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetFileName(&HSTRING::from(name)).ok()?;
        start_in(&d, dir);
        d.Show(Some(h)).ok()?;
        chosen(&d.GetResult().ok()?)
    }
}

fn open_dialog(h: HWND, title: &str, dir: Option<&PathBuf>, more: FILEOPENDIALOGOPTIONS) -> Vec<PathBuf> {
    let run = || unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        d.SetOptions(d.GetOptions()? | FOS_FORCEFILESYSTEM | more)?;
        d.SetTitle(&HSTRING::from(title))?;
        start_in(&d, dir);
        d.Show(Some(h))?;
        let all = d.GetResults()?;
        Ok::<_, windows::core::Error>((0..all.GetCount()?).filter_map(|i| chosen(&all.GetItemAt(i).ok()?)).collect())
    };
    run().unwrap_or_default()
}

pub fn file_dialog(h: HWND, title: &str, dir: Option<&PathBuf>) -> Vec<PathBuf> {
    open_dialog(h, title, dir, FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST)
}

pub fn folder_dialog(h: HWND, title: &str) -> Option<PathBuf> {
    open_dialog(h, title, None, FOS_PICKFOLDERS).pop()
}

/// Takes the keyboard back from a page, if this window is the one in use.
pub fn take_keyboard(h: HWND) {
    unsafe {
        if GetForegroundWindow() == h && GetFocus() != h {
            let _ = SetFocus(Some(h));
        }
    }
}

pub fn mouse_is_down() -> bool {
    unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 }
}

/// Moves a file or folder to the Recycle Bin.
pub fn recycle(h: HWND, p: &Path) -> bool {
    let run = || unsafe {
        let op: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
        op.SetOwnerWindow(h)?;
        // Ask rather than delete for good where there is no Recycle Bin.
        op.SetOperationFlags(FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING)?;
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(p), None)?;
        op.DeleteItem(&item, None)?;
        op.PerformOperations()
    };
    run().is_ok() && !p.exists()
}

/// Same format name as VS Code's: a copied line goes back in as a line.
fn line_format() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("Code Studio Line")) }
}

pub fn set_clipboard(h: HWND, s: &str, line: bool) {
    unsafe {
        if OpenClipboard(Some(h)).is_err() {
            return;
        }
        let _ = EmptyClipboard();
        let wide: Vec<u16> = s.replace("\r\n", "\n").replace('\n', "\r\n").encode_utf16().chain([0]).collect();
        let put = |format: u32, data: &[u16]| {
            let Ok(m) = GlobalAlloc(GMEM_MOVEABLE, data.len() * 2) else { return };
            let to = GlobalLock(m) as *mut u16;
            if to.is_null() {
                return;
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), to, data.len());
            let _ = GlobalUnlock(m);
            if SetClipboardData(format, Some(HANDLE(m.0))).is_err() {
                let _ = GlobalFree(Some(m));
            }
        };
        put(CF_UNICODETEXT.0 as u32, &wide);
        if line {
            put(line_format(), &[1]);
        }
        let _ = CloseClipboard();
    }
}

pub fn clipboard(h: HWND) -> Option<(String, bool)> {
    unsafe {
        OpenClipboard(Some(h)).ok()?;
        let get = || {
            let d = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            let m = HGLOBAL(d.0);
            let p = GlobalLock(m) as *const u16;
            if p.is_null() {
                return None;
            }
            let n = GlobalSize(m) / 2;
            let all = std::slice::from_raw_parts(p, n);
            let s = String::from_utf16_lossy(&all[..all.iter().position(|c| *c == 0).unwrap_or(n)]);
            let _ = GlobalUnlock(m);
            Some((s, IsClipboardFormatAvailable(line_format()).is_ok()))
        };
        let out = get();
        let _ = CloseClipboard();
        out
    }
}

/// Opens a link or file with the program Windows has for it.
pub fn open_external(what: &str) {
    unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(what), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL) };
}

/// Shows a file in the File Explorer.
pub fn reveal(p: &Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", p.display())).spawn();
}

/// A text from the user's part of the registry.
pub fn registry_text(key: &str, name: &str) -> Option<String> {
    let mut buf = vec![0u16; 2048];
    let mut n = (buf.len() * 2) as u32;
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr() as _), Some(&mut n)) };
    r.is_ok().then(|| String::from_utf16_lossy(&buf[..(n as usize / 2).saturating_sub(1)]))
}

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
/// Where the Task Manager notes what it turned off.
const RUN_OFF: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
const RUN_NAME: PCWSTR = w!("Code Studio");

fn start_line() -> String {
    format!("\"{}\"", std::env::current_exe().unwrap_or_default().display())
}

/// Whether Windows starts this program when the user signs in.
pub fn starts_with_windows() -> bool {
    let set = registry_text(r"Software\Microsoft\Windows\CurrentVersion\Run", "Code Studio").is_some_and(|l| l.eq_ignore_ascii_case(&start_line()));
    let mut state = [0u8; 12];
    let mut n = state.len() as u32;
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_OFF, RUN_NAME, RRF_RT_REG_BINARY, None, Some(state.as_mut_ptr() as _), Some(&mut n)) };
    set && !(r.is_ok() && state[0] & 1 == 1)
}

pub fn start_with_windows(on: bool) -> windows::core::Result<()> {
    unsafe {
        if !on {
            return RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, RUN_NAME).ok();
        }
        let line: Vec<u16> = start_line().encode_utf16().chain([0]).collect();
        RegSetKeyValueW(HKEY_CURRENT_USER, RUN, RUN_NAME, REG_SZ.0, Some(line.as_ptr() as _), line.len() as u32 * 2).ok()?;
        _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_OFF, RUN_NAME);
        Ok(())
    }
}

pub fn placement(h: HWND) -> Value {
    let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    if unsafe { GetWindowPlacement(h, &mut p) }.is_err() {
        return Value::Null;
    }
    let r = p.rcNormalPosition;
    let big = p.showCmd == SW_SHOWMAXIMIZED.0 as u32 || p.flags.contains(WPF_RESTORETOMAXIMIZED);
    json!({"x": r.left, "y": r.top, "w": r.right - r.left, "h": r.bottom - r.top, "max": big})
}
