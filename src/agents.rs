//! AI on this computer: agents that work on the open folder, and the page of the local llama server.

use crate::{app::*, bg, gfx::rect, web, win};
use std::{
    net::{TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    time::Duration,
};

/// Whether something listens at the address of a local page.
pub fn answers(url: &str) -> bool {
    let host = url.split("://").nth(1).unwrap_or(url).split('/').next().unwrap_or("");
    let host = if host.contains(':') { host.to_string() } else { format!("{host}:{}", if url.starts_with("https") { 443 } else { 80 }) };
    host.to_socket_addrs().into_iter().flatten().any(|a| TcpStream::connect_timeout(&a, Duration::from_millis(400)).is_ok())
}

/// Folder of Goose: beside this program's folder, or where Windows opens `goose:` links.
fn goose_dir() -> Option<PathBuf> {
    let near = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.parent()?.join("goose/dist-windows"))).filter(|d| d.join("Goose.exe").is_file());
    near.or_else(|| {
        let line = win::registry_text(r"Software\Classes\goose\shell\open\command", "")?;
        let exe = line.trim_start_matches('"').split('"').next()?.to_string();
        Path::new(&exe).parent().filter(|d| d.is_dir()).map(Into::into)
    })
}

/// The agents that were found, and commands for them.
#[derive(Clone, Default)]
pub struct Agents {
    pub pi: Option<String>,
    pub goose: Option<String>,
    pub goose_app: Option<String>,
    pub llama: Option<bool>,
}

/// Where the program of an agent is.
fn program(name: &str) -> Option<String> {
    match name {
        "pi" => bg::which("pi"),
        _ => goose_dir().map(|d| d.join("resources/bin/goose.exe")).filter(|p| p.is_file()).map(|p| bg::show(&p)).or_else(|| bg::which("goose")),
    }
}

impl App {
    pub fn llama_url(&self) -> String {
        self.settings.trusted("codeStudio.llamaUrl").as_str().filter(|u| u.starts_with("http")).unwrap_or("http://127.0.0.1:9931/").to_string()
    }

    /// Looks for agents and the local server, off the interface thread.
    pub fn find_agents(&mut self) {
        let url = self.llama_url();
        bg::run(
            move || {
                let dir = goose_dir();
                let file = |p: &str| dir.as_ref().map(|d| d.join(p)).filter(|p| p.is_file()).map(|p| bg::show(&p));
                Agents { pi: bg::which("pi"), goose: file("resources/bin/goose.exe").or_else(|| bg::which("goose")), goose_app: file("Goose.exe"), llama: Some(answers(&url)) }
            },
            |app, a| {
                app.agents = a;
                app.redraw();
            },
        );
    }

    /// The local model agents work with, or none when each uses its own settings.
    pub fn agent_model(&self) -> Option<String> {
        self.settings.trusted("codeStudio.agentModel").as_str().filter(|m| !m.is_empty()).map(Into::into)
    }

    pub fn pick_model(&mut self) {
        self.with_llama(|app, models| {
            let now = app.agent_model();
            let mark = |on: bool| if on { "in use" } else { "" };
            let mut items = vec![Item::new("The Agent's Own Settings", mark(now.is_none()), 0xeb51)];
            items.extend(models.into_iter().map(|m| Item::new(m.id.clone(), mark(now.as_ref() == Some(&m.id)), 0xec19).data(m.id)));
            app.pick("Model that pi and goose work with", items, |app, i| {
                app.setting("codeStudio.agentModel", i.data.clone().into());
                app.note(&if i.data.is_empty() { "pi and goose use the models they were set up with".to_string() } else { format!("New sessions of pi and goose use {}", i.data) });
            });
        });
    }

    /// Starts an agent with the chosen model. `more` are words for its command line.
    pub fn start_agent(&mut self, name: &'static str, more: &'static str) {
        let Some(exe) = program(name) else { return self.note(&format!("{name} was not found on this computer")) };
        let session = if name == "goose" { " session" } else { "" };
        let Some(model) = self.agent_model() else { return self.agent(name, &format!("\"{exe}\"{session}{more}"), &[]) };
        self.with_llama(move |app, models| {
            let Some(m) = models.iter().find(|m| m.id == model) else {
                app.note(&format!("{model} is not on this computer any more. Choose another one"));
                return app.pick_model();
            };
            let context = app.llama_context();
            if !m.roomy {
                let q = "Restart the llama server with more context?";
                let why = format!("The server that runs now was not started for agents. On a small graphics card it remembers only 4096 tokens, less than an agent's first message. Code Studio can start it with {context}. A chat that is being answered in llama-ui stops.");
                if win::ask(app.hwnd, q, &why, false) == Some(true) {
                    return app.stop_llama(move |app| app.start_agent(name, more));
                }
            }
            let url = app.llama_url().trim_end_matches('/').to_string();
            let (size, key) = (context.to_string(), "local".to_string());
            if name == "pi" {
                let file = app.data.join("pi-local.js");
                if let Err(e) = std::fs::write(&file, include_str!("pi-local.js")) {
                    return app.note(&e.to_string());
                }
                let c = format!("\"{exe}\" -e \"{}\" --model \"local/{model}\"{more}", bg::show(&file));
                return app.agent(name, &c, &[("CODE_STUDIO_MODEL", model), ("CODE_STUDIO_MODEL_URL", url), ("CODE_STUDIO_MODEL_CONTEXT", size)]);
            }
            let c = format!("\"{exe}\" session{more} --provider openai --model \"{model}\"");
            app.agent(name, &c, &[("GOOSE_PROVIDER", "openai".into()), ("GOOSE_MODEL", model), ("GOOSE_CONTEXT_LIMIT", size), ("OPENAI_HOST", url), ("OPENAI_API_KEY", key)]);
        });
    }

    /// Runs an agent in a terminal, in the open folder. Several can run side by side.
    fn agent(&mut self, name: &str, command: &str, env: &[(&str, String)]) {
        let Some(dir) = self.folders.first().cloned() else { return self.note("Open a folder first: the agent works in it") };
        self.terms.retain(|t| t.ended.is_none() || t.agent.as_deref() != Some(name));
        let used = |n: &str| self.terms.iter().any(|t| t.task.as_deref() == Some(n));
        let title = (1..).map(|i| if i == 1 { name.to_string() } else { format!("{name} {i}") }).find(|n| !used(n)).unwrap_or_default();
        self.run_task_with(&title, command, dir, env);
        if let Some(t) = self.terms.last_mut().filter(|t| t.task.as_deref() == Some(&title)) {
            t.agent = Some(name.into());
        }
    }

    /// Types a file name, or the selected text, into the running agent. It is not sent off.
    pub fn tell_agent(&mut self, selection: bool) {
        let Some(path) = self.path() else { return self.note("Open a file first") };
        let on = |i: &usize| self.terms.get(*i).is_some_and(|t| t.agent.is_some() && t.ended.is_none());
        let Some(i) = Some(self.term).filter(on).or_else(|| (0..self.terms.len()).rev().find(on)) else { return self.note("No agent is running. Start one first") };
        let rel = crate::search::relative(&self.folders, &path, false);
        let text = if selection {
            let Some(t) = self.selected_text() else { return self.note("Select some text first") };
            let line = self.doc().zip(self.view()).map_or(0, |(d, v)| d.line_of(v.main().start()) + 1);
            format!("{rel}, line {line}:\n```\n{t}\n```\n")
        } else if self.terms[i].agent.as_deref() == Some("pi") {
            format!("@{rel} ")
        } else {
            format!("{rel} ")
        };
        self.save_all(false);
        self.term = i;
        self.panel = Some(Panel::Terminal);
        self.focus = Focus::Terminal;
        self.terms[i].paste(&text);
        self.redraw();
    }

    pub fn goose_desktop(&mut self) {
        let (Some(exe), Some(dir)) = (self.agents.goose_app.clone(), self.folders.first()) else { return self.note("Open a folder first") };
        if let Err(e) = std::process::Command::new(&exe).arg("--dir").arg(dir).current_dir(dir).spawn() {
            self.note(&format!("Goose did not start: {e}"));
        }
    }

    // --- pages of local programs ---

    /// The address of one of the user's own pages on the internet, by the title of its tab.
    fn page_url(&self, title: &str) -> String {
        let (key, usual) = if title == "GitHub" { ("codeStudio.githubUrl", "https://github.com/klausjackson") } else { ("codeStudio.portfolioUrl", "https://klausjackson.github.io/portfolio/") };
        self.settings.trusted(key).as_str().filter(|u| u.starts_with("https://") || u.starts_with("http://")).unwrap_or(usual).into()
    }

    pub fn open_page(&mut self, title: &str) {
        let url = self.page_url(title);
        self.open_tab_of(title, web::Page::Web(url));
    }

    /// The menu of the icon of such a page.
    pub fn page_menu(&mut self, title: &'static str) -> Vec<MenuItem> {
        let one = |label: String, f: Box<dyn Fn(&mut App)>| MenuItem { label, key: String::new(), run: Some(f.into()) };
        let mut m = vec![one(format!("Open {title}"), Box::new(move |app| app.open_page(title)))];
        let id = self.groups.iter().flat_map(|g| &g.tabs).find_map(|t| if let Body::Web(w) = &t.body && w.kind == WebKind::Site && t.title == title { Some(w.id) } else { None });
        if let Some(id) = id {
            m.push(one("Reload".into(), Box::new(move |_| web::reload(id))));
            m.push(one("Back to Its First Page".into(), Box::new(move |app| {
                web::go(id, &app.page_url(title));
                app.open_page(title);
            })));
        }
        m.push(one("Open in Your Browser".into(), Box::new(move |app| crate::win::open_external(&app.page_url(title)))));
        m
    }

    /// Shows a page in a tab of its own, or the tab that has it.
    pub fn open_site(&mut self, title: &str, url: &str) {
        self.open_tab_of(title, web::Page::Site(url.into()));
    }

    fn open_tab_of(&mut self, title: &str, page: web::Page) {
        let found = self.groups.iter().enumerate().find_map(|(g, x)| Some((g, x.tabs.iter().position(|t| t.title == title && matches!(&t.body, Body::Web(w) if w.kind == WebKind::Site))?)));
        if let Some((g, t)) = found {
            (self.group, self.groups[g].active) = (g, t);
            return self.shown();
        }
        let id = self.new_id();
        web::open(id, self.hwnd, &self.data, page, rect(0, 0, 10, 10));
        self.add_tab(Tab { body: Body::Web(WebTab { id, kind: WebKind::Site, dirty: false, xml: None, disk_time: None, versions: None }), path: None, title: title.into(), preview: false });
    }

    /// Opens a page as soon as its server answers.
    pub fn open_when_ready(&mut self, title: &'static str, url: String, seconds: u32, late: &'static str) {
        bg::run(
            move || {
                let up = (0..seconds * 2).any(|i| {
                    if i > 0 {
                        std::thread::sleep(Duration::from_millis(500));
                    }
                    answers(&url)
                });
                (up, url)
            },
            move |app, (up, url)| {
                app.notes.clear();
                if up { app.open_site(title, &url) } else { app.note(late) }
                app.redraw();
            },
        );
    }

    pub fn open_llama(&mut self) {
        let has = self.webs().any(|w| w.kind == WebKind::Site) && self.groups.iter().flat_map(|g| &g.tabs).any(|t| t.title == "llama-ui");
        let url = self.llama_url();
        if has {
            return self.open_site("llama-ui", &url);
        }
        // The program alone serves the same page without the app in the system tray.
        if crate::llama::program().is_some() {
            return self.with_llama(move |app, _| app.open_site("llama-ui", &url));
        }
        let known = crate::llama::has_app();
        bg::run(
            move || (answers(&url), url),
            move |app, (up, url)| {
                if up {
                    app.agents.llama = Some(true);
                    return app.open_site("llama-ui", &url);
                }
                if !known {
                    return app.note(&format!("Nothing answers at {url}. Start the llama server, or set \"codeStudio.llamaUrl\""));
                }
                app.note("Starting the Llama app…");
                win::open_external(&format!("shell:AppsFolder\\{}!App", crate::llama::APP));
                app.open_when_ready("llama-ui", url, 40, "The Llama app is open, but its server does not answer. Start the server there, then try again");
            },
        );
    }

    pub fn pio_home(&mut self) {
        let Some(pio) = crate::pio::program() else { return self.note("PlatformIO was not found. Install it from platformio.org") };
        let dir = self.folders.first().cloned().or_else(|| std::env::var_os("USERPROFILE").map(Into::into)).unwrap_or_default();
        let running = self.terms.iter().any(|t| t.task.as_deref() == Some("PlatformIO Home") && t.ended.is_none());
        if !running {
            self.run_task("PlatformIO Home", &format!("\"{pio}\" home --no-open --port 8008"), dir);
        }
        self.note("Starting PlatformIO Home…");
        self.open_when_ready("PlatformIO Home", "http://127.0.0.1:8008/".into(), 60, "PlatformIO Home did not start. The terminal says why");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn finds_servers() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        assert!(super::answers(&format!("http://127.0.0.1:{port}/x")));
        drop(l);
        assert!(!super::answers(&format!("http://127.0.0.1:{port}/")));
    }
}
