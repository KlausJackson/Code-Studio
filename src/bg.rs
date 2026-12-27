//! Work off the interface thread. Results come back as closures that get the app.
//! The interface thread sleeps until one arrives, so waiting costs nothing.

use crate::app::App;
use std::{
    io::Write,
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicIsize, Ordering},
    },
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};

pub type Job = Box<dyn FnOnce(&mut App) + Send>;

static QUEUE: Mutex<Vec<Job>> = Mutex::new(vec![]);
static WINDOW: AtomicIsize = AtomicIsize::new(0);

pub fn set_window(h: HWND) {
    WINDOW.store(h.0 as isize, Ordering::Release);
}

/// Runs `f` on the interface thread soon.
pub fn post(f: impl FnOnce(&mut App) + Send + 'static) {
    let first = {
        let mut q = QUEUE.lock().unwrap();
        q.push(Box::new(f));
        q.len() == 1
    };
    if first {
        let h = HWND(WINDOW.load(Ordering::Acquire) as _);
        let _ = unsafe { PostMessageW(Some(h), WM_APP, WPARAM(0), LPARAM(0)) };
    }
}

pub fn take() -> Vec<Job> {
    std::mem::take(&mut QUEUE.lock().unwrap())
}

/// Does `work` on its own thread, then `done` on the interface thread.
pub fn run<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(&mut App, T) + Send + 'static) {
    std::thread::spawn(move || {
        let out = work();
        post(move |app| done(app, out));
    });
}

/// A program without a console window. Batch files need the shell to run.
pub fn command(program: &str) -> Command {
    let script = [".cmd", ".bat"].iter().any(|e| program.to_lowercase().ends_with(e));
    let mut c = if script {
        let mut c = Command::new("cmd.exe");
        c.args(["/d", "/c", program]);
        c
    } else {
        Command::new(program)
    };
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    c
}

/// Runs a program to its end with `input` on its standard input.
pub fn output(mut c: Command, input: Option<&[u8]>) -> Result<Vec<u8>, String> {
    c.stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().map_err(|e| format!("{}: {e}", c.get_program().to_string_lossy()))?;
    if let (Some(data), Some(mut to)) = (input, child.stdin.take()) {
        // On a thread, because the program may write before it has read everything.
        let data = data.to_vec();
        std::thread::spawn(move || to.write_all(&data));
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let text = if out.stderr.is_empty() { out.stdout } else { out.stderr };
    let text = String::from_utf8_lossy(&text).trim().to_string();
    Err(if text.is_empty() { format!("ended with {}", out.status) } else { text })
}

/// Programs that must not outlive this one, however it ends: Windows stops them with the last handle of the job.
pub fn tie(child: &std::process::Child) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::{Foundation::HANDLE, System::JobObjects::*};
    static JOB: std::sync::OnceLock<isize> = std::sync::OnceLock::new();
    let job = JOB.get_or_init(|| unsafe {
        let Ok(job) = CreateJobObjectW(None, None) else { return 0 };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        _ = SetInformationJobObject(job, JobObjectExtendedLimitInformation, &raw const limits as _, size_of_val(&limits) as u32);
        job.0 as isize
    });
    if *job != 0 {
        _ = unsafe { AssignProcessToJobObject(HANDLE(*job as _), HANDLE(child.as_raw_handle())) };
    }
}

/// Finds a program on the PATH.
pub fn which(name: &str) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        for ext in ["exe", "cmd", "bat"] {
            let p = dir.join(format!("{name}.{ext}"));
            if p.is_file() {
                return Some(p.to_string_lossy().into_owned());
            }
        }
    }
    None
}

pub fn show(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}
