//! The local llama server: starting it with enough context for agents, stopping it, and its models.

use crate::{app::*, bg};
use serde_json::Value;
use std::{path::PathBuf, time::Duration};

pub const APP: &str = "HuggingFaceInc.LlamaApp_et8rgxdxvrbdj";
/// Agents say more than 4096 tokens before the first question, and that is what a small graphics card gets by default.
const ENOUGH: u64 = 16384;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Model {
    pub id: String,
    /// The server was started so that agents have room.
    pub roomy: bool,
}

fn local(var: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_default()
}

pub fn has_app() -> bool {
    local("LOCALAPPDATA").join("Packages").join(APP).is_dir()
}

/// The `llama` program. The one of the Llama app is an alias that Windows does not let be read, only run.
pub fn program() -> Option<String> {
    let alias = local("LOCALAPPDATA").join("Microsoft/WindowsApps/llama.exe");
    bg::which("llama").or_else(|| alias.symlink_metadata().is_ok().then(|| bg::show(&alias)))
}

/// Where the Llama app was told to keep models. Other programs don't know it and say a model is missing.
fn model_folder() -> Option<String> {
    let b = std::fs::read(local("LOCALAPPDATA").join("Packages").join(APP).join("LocalCache/Local/Llama/settings.json")).ok()?;
    let v: Value = serde_json::from_slice(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&b)).ok()?;
    v["CacheDirectory"].as_str().filter(|d| !d.is_empty()).map(Into::into)
}

fn port(url: &str) -> Option<u16> {
    url.split("://").nth(1)?.split('/').next()?.rsplit_once(':')?.1.parse().ok()
}

/// The models a server has. None when it does not answer.
pub fn models(url: &str) -> Option<Vec<Model>> {
    let mut c = bg::command("curl.exe");
    c.args(["-s", "--noproxy", "*", "--max-time", "5", &format!("{}/v1/models", url.trim_end_matches('/'))]);
    Some(parse(&serde_json::from_slice(&bg::output(c, None).ok()?).ok()?))
}

fn parse(v: &Value) -> Vec<Model> {
    let one = |m: &Value| {
        let args: Vec<&str> = m["status"]["args"].as_array().into_iter().flatten().filter_map(|a| a.as_str()).collect();
        let size = args.windows(2).filter(|w| ["--ctx-size", "-c", "--fit-ctx", "-fitc"].contains(&w[0])).filter_map(|w| w[1].parse::<u64>().ok()).max();
        Some(Model { id: m["id"].as_str()?.into(), roomy: size.is_some_and(|s| s >= ENOUGH) })
    };
    v["data"].as_array().into_iter().flatten().filter_map(one).collect()
}

/// Starts a server without a window. It frees the memory of an idle model after a quarter of an hour.
pub fn start(url: &str, context: u64, thinking: i64, log: &std::path::Path) -> Result<std::process::Child, String> {
    let (Some(exe), Some(port)) = (program(), port(url)) else { return Err("The llama program was not found".into()) };
    let mut c = bg::command(&exe);
    let (port, context, thinking) = (port.to_string(), context.to_string(), thinking.to_string());
    c.args(["serve", "--host", "127.0.0.1", "--port", &port, "--jinja", "--models-max", "1", "--parallel", "1", "--sleep-idle-seconds", "900"]);
    c.args(["--fit-ctx", &context, "--cache-type-k", "q8_0", "--cache-type-v", "q8_0", "--reasoning-budget", &thinking]);
    let own = local("USERPROFILE").join(".llama/models");
    if own.is_dir() {
        c.arg("--models-dir").arg(own);
    }
    if let Some(d) = model_folder() {
        c.env("HF_HUB_CACHE", d);
    }
    let out = std::fs::File::create(log).map_err(|e| e.to_string())?;
    c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(out);
    let child = c.spawn().map_err(|e| e.to_string())?;
    bg::tie(&child);
    Ok(child)
}

/// Waits until a server answers with its models.
pub fn wait(url: &str, seconds: u32) -> Option<Vec<Model>> {
    (0..seconds * 2).find_map(|i| {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(500));
        }
        crate::agents::answers(url).then(|| models(url)).flatten()
    })
}

/// The process that listens at a port of this computer.
fn listener(netstat: &str, port: u16) -> Option<u32> {
    let end = format!(":{port}");
    netstat.lines().find_map(|l| {
        let p: Vec<&str> = l.split_whitespace().collect();
        // Only a listening socket has port 0 at its other end, whatever language Windows speaks.
        (p.len() >= 5 && p[0] == "TCP" && p[1].ends_with(&end) && p[2].ends_with(":0")).then(|| p[p.len() - 1].parse().ok()).flatten()
    })
}

/// Ends the server at an address, with the models it runs, and the Llama app in the system tray.
pub fn stop(url: &str) -> Result<(), String> {
    let run = |program: &str, args: &[&str]| {
        let mut c = bg::command(program);
        c.args(args);
        bg::output(c, None).map(|o| String::from_utf8_lossy(&o).into_owned())
    };
    let port = port(url).ok_or("The address of the llama server has no port")?;
    let Some(id) = listener(&run("netstat.exe", &["-ano", "-p", "TCP"])?, port) else { return Ok(()) };
    let id = id.to_string();
    let name = run("tasklist.exe", &["/FI", &format!("PID eq {id}"), "/FO", "CSV", "/NH"])?;
    if !name.to_lowercase().starts_with("\"llama") {
        return Err(format!("Port {port} belongs to another program: {}", name.split(',').next().unwrap_or("").trim_matches('"')));
    }
    run("taskkill.exe", &["/PID", &id, "/T", "/F"])?;
    // Without its server the app only takes memory, and opened again it would not start one.
    let _ = run("taskkill.exe", &["/IM", "LlamaApp.exe", "/F"]);
    Ok(())
}

impl App {
    pub fn llama_context(&self) -> u64 {
        self.settings.num("codeStudio.llamaContext", 32768.0) as u64
    }

    /// Starts the server if nothing answers, and goes on with its models.
    pub fn with_llama(&mut self, then: impl FnOnce(&mut App, Vec<Model>) + Send + 'static) {
        let (url, context, log) = (self.llama_url(), self.llama_context(), self.data.join("llama.log"));
        // Small models think for minutes on slow cards, even to give a session its name, and nothing else is answered meanwhile.
        let thinking = self.settings.num("codeStudio.llamaThinking", 0.0) as i64;
        self.note("Asking the llama server…");
        bg::run(
            move || {
                if crate::agents::answers(&url) {
                    return (Ok(models(&url).unwrap_or_default()), None);
                }
                match start(&url, context, thinking, &log) {
                    Err(e) => (Err(e), None),
                    Ok(c) => (wait(&url, 40).ok_or(format!("The llama server did not start. {} says why", bg::show(&log))), Some(c)),
                }
            },
            |app, (r, child)| {
                if child.is_some() {
                    app.llama = child;
                }
                app.notes.retain(|n| !n.0.starts_with("Asking the llama"));
                match r {
                    Ok(m) => {
                        app.agents.llama = Some(true);
                        then(app, m);
                    }
                    Err(e) => app.note(&e),
                }
                app.redraw();
            },
        );
    }

    pub fn stop_llama(&mut self, then: impl FnOnce(&mut App) + Send + 'static) {
        let url = self.llama_url();
        bg::run(
            move || stop(&url),
            |app, r| {
                app.llama = None;
                match r {
                    Ok(()) => {
                        app.agents.llama = Some(false);
                        app.note("The llama server is off, and its memory is free");
                        then(app);
                    }
                    Err(e) => app.note(&e),
                }
                app.redraw();
            },
        );
    }

    pub fn llama_menu(&mut self) -> Vec<MenuItem> {
        let on = crate::agents::answers(&self.llama_url());
        self.agents.llama = Some(on);
        let one = |label: &str, f: fn(&mut App)| MenuItem { label: label.into(), key: String::new(), run: Some(std::rc::Rc::new(f)) };
        let mut m = vec![one("Open llama-ui", |app| app.open_llama())];
        if on {
            m.push(one("Stop the Server", |app| app.stop_llama(|_| ())));
            m.push(one("Restart the Server", |app| app.stop_llama(|app| app.with_llama(|app, _| app.note("The llama server runs")))));
        } else {
            m.push(one("Start the Server", |app| app.with_llama(|app, _| app.note("The llama server runs"))));
        }
        m.push(one("Model for Agents…", |app| app.pick_model()));
        m
    }

    /// The server this window started ends with it.
    pub fn end_llama(&mut self) {
        if let Some(c) = self.llama.take() {
            let mut k = bg::command("taskkill.exe");
            k.args(["/PID", &c.id().to_string(), "/T", "/F"]);
            let _ = bg::output(k, None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_answers() {
        let v = serde_json::json!({"data": [{"id": "a", "status": {"args": ["x", "--fit-ctx", "32768"]}}, {"id": "b", "status": {"args": ["-c", "4096"]}}, {"id": "c"}]});
        let m = |id: &str, roomy| Model { id: id.into(), roomy };
        assert_eq!(parse(&v), [m("a", true), m("b", false), m("c", false)]);
        assert_eq!(port("http://127.0.0.1:9931/"), Some(9931));
        let n = "  Proto  Local Address  Foreign Address  State  PID\r\n  TCP  127.0.0.1:50000  127.0.0.1:9931  ESTABLISHED  7\r\n  TCP  127.0.0.1:9931  0.0.0.0:0  ABH\u{d6}REN  5640\r\n";
        assert_eq!(listener(n, 9931), Some(5640));
        assert_eq!(listener(n, 993), None);
    }
}
