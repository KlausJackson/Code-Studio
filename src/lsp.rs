//! Talks to language servers. TypeScript's server has its own protocol, so both are hidden behind the same calls.
//! A server starts with the first file that needs it and stops with the last one closed.

use crate::{
    app::App,
    bg,
    doc::{Doc, Problem, Severity},
    tools::Server,
};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::mpsc::{Sender, channel},
};

type Reply = Box<dyn FnOnce(&mut App, Value)>;

pub struct Client {
    pub id: u32,
    pub key: String,
    pub name: String,
    pub root: PathBuf,
    ts: bool,
    child: Child,
    out: Sender<Vec<u8>>,
    next: i64,
    pending: HashMap<i64, Reply>,
    /// Messages for a server that has not said hello yet.
    queue: Option<Vec<Vec<u8>>>,
    pub caps: Value,
    pub open: HashSet<u32>,
    pub progress: String,
}

#[derive(Clone, Debug, Default)]
pub struct Completion {
    pub label: String,
    pub kind: u8,
    pub detail: String,
    pub insert: String,
    pub snippet: bool,
    /// Chars it replaces.
    pub range: Option<(usize, usize)>,
    pub filter: String,
    pub sort: String,
    pub more: Vec<(usize, usize, String)>,
    pub raw: Value,
    pub client: u32,
}

#[derive(Clone, Debug)]
pub struct Location {
    pub path: PathBuf,
    /// Zero-based line and UTF-16 column.
    pub line: u64,
    pub col: u64,
}

/// Changes to files: zero-based lines and UTF-16 columns.
pub type FileEdits = Vec<(PathBuf, Vec<((u64, u64), (u64, u64), String)>)>;

pub fn to_uri(p: &Path) -> String {
    let mut out = "file:///".to_string();
    for b in p.to_string_lossy().replace('\\', "/").bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn from_uri(u: &str) -> Option<PathBuf> {
    let s = u.strip_prefix("file:///")?.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < s.len() {
        let code = (s[i] == b'%').then(|| s.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        out.push(code.unwrap_or(s[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    let mut s = String::from_utf8(out).ok()?.replace('/', "\\");
    if s.as_bytes().get(1) == Some(&b':') {
        s[..1].make_ascii_uppercase();
    }
    Some(s.into())
}

/// Windows paths may differ in case only.
pub fn same_path(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().replace('/', "\\").to_lowercase() == b.to_string_lossy().replace('/', "\\").to_lowercase()
}

fn frame(v: &Value) -> Vec<u8> {
    let s = v.to_string();
    format!("Content-Length: {}\r\n\r\n{s}", s.len()).into_bytes()
}

impl Client {
    pub fn start(id: u32, key: String, s: Server, root: &Path) -> Result<Client, String> {
        let mut c = bg::command(&s.program);
        c.args(&s.args).envs(s.env).current_dir(root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = c.spawn().map_err(|e| format!("{} did not start: {e}", s.name))?;
        bg::tie(&child);
        let (mut stdin, stdout) = (child.stdin.take().ok_or("no stdin")?, child.stdout.take().ok_or("no stdout")?);
        let (out, get) = channel::<Vec<u8>>();
        std::thread::spawn(move || {
            for m in get {
                if stdin.write_all(&m).and_then(|_| stdin.flush()).is_err() {
                    break;
                }
            }
        });
        std::thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            let mut line = String::new();
            let mut len = 0;
            loop {
                line.clear();
                if r.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    len = n.trim().parse().unwrap_or(0);
                } else if line.trim().is_empty() && len > 0 {
                    let mut body = vec![0; len];
                    if r.read_exact(&mut body).is_err() {
                        break;
                    }
                    len = 0;
                    if let Ok(v) = serde_json::from_slice::<Value>(&body) {
                        bg::post(move |app| app.server_message(id, v));
                    }
                }
            }
            bg::post(move |app| app.server_ended(id));
        });
        let mut client = Client { id, key, name: s.name, root: root.into(), ts: s.ts, child, out, next: 1, pending: HashMap::new(), queue: None, caps: Value::Null, open: HashSet::new(), progress: String::new() };
        if s.ts {
            client.request("configure", json!({"hostInfo": "code-studio", "preferences": {"includeCompletionsForModuleExports": true, "includeCompletionsWithInsertText": true, "includeCompletionsWithSnippetText": true}}), |_, _| {});
        } else {
            client.hello(s.init);
        }
        Ok(client)
    }

    fn hello(&mut self, init: Value) {
        let uri = to_uri(&self.root);
        let name = self.root.file_name().unwrap_or_default().to_string_lossy();
        let caps = json!({
            "textDocument": {
                "synchronization": {"didSave": true},
                "completion": {"completionItem": {"snippetSupport": true, "insertReplaceSupport": false, "documentationFormat": ["plaintext"], "resolveSupport": {"properties": ["additionalTextEdits", "detail"]}}, "contextSupport": true},
                "hover": {"contentFormat": ["markdown", "plaintext"]},
                "signatureHelp": {"signatureInformation": {"parameterInformation": {"labelOffsetSupport": true}}},
                "definition": {"linkSupport": true},
                "references": {}, "rename": {"prepareSupport": false}, "formatting": {},
                "documentSymbol": {"hierarchicalDocumentSymbolSupport": true},
                "codeAction": {"codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["quickfix", "refactor", "source"]}}, "resolveSupport": {"properties": ["edit"]}, "dataSupport": true},
                "publishDiagnostics": {"relatedInformation": false},
            },
            "workspace": {"configuration": true, "applyEdit": true, "workspaceEdit": {"documentChanges": true}, "workspaceFolders": true, "didChangeWatchedFiles": {"dynamicRegistration": true}},
            "window": {"workDoneProgress": true},
        });
        let params = json!({"processId": std::process::id(), "clientInfo": {"name": "Code Studio"}, "rootUri": uri, "rootPath": bg::show(&self.root), "workspaceFolders": [{"uri": uri, "name": name}], "capabilities": caps, "initializationOptions": init});
        let id = self.id;
        self.request("initialize", params, move |app, v| {
            let Some(c) = app.clients.iter_mut().find(|c| c.id == id) else { return };
            c.caps = v["capabilities"].clone();
            let _ = c.out.send(frame(&json!({"jsonrpc": "2.0", "method": "initialized", "params": {}})));
            for m in c.queue.take().into_iter().flatten() {
                let _ = c.out.send(m);
            }
            app.redraw();
        });
        self.queue = Some(vec![]);
    }

    fn send(&mut self, m: Vec<u8>) {
        match &mut self.queue {
            Some(q) => q.push(m),
            None => _ = self.out.send(m),
        }
    }

    pub fn request(&mut self, method: &str, params: Value, done: impl FnOnce(&mut App, Value) + 'static) {
        let id = self.next;
        self.next += 1;
        self.pending.insert(id, Box::new(done));
        if self.ts {
            let m = json!({"seq": id, "type": "request", "command": method, "arguments": params});
            self.send(format!("{m}\n").into_bytes());
        } else {
            self.send(frame(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})));
        }
    }

    fn notify(&mut self, method: &str, params: Value) {
        if self.ts {
            let id = self.next;
            self.next += 1;
            let m = json!({"seq": id, "type": "request", "command": method, "arguments": params});
            self.send(format!("{m}\n").into_bytes());
        } else {
            self.send(frame(&json!({"jsonrpc": "2.0", "method": method, "params": params})));
        }
    }

    fn can(&self, cap: &str) -> bool {
        self.ts || !(self.caps[cap].is_null() || self.caps[cap] == false)
    }

    /// Chars that open the completion list by themselves.
    pub fn triggers(&self, kind: &str) -> String {
        if self.ts {
            return if kind == "completionProvider" { ".\"'/@<" } else { "(," }.into();
        }
        self.caps[kind]["triggerCharacters"].as_array().into_iter().flatten().filter_map(|c| c.as_str()).collect()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        if self.ts {
            self.notify("exit", Value::Null);
        } else if self.queue.is_none() {
            let _ = self.out.send(frame(&json!({"jsonrpc": "2.0", "id": 0, "method": "shutdown"})));
            let _ = self.out.send(frame(&json!({"jsonrpc": "2.0", "method": "exit"})));
        }
        // Most leave by themselves. Those that don't are stopped, so that nothing stays behind.
        if let Ok(None) = self.child.try_wait() {
            std::thread::sleep(std::time::Duration::from_millis(30));
            let _ = self.child.kill();
        }
    }
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("").into()
}

/// Joins the parts of TypeScript's display text.
fn parts(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(|p| p["text"].as_str().unwrap_or("")).collect(),
        _ => String::new(),
    }
}

fn position(v: &Value) -> (u64, u64) {
    (v["line"].as_u64().unwrap_or(0), v["character"].as_u64().unwrap_or(0))
}

/// TypeScript counts from one.
fn ts_position(v: &Value) -> (u64, u64) {
    (v["line"].as_u64().unwrap_or(1).saturating_sub(1), v["offset"].as_u64().unwrap_or(1).saturating_sub(1))
}

fn edits(v: &Value) -> Vec<((u64, u64), (u64, u64), String)> {
    v.as_array().into_iter().flatten().map(|e| (position(&e["range"]["start"]), position(&e["range"]["end"]), text(&e["newText"]))).collect()
}

fn ts_edits(v: &Value) -> Vec<((u64, u64), (u64, u64), String)> {
    v.as_array().into_iter().flatten().map(|e| (ts_position(&e["start"]), ts_position(&e["end"]), text(&e["newText"]))).collect()
}

fn workspace_edit(v: &Value) -> FileEdits {
    let mut out = vec![];
    for (uri, e) in v["changes"].as_object().into_iter().flatten() {
        out.extend(from_uri(uri).map(|p| (p, edits(e))));
    }
    for d in v["documentChanges"].as_array().into_iter().flatten() {
        out.extend(d["textDocument"]["uri"].as_str().and_then(from_uri).map(|p| (p, edits(&d["edits"]))));
    }
    out
}

/// Markdown as plain text: without code fences, and with entities resolved.
fn plain(v: &Value) -> String {
    let raw = match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(plain).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n"),
        o => text(&o["value"]),
    };
    let lines: Vec<&str> = raw.lines().filter(|l| !l.trim_start().starts_with("```") && l.trim() != "---").collect();
    let s = lines.join("\n").replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&").replace("\\_", "_").replace("\\*", "*").replace("**", "");
    let mut out = String::new();
    let mut blank = 0;
    for l in s.trim().lines() {
        blank = if l.trim().is_empty() { blank + 1 } else { 0 };
        if blank < 2 {
            out.push_str(l);
            out.push('\n');
        }
    }
    out.trim_end().into()
}

fn ts_kind(k: &str) -> u8 {
    match k {
        "function" | "local function" => 3,
        "method" | "construct" | "call" => 2,
        "class" | "local class" => 7,
        "interface" => 8,
        "module" | "external module name" | "alias" => 9,
        "property" | "getter" | "setter" => 10,
        "keyword" | "primitive type" => 14,
        "enum" => 13,
        "enum member" => 20,
        "const" => 21,
        "type" | "type parameter" => 25,
        "string" => 12,
        "directory" => 19,
        "script" => 17,
        _ => 6,
    }
}

fn ts_script(lang: &str) -> &'static str {
    match lang {
        "typescript" => "TS",
        "typescriptreact" => "TSX",
        "javascriptreact" => "JSX",
        _ => "JS",
    }
}

impl App {
    /// The folder a file's server should look at.
    pub fn root_for(&self, path: &Path) -> PathBuf {
        let folder = self.folders.iter().filter(|f| path.starts_with(f)).max_by_key(|f| f.components().count());
        let dir = path.parent().unwrap_or(path);
        let marks = ["platformio.ini", "Cargo.toml", "package.json", "tsconfig.json", "go.mod", "pyproject.toml", "compile_commands.json", "pom.xml", "build.gradle", "pubspec.yaml", ".git"];
        let mut best = None;
        for d in dir.ancestors() {
            if marks.iter().any(|m| d.join(m).exists()) && best.is_none() {
                best = Some(d.to_path_buf());
                // The outermost Cargo.toml inside the folder is the workspace.
                if !d.join("Cargo.toml").exists() {
                    break;
                }
            } else if best.is_some() && d.join("Cargo.toml").exists() {
                best = Some(d.to_path_buf());
            }
            if folder.is_some_and(|f| f == d) {
                break;
            }
        }
        best.or_else(|| folder.cloned()).unwrap_or_else(|| dir.into())
    }

    fn client_of(&mut self, doc: u32) -> Option<&mut Client> {
        self.clients.iter_mut().find(|c| c.open.contains(&doc))
    }

    pub fn server_name(&self, doc: u32) -> Option<(&str, &str)> {
        self.clients.iter().find(|c| c.open.contains(&doc)).map(|c| (c.name.as_str(), if c.queue.is_some() { "starting…" } else { c.progress.as_str() }))
    }

    /// Starts the right server for a document and tells it the text.
    pub fn server_open(&mut self, id: u32) {
        // Some colour .gitignore as Python or the like. It has no errors of that language.
        if self.docs.get(&id).is_some_and(|d| d.name.starts_with(".git")) {
            return;
        }
        let Some(d) = self.docs.get(&id) else { return };
        let (Some(path), lang) = (d.path.clone(), d.lang.clone()) else { return };
        if d.len() > 4_000_000 || d.readonly || self.client_of(id).is_some() {
            return;
        }
        let root = self.root_for(&path);
        let family = match lang.as_str() {
            "cpp" | "objective-c" | "cuda-cpp" => "c",
            "typescript" | "javascriptreact" | "typescriptreact" => "javascript",
            "scss" | "less" => "css",
            "jsonc" => "json",
            "dockercompose" => "yaml",
            l => l,
        };
        let key = format!("{family}:{}", bg::show(&root).to_lowercase());
        if self.server_failed.contains(&key) {
            return;
        }
        let at = match self.clients.iter().position(|c| c.key == key) {
            Some(i) => i,
            None => {
                let s = match crate::tools::server(&lang, &root, &self.data, &self.settings) {
                    Ok(s) => s,
                    Err(hint) => {
                        self.server_failed.insert(key);
                        if let Some(h) = hint {
                            self.note(&h);
                        }
                        return;
                    }
                };
                self.next_id += 1;
                match Client::start(self.next_id, key.clone(), s, &root) {
                    Ok(c) => {
                        self.clients.push(c);
                        self.clients.len() - 1
                    }
                    Err(e) => {
                        self.server_failed.insert(key);
                        return self.note(&e);
                    }
                }
            }
        };
        let Some(d) = self.docs.get_mut(&id) else { return };
        let c = &mut self.clients[at];
        c.open.insert(id);
        d.sent = d.version;
        if c.ts {
            let file = bg::show(&path).replace('\\', "/");
            c.notify("updateOpen", json!({"openFiles": [{"file": file, "fileContent": d.text.to_string(), "scriptKindName": ts_script(&lang), "projectRootPath": bg::show(&root).replace('\\', "/")}]}));
            c.notify("geterr", json!({"files": [file], "delay": 100}));
        } else {
            c.notify("textDocument/didOpen", json!({"textDocument": {"uri": to_uri(&path), "languageId": lang, "version": d.version, "text": d.text.to_string()}}));
        }
    }

    pub fn server_close(&mut self, id: u32) {
        let Some(at) = self.clients.iter().position(|c| c.open.contains(&id)) else { return };
        let path = self.docs.get(&id).and_then(|d| d.path.clone());
        let c = &mut self.clients[at];
        c.open.remove(&id);
        if c.open.is_empty() {
            self.clients.remove(at);
        } else if let Some(p) = path {
            if c.ts {
                c.notify("updateOpen", json!({"closedFiles": [bg::show(&p).replace('\\', "/")]}));
            } else {
                c.notify("textDocument/didClose", json!({"textDocument": {"uri": to_uri(&p)}}));
            }
        }
    }

    /// Sends changes the server has not seen yet.
    pub fn server_sync(&mut self, id: u32) {
        let Some(d) = self.docs.get_mut(&id) else { return };
        let Some(c) = self.clients.iter_mut().find(|c| c.open.contains(&id)) else { return };
        let (Some(p), true) = (&d.path, d.sent != d.version) else { return };
        d.sent = d.version;
        if c.ts {
            let file = bg::show(p).replace('\\', "/");
            c.notify("updateOpen", json!({"openFiles": [{"file": file, "fileContent": d.text.to_string(), "scriptKindName": ts_script(&d.lang)}]}));
            c.notify("geterr", json!({"files": [file], "delay": 300}));
        } else {
            c.notify("textDocument/didChange", json!({"textDocument": {"uri": to_uri(p), "version": d.version}, "contentChanges": [{"text": d.text.to_string()}]}));
        }
    }

    pub fn server_saved(&mut self, id: u32) {
        self.server_sync(id);
        let Some(p) = self.docs.get(&id).and_then(|d| d.path.clone()) else { return };
        if let Some(c) = self.client_of(id)
            && !c.ts
        {
            c.notify("textDocument/didSave", json!({"textDocument": {"uri": to_uri(&p)}}));
        }
    }

    pub fn server_ended(&mut self, id: u32) {
        if let Some(i) = self.clients.iter().position(|c| c.id == id) {
            let c = self.clients.remove(i);
            self.server_failed.insert(c.key.clone());
            self.note(&format!("{} stopped", c.name));
        }
    }

    pub fn servers_restart(&mut self) {
        self.clients.clear();
        self.server_failed.clear();
        let shown: Vec<u32> = self.docs.keys().copied().collect();
        for d in shown {
            if let Some(d) = self.docs.get_mut(&d) {
                d.problems.clear();
            }
            self.server_open(d);
        }
    }

    pub fn server_message(&mut self, id: u32, v: Value) {
        let Some(at) = self.clients.iter().position(|c| c.id == id) else { return };
        let c = &mut self.clients[at];
        if c.ts {
            if v["type"] == "response" {
                if let Some(f) = v["request_seq"].as_i64().and_then(|n| c.pending.remove(&n)) {
                    f(self, v["body"].clone());
                }
            } else if let Some(kind) = v["event"].as_str().filter(|e| e.ends_with("Diag")) {
                self.ts_problems(kind, &v["body"]);
            }
            return;
        }
        let Some(method) = v["method"].as_str() else {
            if let Some(f) = v["id"].as_i64().and_then(|n| c.pending.remove(&n)) {
                f(self, v["result"].clone());
            }
            return;
        };
        let p = &v["params"];
        let reply = match method {
            "textDocument/publishDiagnostics" => {
                let name = c.name.clone();
                return self.problems(&name, p);
            }
            "$/progress" => {
                let x = &p["value"];
                c.progress = if x["kind"] == "end" { String::new() } else { format!("{} {}", text(&x["title"]), text(&x["message"])).trim().chars().take(40).collect() };
                return self.redraw();
            }
            "window/showMessage" if p["type"] == 1 => {
                let m = format!("{}: {}", c.name, text(&p["message"]));
                return self.note(&m);
            }
            "workspace/configuration" => {
                let items = p["items"].as_array().into_iter().flatten();
                Value::Array(items.map(|i| self.settings.section(i["section"].as_str().unwrap_or(""))).collect())
            }
            "workspace/applyEdit" => {
                let e = workspace_edit(&p["edit"]);
                self.apply_file_edits(e);
                json!({"applied": true})
            }
            "workspace/workspaceFolders" => json!([{"uri": to_uri(&c.root), "name": "root"}]),
            _ => Value::Null,
        };
        if !v["id"].is_null()
            && let Some(c) = self.clients.iter_mut().find(|c| c.id == id)
        {
            c.send(frame(&json!({"jsonrpc": "2.0", "id": v["id"], "result": reply})));
        }
    }

    fn doc_at(&mut self, p: &Path) -> Option<&mut Doc> {
        self.docs.values_mut().find(|d| d.path.as_ref().is_some_and(|x| same_path(x, p)))
    }

    fn problems(&mut self, source: &str, p: &Value) {
        let Some(path) = p["uri"].as_str().and_then(from_uri) else { return };
        let Some(d) = self.doc_at(&path) else { return };
        d.problems = p["diagnostics"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|x| {
                let (a, b) = (position(&x["range"]["start"]), position(&x["range"]["end"]));
                Problem {
                    start: d.from_lsp(a.0, a.1),
                    end: d.from_lsp(b.0, b.1),
                    severity: [Severity::Error, Severity::Error, Severity::Warning, Severity::Info, Severity::Hint][x["severity"].as_u64().unwrap_or(1).min(4) as usize],
                    message: text(&x["message"]),
                    source: x["source"].as_str().unwrap_or(source).into(),
                    raw: x.clone(),
                }
            })
            .collect();
        d.problems.sort_by_key(|p| (p.start, p.severity as u8));
        self.redraw();
    }

    fn ts_problems(&mut self, kind: &str, b: &Value) {
        let Some(path) = b["file"].as_str().map(PathBuf::from) else { return };
        let kind = kind.to_string();
        let Some(d) = self.doc_at(&path) else { return };
        // Each kind of problem comes in its own message.
        d.problems.retain(|p| p.raw["kind"] != kind.as_str());
        for x in b["diagnostics"].as_array().into_iter().flatten() {
            let (a, e) = (ts_position(&x["start"]), ts_position(&x["end"]));
            let severity = match x["category"].as_str() {
                Some("error") => Severity::Error,
                Some("warning") => Severity::Warning,
                _ => Severity::Hint,
            };
            let mut raw = x.clone();
            raw["kind"] = kind.clone().into();
            d.problems.push(Problem { start: d.from_lsp(a.0, a.1), end: d.from_lsp(e.0, e.1), severity, message: text(&x["text"]), source: "ts".into(), raw });
        }
        d.problems.sort_by_key(|p| (p.start, p.severity as u8));
        self.redraw();
    }

    /// Everything a question about a place needs, in both protocols.
    fn ask(&mut self, doc: u32, at: usize, cap: &str) -> Option<(&mut Client, Value, bool)> {
        self.server_sync(doc);
        let d = self.docs.get(&doc)?;
        let path = d.path.clone()?;
        let (line, col) = d.to_lsp(at);
        let c = self.client_of(doc)?;
        if !c.can(cap) || (c.queue.is_some() && !c.ts) {
            return None;
        }
        let ts = c.ts;
        let v = if ts { json!({"file": bg::show(&path).replace('\\', "/"), "line": line + 1, "offset": col + 1}) } else { json!({"textDocument": {"uri": to_uri(&path)}, "position": {"line": line, "character": col}}) };
        Some((c, v, ts))
    }

    pub fn ask_completion(&mut self, doc: u32, at: usize, trigger: Option<char>, done: impl FnOnce(&mut App, Vec<Completion>, bool) + 'static) -> bool {
        let Some((c, mut v, ts)) = self.ask(doc, at, "completionProvider") else { return false };
        let client = c.id;
        if ts {
            if let Some(t) = trigger {
                v["triggerCharacter"] = t.to_string().into();
            }
            c.request("completionInfo", v, move |app, r| {
                let Some(d) = app.docs.get(&doc) else { return };
                let list = r["entries"].as_array().into_iter().flatten().map(|e| {
                    let label = text(&e["name"]);
                    let span = &e["replacementSpan"];
                    let range = span.is_object().then(|| {
                        let (a, b) = (ts_position(&span["start"]), ts_position(&span["end"]));
                        (d.from_lsp(a.0, a.1), d.from_lsp(b.0, b.1))
                    });
                    Completion { insert: e["insertText"].as_str().unwrap_or(&label).into(), filter: label.clone(), kind: ts_kind(e["kind"].as_str().unwrap_or("")), detail: text(&e["source"]), snippet: e["isSnippet"] == true, range, sort: text(&e["sortText"]), more: vec![], raw: e.clone(), client, label }
                });
                let list = list.collect();
                done(app, list, r["isIncomplete"] == true);
            });
            return true;
        }
        v["context"] = match trigger {
            Some(t) if c.triggers("completionProvider").contains(t) => json!({"triggerKind": 2, "triggerCharacter": t.to_string()}),
            _ => json!({"triggerKind": 1}),
        };
        c.request("textDocument/completion", v, move |app, r| {
            let Some(d) = app.docs.get(&doc) else { return };
            let items = if r.is_array() { &r } else { &r["items"] };
            let default = &r["itemDefaults"];
            let list = items.as_array().into_iter().flatten().map(|e| {
                let label = text(&e["label"]);
                let edit = &e["textEdit"];
                let range = if edit["range"].is_object() { &edit["range"] } else { &edit["insert"] };
                let range = range.is_object().then(|| {
                    let (a, b) = (position(&range["start"]), position(&range["end"]));
                    (d.from_lsp(a.0, a.1), d.from_lsp(b.0, b.1))
                });
                let format = if e["insertTextFormat"].is_null() { &default["insertTextFormat"] } else { &e["insertTextFormat"] };
                let more = edits(&e["additionalTextEdits"]).into_iter().map(|(a, b, t)| (d.from_lsp(a.0, a.1), d.from_lsp(b.0, b.1), t)).collect();
                Completion {
                    insert: edit["newText"].as_str().or(e["insertText"].as_str()).unwrap_or(&label).into(),
                    filter: e["filterText"].as_str().unwrap_or(&label).into(),
                    kind: e["kind"].as_u64().unwrap_or(1) as u8,
                    detail: e["detail"].as_str().or(e["labelDetails"]["description"].as_str()).unwrap_or("").into(),
                    snippet: format == 2,
                    range,
                    sort: e["sortText"].as_str().unwrap_or(&label).into(),
                    more,
                    raw: e.clone(),
                    client,
                    label,
                }
            });
            let list = list.collect();
            done(app, list, r["isIncomplete"] == true);
        });
        true
    }

    /// Gets the import line that belongs to an accepted completion, if the server only tells now.
    pub fn resolve_completion(&mut self, doc: u32, at: usize, item: &Completion) {
        let raw = item.raw.clone();
        let client = item.client;
        let finish = move |app: &mut App, list: Vec<((u64, u64), (u64, u64), String)>| {
            if let Some(p) = app.docs.get(&doc).and_then(|d| d.path.clone())
                && !list.is_empty()
            {
                app.apply_file_edits(vec![(p, list)]);
            }
        };
        let Some(ts) = self.clients.iter().find(|c| c.id == client).map(|c| c.ts) else { return };
        if ts {
            if !raw["hasAction"].as_bool().unwrap_or(false) {
                return;
            }
            let Some((c, mut v, _)) = self.ask(doc, at, "") else { return };
            v["entryNames"] = json!([{"name": raw["name"], "source": raw["source"], "data": raw["data"]}]);
            c.request("completionEntryDetails", v, move |app, r| {
                let changes = &r[0]["codeActions"][0]["changes"][0]["textChanges"];
                finish(app, ts_edits(changes));
            });
        } else if item.more.is_empty()
            && let Some(c) = self.clients.iter_mut().find(|c| c.id == client)
            && c.caps["completionProvider"]["resolveProvider"] == true
        {
            c.request("completionItem/resolve", raw, move |app, r| finish(app, edits(&r["additionalTextEdits"])));
        }
    }

    pub fn ask_hover(&mut self, doc: u32, at: usize, done: impl FnOnce(&mut App, String) + 'static) {
        let Some((c, v, ts)) = self.ask(doc, at, "hoverProvider") else { return };
        c.request(if ts { "quickinfo" } else { "textDocument/hover" }, v, move |app, r| {
            let t = if ts { [parts(&r["displayString"]), parts(&r["documentation"])].join("\n\n").trim().to_string() } else { plain(&r["contents"]) };
            done(app, t)
        });
    }

    pub fn ask_signature(&mut self, doc: u32, at: usize, done: impl FnOnce(&mut App, Option<(String, (usize, usize))>) + 'static) {
        let Some((c, v, ts)) = self.ask(doc, at, "signatureHelpProvider") else { return };
        c.request(if ts { "signatureHelp" } else { "textDocument/signatureHelp" }, v, move |app, r| {
            let get = || {
                if ts {
                    let s = &r["items"][r["selectedItemIndex"].as_u64()? as usize];
                    let n = r["argumentIndex"].as_u64().unwrap_or(0) as usize;
                    let mut t = parts(&s["prefixDisplayParts"]);
                    let mut range = (0, 0);
                    for (i, p) in s["parameters"].as_array()?.iter().enumerate() {
                        if i > 0 {
                            t += &parts(&s["separatorDisplayParts"]);
                        }
                        let from = t.chars().count();
                        t += &parts(&p["displayParts"]);
                        if i == n {
                            range = (from, t.chars().count());
                        }
                    }
                    return Some((t + &parts(&s["suffixDisplayParts"]), range));
                }
                let s = &r["signatures"][r["activeSignature"].as_u64().unwrap_or(0) as usize];
                let label = s["label"].as_str()?.to_string();
                let n = s["activeParameter"].as_u64().or(r["activeParameter"].as_u64()).unwrap_or(0) as usize;
                let range = match &s["parameters"][n]["label"] {
                    Value::Array(a) => (a[0].as_u64()? as usize, a[1].as_u64()? as usize),
                    Value::String(p) => label.find(p.as_str()).map(|b| (label[..b].chars().count(), label[..b + p.len()].chars().count())).unwrap_or((0, 0)),
                    _ => (0, 0),
                };
                Some((label, range))
            };
            let out = get();
            done(app, out)
        });
    }

    /// `what` is definition or references.
    pub fn ask_places(&mut self, doc: u32, at: usize, what: &'static str, done: impl FnOnce(&mut App, Vec<Location>) + 'static) -> bool {
        let Some((c, mut v, ts)) = self.ask(doc, at, if what == "definition" { "definitionProvider" } else { "referencesProvider" }) else { return false };
        if ts {
            c.request(what, v, move |app, r| {
                let list = if r.is_array() { &r } else { &r["refs"] };
                let all = list.as_array().into_iter().flatten().map(|l| {
                    let (line, col) = ts_position(&l["start"]);
                    Location { path: PathBuf::from(text(&l["file"]).replace('/', "\\")), line, col }
                });
                let all = all.collect();
                done(app, all)
            });
            return true;
        }
        if what == "references" {
            v["context"] = json!({"includeDeclaration": true});
        }
        c.request(&format!("textDocument/{what}"), v, move |app, r| {
            let one = std::slice::from_ref(&r);
            let all = r.as_array().map_or(one, |a| a.as_slice()).iter().filter_map(|l| {
                let (uri, range) = if l["targetUri"].is_string() { (&l["targetUri"], &l["targetSelectionRange"]) } else { (&l["uri"], &l["range"]) };
                let (line, col) = position(&range["start"]);
                Some(Location { path: from_uri(uri.as_str()?)?, line, col })
            });
            let all = all.collect();
            done(app, all)
        });
        true
    }

    pub fn ask_rename(&mut self, doc: u32, at: usize, name: &str) {
        let new = name.to_string();
        let Some((c, mut v, ts)) = self.ask(doc, at, "renameProvider") else { return self.note("The language server can't rename here") };
        if ts {
            c.request("rename", v, move |app, r| {
                if r["info"]["canRename"] != true {
                    return app.note(r["info"]["localizedErrorMessage"].as_str().unwrap_or("This can't be renamed"));
                }
                let one = |l: &Value| (ts_position(&l["start"]), ts_position(&l["end"]), format!("{}{new}{}", text(&l["prefixText"]), text(&l["suffixText"])));
                let all = r["locs"].as_array().into_iter().flatten().map(|f| (PathBuf::from(text(&f["file"]).replace('/', "\\")), f["locs"].as_array().into_iter().flatten().map(one).collect())).collect();
                app.apply_file_edits(all);
            });
        } else {
            v["newName"] = new.into();
            c.request("textDocument/rename", v, |app, r| {
                let e = workspace_edit(&r);
                if e.is_empty() { app.note("Nothing was renamed") } else { app.apply_file_edits(e) }
            });
        }
    }

    /// Formats through the language server. False when it can't.
    pub fn ask_format(&mut self, doc: u32, done: impl FnOnce(&mut App) + 'static) -> bool {
        let Some(d) = self.docs.get(&doc) else { return false };
        let (tab, spaces, version, end) = (d.tab, d.spaces, d.version, d.to_lsp(d.len()));
        let Some((c, mut v, ts)) = self.ask(doc, 0, "documentFormattingProvider") else { return false };
        let finish = move |app: &mut App, list: Vec<((u64, u64), (u64, u64), String)>| {
            // Typing went on meanwhile: the answer no longer fits.
            if let Some(d) = app.docs.get(&doc)
                && d.version == version
                && let Some(p) = d.path.clone()
                && !list.is_empty()
            {
                app.apply_file_edits(vec![(p, list)]);
            }
            done(app)
        };
        if ts {
            v["endLine"] = (end.0 + 1).into();
            v["endOffset"] = (end.1 + 1).into();
            v["options"] = json!({"tabSize": tab, "indentSize": tab, "convertTabsToSpaces": spaces});
            c.request("format", v, move |app, r| finish(app, ts_edits(&r)));
        } else {
            v["options"] = json!({"tabSize": tab, "insertSpaces": spaces});
            c.request("textDocument/formatting", v, move |app, r| finish(app, edits(&r)));
        }
        true
    }

    pub fn ask_symbols(&mut self, doc: u32, done: impl FnOnce(&mut App, Vec<(String, u8, u64, u64)>) + 'static) -> bool {
        fn walk(v: &Value, depth: usize, out: &mut Vec<(String, u8, u64, u64)>) {
            for s in v.as_array().into_iter().flatten() {
                let r = if s["selectionRange"].is_object() { &s["selectionRange"] } else { &s["location"]["range"] };
                let (l, c) = position(&r["start"]);
                // Symbol kinds and completion kinds are numbered differently.
                let kind = match s["kind"].as_u64().unwrap_or(0) {
                    5 => 7,
                    6 | 9 => 2,
                    12 => 3,
                    11 => 8,
                    10 => 13,
                    22 => 20,
                    23 => 22,
                    2 | 3 | 4 => 9,
                    7 | 8 => 10,
                    14 => 21,
                    _ => 6,
                };
                out.push((format!("{}{}", "  ".repeat(depth), text(&s["name"])), kind, l, c));
                walk(&s["children"], depth + 1, out);
            }
        }
        fn walk_ts(v: &Value, depth: usize, out: &mut Vec<(String, u8, u64, u64)>) {
            for s in v.as_array().into_iter().flatten() {
                let (l, c) = ts_position(if s["nameSpan"].is_object() { &s["nameSpan"]["start"] } else { &s["spans"][0]["start"] });
                out.push((format!("{}{}", "  ".repeat(depth), text(&s["text"])), ts_kind(s["kind"].as_str().unwrap_or("")), l, c));
                walk_ts(&s["childItems"], depth + 1, out);
            }
        }
        let Some((c, v, ts)) = self.ask(doc, 0, "documentSymbolProvider") else { return false };
        c.request(if ts { "navtree" } else { "textDocument/documentSymbol" }, v, move |app, r| {
            let mut out = vec![];
            if ts { walk_ts(&r["childItems"], 0, &mut out) } else { walk(&r, 0, &mut out) }
            done(app, out)
        });
        true
    }

    /// Fixes for a place: title and what to do.
    pub fn ask_actions(&mut self, doc: u32, from: usize, to: usize, done: impl FnOnce(&mut App, Vec<(String, Value, u32)>) + 'static) -> bool {
        let Some(d) = self.docs.get(&doc) else { return false };
        let here: Vec<Value> = d.problems.iter().filter(|p| p.start <= to && p.end >= from).map(|p| p.raw.clone()).collect();
        let (a, b) = (d.to_lsp(from), d.to_lsp(to));
        let Some((c, mut v, ts)) = self.ask(doc, from, "codeActionProvider") else { return false };
        let client = c.id;
        if ts {
            let codes: Vec<&Value> = here.iter().map(|h| &h["code"]).filter(|c| c.is_number()).collect();
            let at = here.first().map_or(((a.0 + 1) as u64, (a.1 + 1) as u64, (b.0 + 1) as u64, (b.1 + 1) as u64), |h| {
                let n = |k: &str, f: &str| h[k][f].as_u64().unwrap_or(1);
                (n("start", "line"), n("start", "offset"), n("end", "line"), n("end", "offset"))
            });
            v = json!({"file": v["file"], "startLine": at.0, "startOffset": at.1, "endLine": at.2, "endOffset": at.3, "errorCodes": codes});
            c.request("getCodeFixes", v, move |app, r| {
                let all = r.as_array().into_iter().flatten().map(|f| (text(&f["description"]), json!({"ts": f["changes"]}), client)).collect();
                done(app, all)
            });
        } else {
            v = json!({"textDocument": v["textDocument"], "range": {"start": {"line": a.0, "character": a.1}, "end": {"line": b.0, "character": b.1}}, "context": {"diagnostics": here, "triggerKind": 1}});
            c.request("textDocument/codeAction", v, move |app, r| {
                let all = r.as_array().into_iter().flatten().filter(|a| a["disabled"].is_null()).map(|a| (text(&a["title"]), a.clone(), client)).collect();
                done(app, all)
            });
        }
        true
    }

    pub fn do_action(&mut self, action: Value, client: u32) {
        if action["ts"].is_array() {
            let all = action["ts"].as_array().into_iter().flatten().map(|f| (PathBuf::from(text(&f["fileName"]).replace('/', "\\")), ts_edits(&f["textChanges"]))).collect();
            return self.apply_file_edits(all);
        }
        let run = move |app: &mut App, a: Value| {
            let e = workspace_edit(&a["edit"]);
            if !e.is_empty() {
                app.apply_file_edits(e);
            }
            let cmd = if a["command"].is_object() { a["command"].clone() } else { a };
            if let (Some(name), Some(c)) = (cmd["command"].as_str(), app.clients.iter_mut().find(|c| c.id == client)) {
                c.request("workspace/executeCommand", json!({"command": name, "arguments": cmd["arguments"]}), |_, _| {});
            }
        };
        let Some(c) = self.clients.iter_mut().find(|c| c.id == client) else { return };
        if action["edit"].is_null() && action["command"].is_null() && !action["data"].is_null() { c.request("codeAction/resolve", action, run) } else { run(self, action) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris() {
        let p = Path::new("E:\\a b\\ế#1.rs");
        let u = to_uri(p);
        assert_eq!(u, "file:///E:/a%20b/%E1%BA%BF%231.rs");
        assert_eq!(from_uri(&u).unwrap(), p);
        assert_eq!(from_uri("file:///e%3A/x").unwrap(), Path::new("E:\\x"));
    }

    #[test]
    fn hover_text() {
        assert_eq!(plain(&json!({"kind": "markdown", "value": "```rust\nfn a()\n```\n---\nDoes **x**."})), "fn a()\nDoes x.");
    }
}
