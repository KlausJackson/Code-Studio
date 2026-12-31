//! What commands do, the palette, and the keyboard.

use crate::{
    app::*,
    bg,
    doc::{Severity, Sel, is_word},
    git, keys, lang, lsp, pio, search, term, tools,
    view::Move,
    win,
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    rc::Rc,
};

/// The icon of what was open lately.
pub const RECENT: u32 = 0xea82;

impl App {
    pub fn run(&mut self, id: &str) {
        self.menu = None;
        self.redraw();
        let editing = !matches!(id, "undo" | "redo") || self.focus == Focus::Editor;
        match id {
            "workbench.action.showCommands" => self.palette(">"),
            "workbench.action.quickOpen" => self.palette(""),
            "workbench.action.gotoLine" => self.palette(":"),
            "workbench.action.gotoSymbol" => self.palette("@"),
            "workbench.action.files.newUntitledFile" => self.new_file(),
            "workbench.action.files.openFile" => {
                let dir = self.path().and_then(|p| p.parent().map(Into::into)).or(self.folders.first().cloned());
                win::file_dialog(self.hwnd, "Open File", dir.as_ref()).iter().for_each(|p| self.open_any(p));
            }
            "workbench.action.files.openFolder" => {
                if let Some(d) = win::folder_dialog(self.hwnd, "Open Folder") {
                    self.open_folder(vec![d], None);
                }
            }
            "codeStudio.openProject" => self.pick_project(),
            "workbench.action.addRootFolder" => {
                if let Some(d) = win::folder_dialog(self.hwnd, "Add Folder to Workspace") {
                    if self.folders.is_empty() { self.open_folder(vec![d], None) } else { self.add_folder(d) }
                }
            }
            "workbench.action.openWorkspace" => {
                if let Some(f) = win::file_dialog(self.hwnd, "Open Workspace", None).first() {
                    self.open_any(f);
                }
            }
            "workbench.action.saveWorkspaceAs" => self.save_workspace_as(),
            "workbench.action.files.save" => self.save(),
            "workbench.action.files.saveAs" => self.save_as(),
            "workbench.action.focusActiveEditorGroup" => self.focus_group(self.group),
            "workbench.action.files.saveAll" => self.save_all(true),
            "workbench.action.closeActiveEditor" => {
                if !self.groups[self.group].tabs.is_empty() {
                    self.close_tab(self.group, self.groups[self.group].active);
                }
            }
            "workbench.action.closeAllEditors" => _ = self.close_all(),
            "workbench.action.closeOtherEditors" => self.close_others(self.group, self.groups[self.group].active),
            "workbench.action.reopenClosedEditor" => {
                while let Some(p) = self.closed.pop() {
                    if p.exists() {
                        return self.open(&p);
                    }
                }
            }
            "workbench.action.closeFolder" => self.open_folder(vec![], None),
            "workbench.action.newWindow" => {
                self.open_in_new_window(None);
            }
            "workbench.action.quit" => bg::post(|app| crate::quit(app)),
            "workbench.action.splitEditor" => self.split(),
            "workbench.action.focusFirstEditorGroup" => self.focus_group(0),
            "workbench.action.focusSecondEditorGroup" => {
                if self.groups.len() < 2 { self.split() } else { self.focus_group(1) }
            }
            "workbench.action.nextEditor" => self.next_tab(1),
            "workbench.action.previousEditor" => self.next_tab(-1),
            "workbench.action.navigateBack" => self.navigate(true),
            "workbench.action.navigateForward" => self.navigate(false),
            "workbench.action.toggleSidebarVisibility" => match self.side.take() {
                Some(s) => self.side_was = s,
                None => self.side = Some(self.side_was),
            },
            "workbench.action.togglePanel" => {
                if self.panel.is_some() { self.hide_panel() } else { self.show_terminal() }
            }
            "workbench.view.explorer" => {
                self.show_side(Side::Files);
                self.focus = Focus::Files;
            }
            "workbench.view.search" | "workbench.action.replaceInFiles" => {
                let t = self.selected_text();
                if let Some(t) = t.filter(|t| !t.contains('\n')) {
                    self.inputs.insert(Field::Search, Input::of(&t));
                    self.search_now();
                } else if let Some(i) = self.inputs.get_mut(&Field::Search) {
                    (i.anchor, i.caret) = (0, i.text.len());
                }
                self.show_side(Side::Search);
                self.search.no_replace &= !id.ends_with("replaceInFiles");
                self.focus_field(Field::Search);
            }
            "workbench.view.scm" => {
                self.show_side(Side::Git);
                self.focus_field(Field::Commit);
            }
            "workbench.view.extensions" => {
                self.show_side(Side::Extensions);
                self.focus_field(Field::Extensions);
            }
            "codeStudio.view.platformio" => self.show_side(Side::Pio),
            "codeStudio.view.agents" => {
                self.show_side(Side::Agents);
                self.find_agents();
            }
            "codeStudio.view.projects" => {
                self.show_side(Side::Projects);
                self.focus_field(Field::Projects);
                self.load_projects();
            }
            "codeStudio.openReadme" => {
                // The project of the active file, if several are open.
                let of = self.path().filter(|p| self.folders.iter().any(|f| p.starts_with(f))).map(|p| self.root_for(&p)).or(self.folders.first().cloned());
                match of {
                    Some(d) => self.open_readme(&d),
                    None => self.note("Open a folder first"),
                }
            }
            "codeStudio.openGithub" => self.open_page("GitHub"),
            "codeStudio.openPortfolio" => self.open_page("Portfolio"),
            "codeStudio.view.media" => {
                self.show_side(Side::Media);
                self.load_media();
            }
            "codeStudio.toIco" | "codeStudio.toGif" => {
                let want = if id.ends_with("Ico") { crate::media::Kind::Picture } else { crate::media::Kind::Video };
                match self.path().filter(|p| crate::media::kind(p) == Some(want)) {
                    Some(p) if id.ends_with("Ico") => self.to_ico(vec![p]),
                    Some(p) => self.to_gif(vec![p]),
                    None => self.run("codeStudio.view.media"),
                }
            }
            "codeStudio.openLlama" => self.open_llama(),
            "codeStudio.agent.pi" | "codeStudio.agent.goose" => {
                self.start_agent(if id.ends_with("pi") { "pi" } else { "goose" }, "");
            }
            "codeStudio.agent.file" => self.tell_agent(false),
            "codeStudio.agent.selection" => self.tell_agent(true),
            "latex.build" => self.build_latex(),
            "workbench.action.toggleAutoSave" => {
                let on = !self.cfg.autosave;
                self.setting("files.autoSave", if on { "afterDelay" } else { "off" }.into());
                if on {
                    self.later(Later::Autosave, 300);
                }
                self.note(if on { "Auto Save is on: files are saved a second after each change" } else { "Auto Save is off: save with Ctrl+S" });
            }
            "editor.action.toggleMinimap" => self.setting("codeStudio.codeMap", (!self.cfg.map).into()),
            "codeStudio.toggleStartup" => {
                let on = !win::starts_with_windows();
                match win::start_with_windows(on) {
                    Ok(()) => self.note(if on { "Code Studio starts when you sign in to Windows" } else { "Code Studio no longer starts with Windows" }),
                    Err(e) => self.note(&format!("Windows did not accept the change: {}", e.message())),
                }
            }
            "workbench.actions.view.problems" => {
                if self.panel == Some(Panel::Problems) { self.hide_panel() } else { self.panel = Some(Panel::Problems) }
            }
            "workbench.action.terminal.toggleTerminal" => {
                if self.panel == Some(Panel::Terminal) && self.focus == Focus::Terminal { self.hide_panel() } else { self.show_terminal() }
            }
            "workbench.action.terminal.new" => self.new_terminal(None),
            "workbench.action.terminal.kill" => self.close_terminal(self.term),
            "workbench.action.terminal.clear" => {
                if let Some(t) = self.terms.get(self.term) {
                    t.clear();
                }
            }
            "workbench.action.terminal.selectDefaultShell" => {
                let items = ["PowerShell", "Windows PowerShell", "Command Prompt", "Git Bash"].map(|s| Item::new(s, "", 0xea85)).into();
                self.pick("Shell for new terminals", items, |app, i| app.setting("terminal.integrated.defaultProfile.windows", i.label.as_str().into()));
            }
            "workbench.action.selectTheme" => self.pick_theme(),
            "workbench.action.selectIconTheme" => self.pick_icons(),
            "workbench.action.openSettings" => self.settings_file(),
            "codeStudio.openProjectSettings" => {
                let Some(f) = self.workspace.clone().or(self.folders.first().map(|f| f.join(".vscode/settings.json"))) else { return self.note("Open a folder first") };
                if !f.exists() {
                    let _ = f.parent().map(std::fs::create_dir_all);
                    let _ = std::fs::write(&f, "{\n}\n");
                }
                self.open(&f);
            }
            "workbench.action.openGlobalKeybindings" => {
                self.open_settings("keybindings.json", keys::TEMPLATE);
                let items = keys::COMMANDS.iter().map(|c| Item { hint: self.key_of(c.0), data: c.0.into(), ..Item::new(c.1, c.0, 0) }).collect();
                self.pick("Search commands and keys. Enter copies an entry for keybindings.json", items, |app, i| {
                    let t = format!("{{ \"key\": \"{}\", \"command\": \"{}\" }}", i.hint.to_lowercase(), i.data);
                    app.set_clipboard(&t, false);
                    app.note(&format!("Copied {t}"));
                });
            }
            "codeStudio.runSettings" => self.pick_run_language(),
            "codeStudio.structure" => self.make_structure(None),
            "codeStudio.structureIgnore" => self.ask_structure_skips(),
            "codeStudio.gitignore" => match self.repos.get(self.repo).map(|r| r.root.clone()).or(self.folders.first().cloned()) {
                Some(d) => self.add_gitignore(&d),
                None => self.note("Open a folder first"),
            },
            "codeStudio.openSnippets" => {
                let lang = self.doc().map_or("plaintext".into(), |d| d.lang.clone());
                self.open_settings(&format!("snippets/{lang}.json"), "{\n\t// \"Name\": { \"prefix\": \"log\", \"body\": [\"console.log($1)\", \"$0\"], \"description\": \"Print something\" }\n}\n");
            }
            "workbench.action.zoomIn" | "workbench.action.zoomOut" | "workbench.action.zoomReset" => {
                let now = self.settings.num("codeStudio.zoomLevel", 0.0);
                let to = if id.ends_with("In") { now + 1.0 } else if id.ends_with("Out") { now - 1.0 } else { 0.0 };
                self.setting("codeStudio.zoomLevel", json!(to.clamp(-6.0, 9.0)));
            }
            "editor.action.toggleWordWrap" => {
                self.setting("editor.wordWrap", if self.cfg.wrap { "off" } else { "on" }.into());
                self.groups.iter_mut().for_each(|g| g.reveal = Some(false));
            }
            "workbench.action.editor.changeLanguageMode" => self.pick_language(),
            "workbench.action.editor.changeEOL" => {
                let items = vec![Item::new("LF", "Unix, macOS", 0), Item::new("CRLF", "Windows", 0)];
                self.pick("End of line", items, |app, i| {
                    let crlf = i.label == "CRLF";
                    app.with_doc(|d| {
                        if d.crlf != crlf {
                            d.crlf = crlf;
                            d.mark_unsaved();
                        }
                    });
                });
            }
            "workbench.action.editor.changeEncoding" => {
                use crate::doc::Encoding::*;
                let all = [("UTF-8", Utf8), ("UTF-8 with BOM", Utf8Bom), ("UTF-16 LE", Utf16Le), ("UTF-16 BE", Utf16Be)];
                self.pick("Save with encoding", all.iter().map(|a| Item::new(a.0, "", 0)).collect(), move |app, i| {
                    let Some(e) = all.iter().find(|a| a.0 == i.label).map(|a| a.1) else { return };
                    app.with_doc(|d| {
                        d.encoding = e;
                        d.mark_unsaved();
                    });
                });
            }
            "editor.action.changeIndentation" => {
                let items = [("Spaces", true), ("Tabs", false)].iter().flat_map(|(n, _)| [2, 4, 8].map(|w| Item::new(format!("{n}: {w}"), "", 0).data(w.to_string()))).collect();
                self.pick("Indent with", items, |app, i| {
                    let (w, spaces) = (i.data.parse().unwrap_or(4), i.label.starts_with('S'));
                    app.with_doc(|d| d.set_tab(w, spaces));
                });
            }
            "undo" | "redo" if editing => self.edit(|v, d, _, _| v.undo(d, id == "redo")),
            "editor.action.clipboardCutAction" => {
                self.copy_text();
                self.edit(|v, d, _, _| if v.sels.iter().all(Sel::is_empty) { v.delete_lines(d) } else { v.insert(d, "") });
            }
            "editor.action.clipboardCopyAction" => self.copy_text(),
            "editor.action.clipboardPasteAction" => {
                if let Some((t, line)) = win::clipboard(self.hwnd) {
                    self.edit(|v, d, _, _| v.paste(d, &t.replace("\r\n", "\n"), line));
                }
            }
            "editor.action.selectAll" => self.edit(|v, d, _, _| {
                v.set(Sel::new(0, d.len()));
                vec![]
            }),
            "actions.find" => self.open_find(false),
            "editor.action.startFindReplaceAction" => self.open_find(true),
            "editor.action.nextMatchFindAction" => self.find_next(1),
            "editor.action.previousMatchFindAction" => self.find_next(-1),
            "editor.action.addSelectionToNextFindMatch" => self.view_only(|v, d| v.select_next(d)),
            "editor.action.selectHighlights" => self.view_only(|v, d| v.select_all_like(d)),
            "editor.action.insertCursorAbove" => self.view_only(|v, d| v.add_caret(d, false)),
            "editor.action.insertCursorBelow" => self.view_only(|v, d| v.add_caret(d, true)),
            "expandLineSelection" => self.view_only(|v, d| v.select_line(d)),
            "editor.action.commentLine" => self.edit(|v, d, c, _| v.toggle_comment(d, c)),
            "editor.action.blockComment" => self.edit(|v, d, c, _| v.toggle_block(d, c)),
            "editor.action.indentLines" => self.edit(|v, d, _, _| v.indent(d, true)),
            "editor.action.outdentLines" => self.edit(|v, d, _, _| v.indent(d, false)),
            "editor.action.moveLinesUpAction" => self.edit(|v, d, _, _| v.move_lines(d, false)),
            "editor.action.moveLinesDownAction" => self.edit(|v, d, _, _| v.move_lines(d, true)),
            "editor.action.copyLinesUpAction" => self.edit(|v, d, _, _| v.copy_lines(d, false)),
            "editor.action.copyLinesDownAction" => self.edit(|v, d, _, _| v.copy_lines(d, true)),
            "editor.action.deleteLines" => self.edit(|v, d, _, _| v.delete_lines(d)),
            "editor.action.insertLineAfter" => self.edit(|v, d, c, _| v.open_line(d, true, c)),
            "editor.action.insertLineBefore" => self.edit(|v, d, c, _| v.open_line(d, false, c)),
            "editor.action.sortLinesAscending" => self.lines(|mut l| {
                l.sort();
                l
            }),
            "editor.action.transformToUppercase" => self.transform(|t| t.to_uppercase()),
            "editor.action.transformToLowercase" => self.transform(|t| t.to_lowercase()),
            "editor.action.trimTrailingWhitespace" => self.lines(|l| l.into_iter().map(|l| l.trim_end().to_string()).collect()),
            "editor.action.jumpToBracket" => {
                let to = self.doc().zip(self.view()).and_then(|(d, v)| {
                    let p = v.main().head;
                    d.matching(&self.reg, p).or_else(|| d.matching(&self.reg, p.checked_sub(1)?))
                });
                if let Some(p) = to {
                    self.select(Sel::at(p), false);
                }
            }
            "editor.fold" | "editor.unfold" => {
                let want = id == "editor.fold";
                self.view_only(|v, d| {
                    let line = d.line_of(v.main().head);
                    // The caret may be in the middle of the block.
                    let at = (0..=line).rev().find(|l| d.fold_range(*l).is_some_and(|r| *l == line || r.contains(&line)));
                    if let Some(l) = at.filter(|l| v.is_folded(*l) != want) {
                        v.toggle_fold(d, l);
                    }
                });
            }
            "editor.foldAll" => self.view_only(|v, d| v.fold_all(d, true)),
            "editor.unfoldAll" => self.view_only(|v, d| v.fold_all(d, false)),
            "editor.action.formatDocument" => {
                if let Some(id) = self.doc().map(|d| d.id) {
                    self.format(id, |_| ());
                }
            }
            "editor.action.rename" => self.rename_symbol(),
            "editor.action.revealDefinition" => self.definition(),
            "editor.action.goToReferences" => self.references(),
            "editor.action.quickFix" => self.quick_fix(),
            "editor.action.triggerSuggest" => self.suggest_now(None),
            "editor.action.triggerParameterHints" => self.signature(),
            "editor.action.showHover" => {
                if let Some((d, at)) = self.doc().map(|d| d.id).zip(self.view().map(|v| v.main().head)) {
                    let c = self.caret.unwrap_or_default();
                    self.show_hover(d, at, (c.x, c.y), true);
                }
            }
            "editor.action.marker.nextInFiles" => self.next_problem(1),
            "editor.action.marker.prevInFiles" => self.next_problem(-1),
            "codeStudio.restartServers" => self.servers_restart(),
            "codeStudio.runFile" => self.run_file(false),
            "codeStudio.debugFile" => self.run_file(true),
            "workbench.action.tasks.runTask" => self.pick_task(),
            "workbench.action.tasks.configure" => {
                let Some(f) = self.folders.first().map(|f| f.join(".vscode/tasks.json")) else { return self.note("Open a folder first") };
                if !f.exists() {
                    let _ = f.parent().map(std::fs::create_dir_all);
                    let _ = std::fs::write(&f, "{\n\t\"version\": \"2.0.0\",\n\t\"tasks\": [\n\t\t{ \"label\": \"build\", \"type\": \"shell\", \"command\": \"echo\", \"args\": [\"Hello\"] }\n\t]\n}\n");
                }
                self.open(&f);
            }
            "markdown.showPreviewToSide" => self.preview(),
            "revealInExplorer" => {
                if let Some(p) = self.path().or(self.folders.first().cloned()) {
                    win::reveal(&p);
                }
            }
            "copyFilePath" => {
                if let Some(p) = self.path() {
                    self.set_clipboard(&bg::show(&p), false);
                }
            }
            "copyRelativeFilePath" => {
                if let Some(p) = self.path() {
                    self.set_clipboard(&search::relative(&self.folders, &p, false), false);
                }
            }
            "explorer.newFile" => self.start_name(None, false),
            "explorer.newFolder" => self.start_name(None, true),
            "workbench.action.compareWithSaved" => {
                let Some((name, path, now)) = self.doc().and_then(|d| Some((d.name.clone(), d.path.clone()?, d.text.to_string()))) else { return };
                let saved = std::fs::read(&path).map(|b| crate::doc::decode(&b).0.replace("\r\n", "\n")).unwrap_or_default();
                self.open_diff(&format!("{name} (Unsaved)"), &name, &saved, &now, Some(path), false);
            }
            "workbench.extensions.action.installVSIX" => {
                for f in win::file_dialog(self.hwnd, "Install from VSIX", None) {
                    self.install_vsix(f);
                }
            }
            "platformio.build" => self.pio_task("Build", "run"),
            "platformio.upload" => self.pio_task("Upload", "run -t upload"),
            "platformio.monitor" => self.pio_task("Serial Monitor", "device monitor"),
            "platformio.uploadMonitor" => self.pio_task("Upload and Monitor", "run -t upload -t monitor"),
            "platformio.clean" => self.pio_task("Clean", "run -t clean"),
            "platformio.new" => self.pio_new(),
            "platformio.index" => self.pio_index(),
            "platformio.home" => self.pio_home(),
            "platformio.port" => bg::run(pio::ports, |app, ports| {
                let mut items = vec![Item::new("Automatic", "Let PlatformIO find the board", 0xeb2d)];
                items.extend(ports.into_iter().map(|(p, d)| Item::new(&p, d, 0xeb2d).data(p.clone())));
                app.pick("Serial port", items, |app, i| app.pio_port = Some(i.data.clone()).filter(|d| !d.is_empty()));
            }),
            "platformio.env" => {
                let mut items = vec![Item::new("Default", "The default environments", 0xeabe).data("0/0")];
                items.clear();
                for (n, p) in self.projects.iter().enumerate() {
                    let name = file_name(&p.dir);
                    items.push(Item::new(format!("Default ({name})"), "", 0xeabe).data(format!("{n}/0")));
                    items.extend(p.envs.iter().enumerate().map(|(i, e)| Item::new(&e.name, format!("{} · {name}", e.board), 0xeabe).data(format!("{n}/{}", i + 1))));
                }
                self.pick("PlatformIO environment", items, |app, i| {
                    let (p, e) = i.data.split_once('/').unwrap_or(("0", "0"));
                    (app.pio_project, app.pio_env) = (p.parse().unwrap_or(0), e.parse().unwrap_or(0));
                });
            }
            "workbench.action.reloadWindow" => {
                self.load_settings();
                self.reload_extensions();
            }
            _ => self.run_git(id),
        }
    }

    /// For commands that turn something on or off: whether it is on.
    pub fn state_of(&self, id: &str) -> Option<bool> {
        match id {
            "workbench.action.toggleAutoSave" => Some(self.cfg.autosave),
            "editor.action.toggleWordWrap" => Some(self.cfg.wrap),
            "editor.action.toggleMinimap" => Some(self.cfg.map),
            "codeStudio.toggleStartup" => Some(win::starts_with_windows()),
            _ => None,
        }
    }

    fn run_git(&mut self, id: &str) {
        let here = self.path().and_then(|p| self.in_repo(&p));
        match id {
            "git.refresh" => self.git_refresh(),
            "git.commit" => {
                self.show_side(Side::Git);
                self.commit();
            }
            "git.stageAll" => self.git("Stage", &["add", "-A"]),
            "git.unstageAll" => self.git("Unstage", &["reset", "-q"]),
            "git.stage" => {
                if let Some((_, rel)) = here {
                    self.git("Stage", &["add", "--", &rel]);
                }
            }
            "git.openChange" => {
                let Some((root, rel)) = here else { return };
                let Some(i) = self.repos.iter().position(|r| r.root == root) else { return };
                self.repo = i;
                let c = self.repos[i].changes.iter().find(|c| c.path == rel).cloned().map(|c| (c, false)).or_else(|| self.repos[i].staged.iter().find(|c| c.path == rel).cloned().map(|c| (c, true)));
                match c {
                    Some((c, staged)) => self.open_change(&c, staged, false),
                    None => self.note("This file has no changes"),
                }
            }
            "git.fileHistory" => {
                let Some((root, rel)) = here else { return };
                let (r2, rel2) = (root.clone(), rel.clone());
                bg::run(
                    move || git::log(&r2, Some(&rel2), false),
                    move |app, log| {
                        let items = log.into_iter().map(|c| Item::new(c.subject, format!("{} · {}", c.author, c.when), 0xeafc).data(c.hash)).collect();
                        app.repo = app.repos.iter().position(|r| r.root == root).unwrap_or(0);
                        app.pick("Commits that changed this file", items, move |app, i| app.open_commit_file(&i.data, &git::Change { path: rel.clone(), kind: git::Kind::Modified, from: None }));
                    },
                );
            }
            "git.sync" => self.sync(),
            "git.pull" => self.git("Pull", &["pull", "--no-edit"]),
            "git.push" => {
                if self.repos.get(self.repo).is_some_and(|r| r.upstream.is_none()) { self.publish() } else { self.git("Push", &["push"]) }
            }
            "git.fetch" => self.git("Fetch", &["fetch", "--all", "--prune"]),
            "git.checkout" => self.pick_branch("Switch to branch", true, |app, i| {
                if i.data == "+" {
                    return app.run("git.branch");
                }
                // A remote branch gets a local one that follows it.
                match i.data.strip_prefix("remote:") {
                    Some(r) => app.git("Switch", &["switch", "--track", r]),
                    None => app.git("Switch", &["switch", &i.data]),
                }
            }),
            "git.branch" => self.ask_text("Name of the new branch", "", |app, n| app.git("Create branch", &["switch", "-c", &n.trim().replace(' ', "-")])),
            "git.merge" => self.pick_branch("Merge into the current branch", false, |app, i| app.git("Merge", &["merge", "--no-edit", i.data.trim_start_matches("remote:")])),
            "git.deleteBranch" => self.pick_branch("Delete branch", false, |app, i| {
                if i.data.starts_with("remote:") {
                    return app.note("Only local branches can be deleted here");
                }
                app.git("Delete branch", &["branch", "-d", &i.data]);
            }),
            "git.mergeAbort" => self.git("Abort merge", &["merge", "--abort"]),
            "git.stash" => self.git("Stash", &["stash", "push", "--include-untracked"]),
            "git.stashPop" => self.git("Pop stash", &["stash", "pop"]),
            "git.undoCommit" => {
                if win::ask(self.hwnd, "Undo the last commit?", "Its changes stay, and are staged.", false) == Some(true) {
                    self.git("Undo commit", &["reset", "--soft", "HEAD~1"]);
                }
            }
            "git.amend" => {
                let text = self.inputs.get(&Field::Commit).map(Input::get).unwrap_or_default();
                if text.trim().is_empty() { self.git("Amend", &["commit", "--amend", "--no-edit"]) } else { self.git("Amend", &["commit", "--amend", "-m", &text]) }
            }
            "git.init" => {
                let Some(f) = self.folders.first() else { return self.note("Open a folder first") };
                match git::git(f, &["init"]) {
                    Ok(_) => self.git_refresh(),
                    Err(e) => self.note(&e),
                }
            }
            "git.clone" => self.clone_repository(),
            "github.publish" => self.put_many_on_github(),
            "github.signIn" => self.github_sign_in(),
            "codeStudio.toggleBranches" => {
                self.log_all = !self.log_all;
                self.scroll.remove(&Area::History);
                self.load_log();
                self.later(Later::Session, 500);
            }
            "codeStudio.compareAsText" => self.swap_versions(),
            "codeStudio.reopenDiagram" => self.swap_diagram(),
            "codeStudio.drawioTheme" => self.pick_drawio_theme(),
            "codeStudio.agentModel" => self.pick_model(),
            "codeStudio.stopLlama" => self.stop_llama(|_| ()),
            _ => self.note(&format!("There is no command {id} here")),
        }
    }

    // --- small helpers ---

    fn with_doc(&mut self, f: impl FnOnce(&mut crate::doc::Doc)) {
        if let Some(d) = self.view().map(|v| v.doc).and_then(|d| self.docs.get_mut(&d)) {
            f(d);
            self.redraw();
        }
    }

    pub fn view_only(&mut self, f: impl FnOnce(&mut crate::view::View, &crate::doc::Doc)) {
        self.edit(|v, d, _, _| {
            f(v, d);
            vec![]
        });
    }

    fn lines(&mut self, f: impl Fn(Vec<String>) -> Vec<String>) {
        self.edit(|v, d, _, _| {
            let s = v.main();
            let (a, b) = if s.is_empty() { (0, d.line_count() - 1) } else { (d.line_of(s.start()), d.line_of(s.end())) };
            let new = f((a..=b).map(|l| d.line_text(l)).collect()).join("\n");
            let r = d.line_start(a)..d.line_end(b);
            v.change_around(d, vec![(r, new)])
        });
    }

    fn transform(&mut self, f: impl Fn(&str) -> String) {
        self.edit(|v, d, _, _| {
            let e = v.sels.iter().map(|s| if s.is_empty() { d.word_at(s.head) } else { s.range() }).map(|r| (r.clone(), f(&d.slice(r)))).collect();
            v.change_around(d, e)
        });
    }

    pub fn selected_text(&self) -> Option<String> {
        let (d, v) = (self.doc()?, self.view()?);
        let s = v.main();
        (!s.is_empty()).then(|| d.slice(s.range()))
    }

    fn copy_text(&mut self) {
        if let Some((t, line)) = self.doc().zip(self.view()).map(|(d, v)| v.copied(d)) {
            self.set_clipboard(&t, line);
        } else if let Some(Tab { body: Body::Diff(d), .. }) = self.tab() {
            let t = d.right.text.to_string();
            self.set_clipboard(&t, false);
        }
    }

    pub fn show_side(&mut self, s: Side) {
        self.side = Some(s);
        self.side_was = s;
        if s == Side::Git {
            self.load_log();
        }
        self.redraw();
    }

    fn show_terminal(&mut self) {
        if self.terms.is_empty() {
            return self.new_terminal(None);
        }
        self.panel = Some(Panel::Terminal);
        self.focus = Focus::Terminal;
        self.wake_caret();
    }

    pub fn hide_panel(&mut self) {
        self.panel = None;
        self.panel_big = false;
        self.focus = Focus::Editor;
    }

    pub fn focus_field(&mut self, f: Field) {
        self.inputs.entry(f).or_default();
        self.focus = Focus::Field(f);
        win::take_keyboard(self.hwnd);
        self.wake_caret();
        self.redraw();
    }

    pub fn focus_group(&mut self, i: usize) {
        if i < self.groups.len() {
            self.group = i;
            self.shown();
        }
    }

    fn next_tab(&mut self, by: isize) {
        let g = &mut self.groups[self.group];
        if !g.tabs.is_empty() {
            g.active = (g.active as isize + by).rem_euclid(g.tabs.len() as isize) as usize;
            self.shown();
        }
    }

    pub fn close_others(&mut self, g: usize, keep: usize) {
        for t in (0..self.groups[g].tabs.len()).rev() {
            if t != keep && !self.close_tab(g, t) {
                return;
            }
        }
    }

    /// Shows the same text a second time, beside the first.
    pub fn split(&mut self) {
        let Some(v) = self.view() else { return };
        let mut new = crate::view::View::new(v.doc);
        (new.sels, new.top) = (v.sels.clone(), v.top);
        let (path, title) = self.tab().map(|t| (t.path.clone(), t.title.clone())).unwrap_or_default();
        let weight = self.groups[self.group].weight / 2.0;
        self.groups[self.group].weight = weight;
        self.groups.insert(self.group + 1, Group { weight, tabs: vec![Tab { body: Body::Text(new), path, title, preview: false }], ..Default::default() });
        self.group += 1;
        self.shown();
    }

    pub fn key_of(&self, cmd: &str) -> String {
        self.keys.iter().find(|b| b.command == cmd).map(|b| keys::pretty(&b.keys)).unwrap_or_default()
    }

    // --- the palette ---

    pub fn palette(&mut self, start: &str) {
        self.cancel_palette();
        self.palette = Some(Palette { kind: Pick::Files, hint: "File name. Start with > for commands, : for a line, @ for symbols".into(), items: vec![], shown: vec![], sel: 0, done: Rc::new(|_, _| ()), moved: None, cancel: None, remove: None });
        let mut i = Input::of(start);
        i.anchor = i.caret;
        self.inputs.insert(Field::Palette, i);
        self.focus_field(Field::Palette);
        self.palette_changed();
    }

    pub fn pick(&mut self, hint: &str, items: Vec<Item>, done: impl Fn(&mut App, &Item) + 'static) {
        self.cancel_palette();
        self.palette = Some(Palette { kind: Pick::List, hint: hint.into(), items, shown: vec![], sel: 0, done: Rc::new(done), moved: None, cancel: None, remove: None });
        self.inputs.insert(Field::Palette, Input::default());
        self.focus_field(Field::Palette);
        self.palette_changed();
    }

    pub fn ask_text(&mut self, hint: &str, text: &str, done: impl Fn(&mut App, &str) + 'static) {
        self.cancel_palette();
        let done = Rc::new(move |app: &mut App, i: &Item| done(app, &i.label));
        self.palette = Some(Palette { kind: Pick::Text, hint: hint.into(), items: vec![], shown: vec![], sel: 0, done, moved: None, cancel: None, remove: None });
        self.inputs.insert(Field::Palette, Input::of(text));
        self.focus_field(Field::Palette);
    }

    pub fn cancel_palette(&mut self) {
        if let Some(p) = self.palette.take() {
            if let Some(c) = p.cancel {
                c(self);
            }
            self.focus = Focus::Editor;
            if let Some(Tab { body: Body::Web(w), .. }) = self.tab() {
                let id = w.id;
                self.focus = Focus::Web;
                crate::web::focus(id);
            }
            self.redraw();
        }
    }

    /// The text in the palette changed: find what fits.
    pub fn palette_changed(&mut self) {
        let text = self.inputs.get(&Field::Palette).map(Input::get).unwrap_or_default();
        let Some(mut p) = self.palette.take() else { return };
        self.scroll.remove(&Area::Palette);
        if p.kind != Pick::List && p.kind != Pick::Text {
            let kind = match text.chars().next() {
                Some('>') => Pick::Commands,
                Some(':') => Pick::Line,
                Some('@') => Pick::Symbols,
                _ => Pick::Files,
            };
            let new = kind != p.kind || p.items.is_empty();
            p.kind = kind;
            match kind {
                Pick::Commands if new => {
                    p.items = keys::COMMANDS.iter().map(|c| Item { hint: self.key_of(c.0), data: c.0.into(), ..Item::new(c.1, self.state_of(c.0).map_or("", |on| if on { "Enabled" } else { "Disabled" }), 0) }).collect();
                    p.done = Rc::new(|app, i| app.run(&i.data));
                }
                Pick::Files => {
                    self.find_files(&mut p, &text);
                    self.palette = Some(p);
                    return self.redraw();
                }
                Pick::Line => {
                    let n = self.doc().map_or(0, |d| d.line_count());
                    let (l, c) = text[1..].split_once([':', ',']).unwrap_or((&text[1..], "1"));
                    let line: usize = l.trim().parse().unwrap_or(0);
                    let col: usize = c.trim().parse().unwrap_or(1);
                    p.items = vec![if line == 0 { Item::new(format!("Type a line number from 1 to {n}"), "", 0) } else { Item::new(format!("Go to line {}", line.min(n)), "", 0) }];
                    p.shown = vec![(0, vec![])];
                    p.done = Rc::new(move |app, _| if line > 0 { app.go_to(line - 1, col.saturating_sub(1)) });
                    self.palette = Some(p);
                    return self.redraw();
                }
                Pick::Symbols if new => {
                    p.items = vec![];
                    self.palette = Some(p);
                    self.load_symbols();
                    return;
                }
                _ => {}
            }
        }
        let query = if matches!(p.kind, Pick::Commands | Pick::Symbols) { text.get(1..).unwrap_or("") } else { &text };
        let mut found: Vec<(i32, usize, Vec<usize>)> = p
            .items
            .iter()
            .enumerate()
            .filter_map(|(n, i)| {
                let m = search::fuzzy(query, &i.label).map(|(s, m)| (s + 5, n, m));
                m.or_else(|| search::fuzzy(query, &i.detail).map(|(s, _)| (s - 30, n, vec![]))).or_else(|| (!i.hint.is_empty() && i.hint.to_lowercase().contains(&query.to_lowercase())).then_some((0, n, vec![])))
            })
            .collect();
        if !query.is_empty() {
            found.sort_by_key(|f| (-f.0, f.1));
        }
        p.shown = found.into_iter().map(|f| (f.1, f.2)).collect();
        p.sel = p.sel.min(p.shown.len().saturating_sub(1));
        if !query.is_empty() {
            p.sel = 0;
        }
        self.palette = Some(p);
        self.palette_moved();
    }

    fn find_files(&mut self, p: &mut Palette, text: &str) {
        let (text, line) = match text.rsplit_once(':') {
            Some((t, l)) if !t.is_empty() && l.chars().all(|c| c.is_ascii_digit()) => (t, l.parse::<usize>().ok()),
            _ => (text, None),
        };
        let folders = self.folders.clone();
        let names = match &self.names {
            Some(n) => n.clone(),
            None => {
                self.names = Some(Rc::default());
                bg::run(
                    move || search::files(&folders),
                    |app, n| {
                        app.names = Some(Rc::new(n));
                        if app.palette.as_ref().is_some_and(|p| p.kind == Pick::Files) {
                            app.palette_changed();
                        }
                    },
                );
                Rc::default()
            }
        };
        let open: Vec<PathBuf> = self.groups.iter().flat_map(|g| &g.tabs).filter_map(|t| t.path.clone()).chain(self.closed.iter().rev().cloned()).collect();
        let now = self.path();
        let mut seen = HashSet::new();
        let recent = open.iter().filter(|p| Some(*p) != now.as_ref() && seen.insert((*p).clone())).map(|p| (search::relative(&self.folders, p, self.folders.len() > 1), p.clone()));
        let mut found: Vec<(i32, String, PathBuf, Vec<usize>)> = vec![];
        for (i, (name, path)) in recent.enumerate() {
            if let Some((s, m)) = search::fuzzy(text, &name) {
                found.push((s + 12 - i.min(10) as i32, name, path, m));
            }
        }
        for (name, path) in names.iter() {
            if text.is_empty() && found.len() > 60 {
                break;
            }
            if let Some((s, m)) = search::fuzzy(text, name)
                && !seen.contains(path)
            {
                found.push((s, name.clone(), path.clone(), m));
            }
        }
        if !text.is_empty() {
            found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.len().cmp(&b.1.len())));
        }
        found.truncate(100);
        p.items.clear();
        p.shown.clear();
        p.sel = 0;
        for (i, (_, rel, path, m)) in found.into_iter().enumerate() {
            // The name comes first here, the folder after it.
            let cut = rel.rfind('/').map_or(0, |i| rel[..i + 1].chars().count());
            let dir = rel.rsplit_once('/').map_or("", |r| r.0).to_string();
            p.items.push(Item { icon: u32::MAX, ..Item::new(file_name(&path), dir, 0).data(bg::show(&path)) });
            p.shown.push((i, m.into_iter().filter_map(|c| c.checked_sub(cut)).collect()));
        }
        p.done = Rc::new(move |app, i| {
            let at = line.map(|l| (l.saturating_sub(1), 0));
            app.open_at(Path::new(&i.data), at, false)
        });
    }

    fn load_symbols(&mut self) {
        let Some(id) = self.doc().map(|d| d.id) else { return };
        let show = |app: &mut App, list: Vec<Item>| {
            if let Some(p) = &mut app.palette
                && p.kind == Pick::Symbols
                && !list.is_empty()
            {
                p.items = list;
                p.done = Rc::new(|app, i| {
                    let (l, c) = i.data.split_once(':').unwrap_or(("0", "0"));
                    let at = app.doc().map(|d| d.from_lsp(l.parse().unwrap_or(0), c.parse().unwrap_or(0)));
                    if let Some(at) = at {
                        app.select(Sel::at(at), true);
                    }
                });
                app.palette_changed();
            }
        };
        let own = self.outline(id);
        let asked = self.ask_symbols(id, move |app, l| {
            let list = l.into_iter().map(|(n, k, line, col)| Item::new(n, format!("line {}", line + 1), symbol_icon(k)).data(format!("{line}:{col}"))).collect();
            show(app, list);
        });
        if !asked {
            show(self, own);
        }
        self.redraw();
    }

    /// Names that the colouring marks as definitions, for files without a language server.
    fn outline(&self, id: u32) -> Vec<Item> {
        let Some(d) = self.docs.get(&id) else { return vec![] };
        let mut out = vec![];
        let mut kinds = std::collections::HashMap::new();
        for l in 0..d.line_count().min(50_000) {
            let tokens = d.tokens(l);
            let mut text = None;
            for (i, t) in tokens.iter().enumerate() {
                let kind = *kinds.entry(t.scope).or_insert_with(|| {
                    let n = self.reg.scopes.names(t.scope);
                    let has = |p: &str| n.iter().any(|s| s.starts_with(p));
                    if has("meta.function-call") || has("meta.preprocessor") { 0 } else if has("entity.name.function") { 12 } else if has("entity.name.type") || has("entity.name.class") || has("entity.name.section") || has("entity.name.struct") { 5 } else { 0 }
                });
                if kind > 0 {
                    let text = text.get_or_insert_with(|| d.line_text(l));
                    let end = tokens.get(i + 1).map_or(text.len(), |t| t.start as usize).min(text.len());
                    let name = text.get(t.start as usize..end).unwrap_or("").trim();
                    if !name.is_empty() {
                        out.push(Item::new(name, format!("line {}", l + 1), symbol_icon(kind)).data(format!("{l}:{}", t.start)));
                        break;
                    }
                }
            }
        }
        out
    }

    fn palette_moved(&mut self) {
        self.redraw();
        let Some(p) = &self.palette else { return };
        if let (Some(f), Some(i)) = (p.moved.clone(), p.shown.get(p.sel).map(|s| s.0)) {
            let mut p = self.palette.take().unwrap();
            let item = std::mem::replace(&mut p.items[i], Item::new("", "", 0));
            f(self, &item);
            p.items[i] = item;
            self.palette = Some(p);
        }
    }

    pub fn palette_done(&mut self) {
        let Some(mut p) = self.palette.take() else { return };
        self.focus = Focus::Editor;
        self.wake_caret();
        self.redraw();
        let text = self.inputs.get(&Field::Palette).map(Input::get).unwrap_or_default();
        if p.kind == Pick::Text {
            if !text.trim().is_empty() {
                (p.done)(self, &Item::new(text, "", 0));
            }
            return;
        }
        if let Some((i, _)) = p.shown.get(p.sel) {
            let item = p.items.swap_remove(*i);
            (p.done)(self, &item);
        } else if let Some(c) = p.cancel {
            c(self);
        }
    }

    /// The cross at the end of an item.
    pub fn palette_remove(&mut self, n: usize) {
        let Some(p) = &mut self.palette else { return };
        let Some((i, f)) = p.shown.get(n).map(|s| s.0).zip(p.remove.as_ref().map(|r| r.1.clone())) else { return };
        let item = p.items.remove(i);
        f(self, &item);
        let top = self.scroll.get(&Area::Palette).copied();
        self.palette_changed();
        if let Some(t) = top {
            self.scroll.insert(Area::Palette, t);
        }
    }

    fn palette_key(&mut self, vk: u16) -> bool {
        let n = self.palette.as_ref().map_or(0, |p| p.shown.len());
        let step: isize = match vk {
            0x26 => -1,
            0x28 => 1,
            0x21 => -10,
            0x22 => 10,
            0x0d => {
                self.palette_done();
                return true;
            }
            0x1b => {
                self.cancel_palette();
                return true;
            }
            _ => return false,
        };
        if let Some(p) = &mut self.palette
            && n > 0
        {
            p.sel = if step.abs() == 1 { (p.sel as isize + step).rem_euclid(n as isize) as usize } else { p.sel.saturating_add_signed(step).min(n - 1) };
            let (row, h) = (self.px(30.0) as f32, self.areas.iter().find(|a| a.1 == Area::Palette).map_or(300.0, |a| a.0.h as f32));
            let y = self.palette.as_ref().map_or(0, |p| p.sel) as f32 * row;
            let top = self.scroll.entry(Area::Palette).or_default();
            *top = top.clamp((y + row - h).clamp(0.0, y), y);
        }
        self.palette_moved();
        true
    }

    // --- choices ---

    fn pick_theme(&mut self) {
        let before = self.reg.theme.name.clone();
        let mut all: Vec<_> = self.index.themes.iter().map(|t| (t.ui != "vs-dark", t.label.clone(), t.id.clone(), t.ui.clone())).collect();
        all.sort();
        let current = self.settings.str("workbench.colorTheme", "Dark Modern").to_string();
        let sel = all.iter().position(|t| t.1 == current || t.2 == current).unwrap_or(0);
        let items = all.into_iter().map(|t| Item::new(t.1, match t.3.as_str() { "vs-dark" => "dark", "vs" => "light", _ => "high contrast" }, 0xeac6).data(t.2)).collect();
        self.pick("Color theme (up and down show how it looks)", items, |app, i| {
            let id = if i.data.is_empty() { &i.label } else { &i.data };
            app.setting("workbench.colorTheme", id.as_str().into());
        });
        if let Some(p) = &mut self.palette {
            p.sel = sel;
            p.moved = Some(Rc::new(|app, i| {
                let id = if i.data.is_empty() { i.label.clone() } else { i.data.clone() };
                app.set_theme(&id)
            }));
            let _ = before;
            p.cancel = Some(Rc::new(move |app| app.set_theme(&current)));
        }
        self.palette_key(0);
        self.show_selected();
    }

    fn show_selected(&mut self) {
        let y = self.palette.as_ref().map_or(0, |p| p.sel) as f32 * self.px(30.0) as f32;
        self.scroll.insert(Area::Palette, (y - 150.0).max(0.0));
    }

    fn pick_icons(&mut self) {
        let current = self.settings.str("workbench.iconTheme", "vs-seti").to_string();
        let mut items = vec![Item::new("None", "No icons", 0xea7b)];
        items.extend(self.index.icon_themes.iter().map(|t| Item::new(&t.label, &t.id, 0xea7b).data(&t.id)));
        self.pick("File icon theme", items, |app, i| app.setting("workbench.iconTheme", i.data.as_str().into()));
        if let Some(p) = &mut self.palette {
            p.sel = p.items.iter().position(|i| i.data == current).unwrap_or(0);
            p.moved = Some(Rc::new(|app, i| app.set_icons(&i.data)));
            p.cancel = Some(Rc::new(move |app| app.set_icons(&current)));
        }
    }

    pub fn pick_language(&mut self) {
        let mut items: Vec<Item> = self.index.languages.iter().map(|l| Item::new(&l.name, &l.id, 0xeac4).data(&l.id)).collect();
        items.sort_by_key(|i| i.label.to_lowercase());
        items.insert(0, Item::new("Plain Text", "plaintext", 0xeac4).data("plaintext"));
        self.pick("Language of this file", items, |app, i| {
            let Some(id) = app.doc().map(|d| d.id) else { return };
            app.server_close(id);
            if let Some(d) = app.docs.get_mut(&id) {
                d.set_language(&i.data, &mut app.reg, &app.index);
            }
            app.server_open(id);
            app.redraw();
        });
    }

    fn pick_branch(&mut self, hint: &'static str, new: bool, done: impl Fn(&mut App, &Item) + 'static + Send) {
        let Some((root, now)) = self.repos.get(self.repo).map(|r| (r.root.clone(), r.branch.clone())) else { return self.note("There is no Git repository here") };
        bg::run(
            move || {
                let mut all = git::branches(&root);
                // The current one can't be merged into itself, deleted or switched to.
                all.retain(|b| b.1 || b.0 != now);
                all
            },
            move |app, all| {
                let mut items = vec![];
                if new {
                    items.push(Item::new("Create new branch…", "", 0xea60).data("+"));
                }
                items.extend(all.into_iter().map(|(name, remote, when)| Item::new(&name, when, if remote { 0xebaa } else { 0xec6f }).data(if remote { format!("remote:{name}") } else { name.clone() })));
                app.pick(hint, items, done);
            },
        );
    }

    fn pick_project(&mut self) {
        let recent: Vec<PathBuf> = self.recent.clone();
        let base: Vec<String> = self.settings.trusted("projectManager.git.baseFolders").as_array().into_iter().flatten().filter_map(|b| b.as_str()).map(Into::into).collect();
        let saved = std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Code/User/globalStorage/alefragnani.project-manager/projects.json"));
        let home = std::env::var("USERPROFILE").unwrap_or_default();
        bg::run(
            move || {
                let mut items: Vec<Item> = vec![];
                let mut seen = HashSet::new();
                let mut add = |p: &Path, what: &str, icon| {
                    if seen.insert(path_key(p)) && p.exists() {
                        items.push(Item::new(file_name(p).trim_end_matches(".code-workspace"), format!("{what}{}", bg::show(p)), icon).data(bg::show(p)));
                    }
                };
                recent.iter().for_each(|p| add(p, "", RECENT));
                let v = saved.and_then(|f| std::fs::read(f).ok()).and_then(|b| crate::json::parse_bytes(&b)).unwrap_or_default();
                for p in v.as_array().into_iter().flatten().filter(|p| p["enabled"] != false) {
                    add(Path::new(&p["rootPath"].as_str().unwrap_or("").replace("$home", &home)), "", 0xeb30);
                }
                let mut found = vec![];
                base.iter().for_each(|b| crate::projects::repos(Path::new(&b.replace("$home", &home)), 3, &mut found));
                found.sort();
                found.iter().for_each(|p| add(p, "", 0xea62));
                items
            },
            |app, items| {
                app.pick("Open a project", items, |app, i| {
                    let p = PathBuf::from(&i.data);
                    if p.is_dir() { app.open_folder(vec![p], None) } else { app.open_workspace(&p) }
                });
                if let Some(p) = &mut app.palette {
                    p.remove = Some((RECENT, Rc::new(|app, i| app.forget_recent(Path::new(&i.data)))));
                }
            },
        );
    }

    // --- running things ---

    fn run_file(&mut self, debug: bool) {
        let Some((lang, path)) = self.doc().map(|d| (d.lang.clone(), d.path.clone())) else { return self.note("Open a file to run") };
        let Some(path) = path else { return self.note("Save the file first") };
        if !debug && ["latex", "tex"].contains(&lang.as_str()) {
            return self.build_latex();
        }
        let root = self.root_for(&path);
        if root.join("platformio.ini").exists() && ["c", "cpp"].contains(&lang.as_str()) {
            return if debug { self.pio_task("Debug", "debug --interface=gdb -x .pioinit") } else { self.run("platformio.upload") };
        }
        let cmd = if debug { tools::debug_command(&lang, &path, &root, &self.settings) } else { tools::run_command(&lang, &path, &root, &self.settings) };
        match cmd {
            Some(c) => {
                let c = tools::with_first(&lang, c, &path, &root, &self.settings);
                self.run_task(&format!("{} {}", if debug { "Debug" } else { "Run" }, file_name(&path)), &c, root)
            }
            None if debug => self.note(&format!("No debugger was found for {}", self.index.language_name(&lang))),
            None => self.note(&format!("Code Studio does not know how to run {} files. Add a command under Run > Commands for Each Language", self.index.language_name(&lang))),
        }
    }

    fn pick_task(&mut self) {
        let mut items = vec![];
        for f in &self.folders {
            let name = if self.folders.len() > 1 { format!(" · {}", file_name(f)) } else { String::new() };
            let read = |p: &str| std::fs::read(f.join(p)).ok().and_then(|b| crate::json::parse_bytes(&b)).unwrap_or_default();
            let mut add = |label: &str, cmd: String, dir: PathBuf, what: &str| items.push(Item::new(label, format!("{what}{name}"), 0xeb2c).data(json!([cmd, dir]).to_string()));
            for t in read(".vscode/tasks.json")["tasks"].as_array().into_iter().flatten() {
                let label = t["label"].as_str().or(t["taskName"].as_str()).or(t["command"].as_str()).unwrap_or("task");
                let own = &t["windows"];
                let get = |k: &str| if own[k].is_null() { &t[k] } else { &own[k] };
                let word = |v: &Value| v.as_str().or(v["value"].as_str()).map(|s| self.fill_vars(s, f)).unwrap_or_default();
                let mut cmd = word(get("command"));
                if t["type"] == "npm" {
                    cmd = format!("npm run {}", t["script"].as_str().unwrap_or(""));
                }
                for a in get("args").as_array().into_iter().flatten() {
                    let a = word(a);
                    cmd += &if a.contains(' ') && !a.starts_with('"') { format!(" \"{a}\"") } else { format!(" {a}") };
                }
                let dir = t["options"]["cwd"].as_str().map_or(f.clone(), |d| self.fill_vars(d, f).into());
                if !cmd.is_empty() {
                    add(label, cmd, dir, "tasks.json");
                }
            }
            for s in read("package.json")["scripts"].as_object().into_iter().flatten() {
                add(s.0, format!("npm run {}", s.0), f.clone(), "package.json");
            }
            if f.join("Cargo.toml").exists() {
                for c in ["build", "run", "test", "clippy", "build --release"] {
                    add(&format!("cargo {c}"), format!("cargo {c}"), f.clone(), "Cargo.toml");
                }
            }
            if f.join("Makefile").exists() {
                add("make", "make".into(), f.clone(), "Makefile");
            }
        }
        if !self.projects.is_empty() {
            items.extend(pio::TASKS.iter().map(|t| Item::new(format!("PlatformIO: {}", t.0), t.2, t.1).data(json!({"pio": [t.0, t.2]}).to_string())));
        }
        if items.is_empty() {
            return self.note("No tasks were found. “Tasks: Edit tasks.json” adds some");
        }
        self.pick("Task to run", items, |app, i| {
            let v: Value = serde_json::from_str(&i.data).unwrap_or_default();
            if let Some(p) = v["pio"].as_array() {
                return app.pio_task(p[0].as_str().unwrap_or(""), p[1].as_str().unwrap_or(""));
            }
            app.run_task(&i.label, v[0].as_str().unwrap_or(""), PathBuf::from(v[1].as_str().unwrap_or("")));
        });
    }

    /// `${file}` and its friends.
    fn fill_vars(&self, s: &str, folder: &Path) -> String {
        let p = self.path().unwrap_or_default();
        let part = |x: Option<&std::ffi::OsStr>| x.unwrap_or_default().to_string_lossy().into_owned();
        s.replace("${workspaceFolder}", &bg::show(folder))
            .replace("${workspaceRoot}", &bg::show(folder))
            .replace("${workspaceFolderBasename}", &file_name(folder))
            .replace("${fileBasenameNoExtension}", &part(p.file_stem()))
            .replace("${fileBasename}", &part(p.file_name()))
            .replace("${fileDirname}", &p.parent().map(bg::show).unwrap_or_default())
            .replace("${relativeFile}", &search::relative(&self.folders, &p, false))
            .replace("${file}", &bg::show(&p))
    }

    // --- language features ---

    fn at_caret(&self) -> Option<(u32, usize)> {
        Some((self.doc()?.id, self.view()?.main().head))
    }

    pub fn definition(&mut self) {
        let Some((d, at)) = self.at_caret() else { return };
        self.server_sync(d);
        let asked = self.ask_places(d, at, "definition", move |app, l| match &l[..] {
            [] => app.note("No definition was found"),
            [one, ..] if l.len() == 1 || lsp::same_path(&one.path, &l[1].path) && one.line == l[1].line => app.go_location(one),
            _ => app.show_places(l),
        });
        if !asked {
            self.no_server(d);
        }
    }

    fn references(&mut self) {
        let Some((d, at)) = self.at_caret() else { return };
        self.server_sync(d);
        let asked = self.ask_places(d, at, "references", |app, l| if l.is_empty() { app.note("No references were found") } else { app.show_places(l) });
        if !asked {
            self.no_server(d);
        }
    }

    fn no_server(&mut self, d: u32) {
        let lang = self.docs.get(&d).map(|d| d.lang.clone()).unwrap_or_default();
        let t = match (self.server_name(d), lang.as_str()) {
            (Some((n, _)), _) => format!("{n} can't do that here"),
            (None, "c" | "cpp") => "C and C++ need clangd: put it on the PATH, or set clangd.path".into(),
            _ => format!("There is no language server for {}", self.index.language_name(&lang)),
        };
        self.note(&t);
    }

    fn show_places(&mut self, l: Vec<lsp::Location>) {
        self.refs.clear();
        for x in l {
            let open = self.docs.values().find(|d| d.path.as_ref().is_some_and(|p| lsp::same_path(p, &x.path)));
            let (col, text) = match open {
                Some(d) => {
                    let at = d.from_lsp(x.line, x.col);
                    let l = d.line_of(at);
                    (at - d.line_start(l), d.line_text(l))
                }
                None => (x.col as usize, std::fs::read(&x.path).ok().map(|b| crate::doc::decode(&b).0).and_then(|t| t.lines().nth(x.line as usize).map(Into::into)).unwrap_or_default()),
            };
            let hit = (x.line as usize, col, text.trim().to_string());
            match self.refs.iter_mut().find(|r| lsp::same_path(&r.0, &x.path)) {
                Some(r) => r.1.push(hit),
                None => self.refs.push((x.path, vec![hit])),
            }
        }
        self.panel = Some(Panel::References);
        self.redraw();
    }

    fn rename_symbol(&mut self) {
        let Some((d, at)) = self.at_caret() else { return };
        self.server_sync(d);
        let word = self.docs.get(&d).map(|d| d.slice(d.word_at(at))).unwrap_or_default();
        if self.server_name(d).is_none() {
            // Without a language server: the word as text, each place to be looked at first.
            if word.trim().is_empty() {
                return self.no_server(d);
            }
            for f in [Field::Include, Field::Exclude] {
                self.inputs.remove(&f);
            }
            self.inputs.insert(Field::Search, Input::of(&word));
            self.inputs.insert(Field::SearchReplace, Input::of(&word));
            (self.search.q.case, self.search.q.word, self.search.q.regex, self.search.no_replace) = (true, true, false, false);
            self.show_side(Side::Search);
            self.search_now();
            self.focus_field(Field::SearchReplace);
            return self.note(&format!("No language server knows “{word}” here. These are all places with the same word"));
        }
        self.ask_text("New name, in all files of the project", &word, move |app, n| app.ask_rename(d, at, n.trim()));
    }

    fn quick_fix(&mut self) {
        let Some((d, _)) = self.at_caret() else { return };
        let Some(s) = self.view().map(|v| v.main()) else { return };
        let asked = self.ask_actions(d, s.start(), s.end(), move |app, list| {
            if list.is_empty() {
                return app.note("There is nothing to fix here");
            }
            let at = app.caret.map_or((200, 200), |c| (c.x, c.bottom()));
            let items = list
                .into_iter()
                .take(20)
                .map(|(title, action, client)| MenuItem { label: title, key: String::new(), run: Some(Rc::new(move |app: &mut App| app.do_action(action.clone(), client))) })
                .collect();
            app.menu = Some(Menu { items, at, sel: Some(0), bar: None });
            app.redraw();
        });
        if !asked {
            self.no_server(d);
        }
    }

    fn signature(&mut self) {
        let Some((d, at)) = self.at_caret() else { return };
        self.server_sync(d);
        self.ask_signature(d, at, |app, s| {
            app.tip = s.map(|(text, strong)| {
                let c = app.caret.unwrap_or_default();
                Tip { text, at: (c.x, c.y), strong, below: false, area: None, mono: true }
            });
            app.redraw();
        });
    }

    fn next_problem(&mut self, by: isize) {
        let Some((d, at)) = self.doc().zip(self.view()).map(|(d, v)| (d, v.main().head)) else { return };
        let mut all: Vec<(usize, usize, String)> = d.problems.iter().filter(|p| p.severity != Severity::Hint).map(|p| (p.start, p.end, p.message.clone())).collect();
        all.sort();
        let next = if by > 0 { all.iter().find(|p| p.0 > at).or(all.first()) } else { all.iter().rev().find(|p| p.0 < at).or(all.last()) };
        match next.cloned() {
            Some((a, _, message)) => {
                self.select(Sel::at(a), true);
                self.note(&message);
            }
            None => self.note("No problems in this file"),
        }
    }

    // --- completion ---

    pub fn suggest_now(&mut self, trigger: Option<char>) {
        let Some((id, at)) = self.at_caret() else { return };
        let Some(d) = self.docs.get(&id) else { return };
        let mut start = at;
        while start > 0 && d.char(start - 1).is_some_and(is_word) {
            start -= 1;
        }
        let own = if trigger.is_some() { vec![] } else { self.own_completions(id, at, start) };
        self.server_sync(id);
        let asked = self.ask_completion(id, at, trigger, move |app, mut list, incomplete| {
            if app.at_caret().is_none_or(|(d, now)| d != id || now < start) {
                return;
            }
            let words = list.is_empty();
            list.extend(own.into_iter().filter(|o| words && trigger.is_none() || o.kind == 15));
            app.set_suggest(id, start, list, incomplete);
        });
        if !asked && trigger.is_none() {
            let own = self.own_completions(id, at, start);
            self.set_suggest(id, start, own, false);
        }
    }

    /// Snippets, and words of the file.
    fn own_completions(&self, id: u32, at: usize, start: usize) -> Vec<lsp::Completion> {
        let Some(d) = self.docs.get(&id) else { return vec![] };
        if d.kind_at(&self.reg, at) == crate::grammar::COMMENT {
            return vec![];
        }
        let mut out: Vec<lsp::Completion> = lang::snippets(&self.index, &d.lang, &self.data.join("snippets"))
            .into_iter()
            .map(|s| lsp::Completion { label: s.prefix.clone(), filter: s.prefix.clone(), sort: format!("~{}", s.prefix), kind: 15, detail: s.name, insert: s.body, snippet: true, ..Default::default() })
            .collect();
        let line = d.line_of(at);
        let (a, b) = (line.saturating_sub(3000), (line + 3000).min(d.line_count()));
        let mut seen = HashSet::new();
        let (mut word, mut p) = (String::new(), d.line_start(a));
        for c in d.text.slice(d.line_start(a)..d.line_end(b - 1)).chars().chain([' ']) {
            if is_word(c) {
                word.push(c);
            } else if !word.is_empty() {
                let w = std::mem::take(&mut word);
                let n = w.chars().count();
                if n > 2 && !w.starts_with(|c: char| c.is_ascii_digit()) && p - n != start && seen.insert(w.clone()) {
                    out.push(lsp::Completion { label: w.clone(), filter: w.clone(), sort: format!("~~{w}"), kind: 1, insert: w, ..Default::default() });
                }
            }
            p += 1;
        }
        out
    }

    fn set_suggest(&mut self, doc: u32, start: usize, items: Vec<lsp::Completion>, incomplete: bool) {
        self.suggest = Some(Suggest { doc, start, items, shown: vec![], sel: 0, incomplete });
        self.suggest_filter();
    }

    /// Keeps what fits the typed text, best first. Closes the list when nothing does.
    pub fn suggest_filter(&mut self) {
        let at = self.at_caret();
        let Some(s) = &mut self.suggest else { return };
        let text = at.filter(|(d, at)| *d == s.doc && *at >= s.start).and_then(|(d, at)| Some(self.docs.get(&d)?.slice(s.start..at)));
        let Some(text) = text.filter(|t| t.chars().all(is_word)) else {
            self.suggest = None;
            return self.redraw();
        };
        let low = text.to_lowercase();
        let mut found: Vec<(i32, usize, Vec<usize>)> = s
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                let f = c.filter.trim_start_matches(['.', '"', '\'', '#', '@', '$', '-']);
                let (_, m) = search::fuzzy(&text, f)?;
                let rank = if f.starts_with(&text) { 3 } else if f.to_lowercase().starts_with(&low) { 2 } else if m.last().map_or(0, |l| l + 1 - m[0]) == m.len() { 1 } else { 0 };
                let m = if c.filter == c.label { m } else { vec![] };
                Some((rank, i, m))
            })
            .collect();
        found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| s.items[a.1].sort.cmp(&s.items[b.1].sort)));
        found.truncate(300);
        // One word that is typed already needs no list.
        let done = found.is_empty() || found.len() == 1 && s.items[found[0].1].insert == text;
        s.sel = 0;
        s.shown = found.into_iter().map(|f| (f.1, f.2)).collect();
        if done {
            self.suggest = None;
        }
        self.scroll.remove(&Area::Completion);
        self.redraw();
    }

    pub fn accept(&mut self) {
        let Some(s) = self.suggest.take() else { return };
        let Some(c) = s.shown.get(s.sel).map(|x| s.items[x.0].clone()) else { return };
        let Some((id, at)) = self.at_caret() else { return };
        let from = c.range.map_or(s.start, |r| r.0.min(s.start));
        let vars = self.snippet_vars();
        let n = at - from;
        self.edit(|v, d, _, _| {
            if c.snippet && v.sels.len() == 1 {
                return v.snippet(d, from..at, &c.insert, &|k| vars.iter().find(|x| x.0 == k).map(|x| x.1.clone()));
            }
            let text = if c.snippet { lang::expand(&c.insert, &|_| None).0 } else { c.insert.clone() };
            let e = v.sels.iter().map(|s| (s.head.saturating_sub(n)..s.head, text.clone())).collect();
            v.change(d, e, false)
        });
        let more: Vec<_> = c.more.iter().filter(|m| m.1 <= from).map(|m| (m.0..m.1, m.2.clone())).collect();
        self.edit_doc(id, more);
        self.server_sync(id);
        if !c.raw.is_null() {
            self.resolve_completion(id, from, &c);
        }
        if c.insert.ends_with('(') || c.snippet && c.insert.contains("($") {
            self.signature();
        }
    }

    fn snippet_vars(&self) -> Vec<(&'static str, String)> {
        let p = self.path().unwrap_or_default();
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        vec![
            ("TM_FILENAME", file_name(&p)),
            ("TM_FILENAME_BASE", p.file_stem().unwrap_or_default().to_string_lossy().into_owned()),
            ("TM_FILEPATH", bg::show(&p)),
            ("TM_DIRECTORY", p.parent().map(bg::show).unwrap_or_default()),
            ("TM_SELECTED_TEXT", String::new()),
            ("CLIPBOARD", win::clipboard(self.hwnd).map(|c| c.0).unwrap_or_default()),
            ("CURRENT_YEAR", t.wYear.to_string()),
            ("CURRENT_MONTH", format!("{:02}", t.wMonth)),
            ("CURRENT_DATE", format!("{:02}", t.wDay)),
            ("CURRENT_HOUR", format!("{:02}", t.wHour)),
            ("CURRENT_MINUTE", format!("{:02}", t.wMinute)),
        ]
    }

    // --- finding ---

    fn open_find(&mut self, replace: bool) {
        if self.focus == Focus::Terminal || self.doc().is_none() {
            return;
        }
        if let Some(t) = self.selected_text().filter(|t| !t.contains('\n')) {
            self.inputs.insert(Field::Find, Input::of(&t));
        } else if let Some(i) = self.inputs.get_mut(&Field::Find) {
            (i.anchor, i.caret) = (0, i.text.len());
        }
        self.find.open = true;
        self.find.replace |= replace;
        self.find.key = (0, 0);
        self.focus_field(Field::Find);
    }

    pub fn update_find(&mut self) {
        let text = self.inputs.get(&Field::Find).map(Input::get).unwrap_or_default();
        let Some(d) = self.view().map(|v| v.doc).and_then(|d| self.docs.get(&d)) else { return };
        if !self.find.open || self.find.key == (d.id, d.version) && self.find.q.text == text {
            return;
        }
        self.find.key = (d.id, d.version);
        self.find.q.text = text;
        self.find.matches.clear();
        self.find.error = false;
        if self.find.q.text.is_empty() {
            return;
        }
        let Ok(re) = self.find.q.pattern() else {
            self.find.error = true;
            return;
        };
        let t = d.text.to_string();
        let (mut byte, mut ch) = (0, 0);
        for m in re.find_iter(&t).filter(|m| !m.is_empty()).take(50_000) {
            ch += t[byte..m.start()].chars().count();
            let n = m.as_str().chars().count();
            self.find.matches.push((ch, ch + n));
            (byte, ch) = (m.end(), ch + n);
        }
    }

    pub fn find_next(&mut self, by: isize) {
        self.find.open = true;
        self.update_find();
        let Some(s) = self.view().map(|v| v.main()) else { return };
        let m = &self.find.matches;
        if m.is_empty() {
            return self.redraw();
        }
        let i = if by > 0 { m.iter().position(|x| x.0 >= s.end() && *x != (s.start(), s.end())).unwrap_or(0) } else { m.iter().rposition(|x| x.1 <= s.start()).unwrap_or(m.len() - 1) };
        let (a, b) = m[i];
        self.select(Sel::new(a, b), true);
    }

    /// Goes to the first match from here on while the words are typed.
    fn find_typed(&mut self) {
        self.update_find();
        let Some(s) = self.view().map(|v| v.main()) else { return };
        let m = &self.find.matches;
        if let Some((a, b)) = m.iter().find(|x| x.0 >= s.start()).or(m.first()).copied() {
            self.select(Sel::new(a, b), true);
        }
    }

    pub fn replace_next(&mut self, all: bool) {
        self.update_find();
        let with = self.inputs.get(&Field::Replace).map(Input::get).unwrap_or_default();
        let Ok(re) = self.find.q.pattern() else { return };
        let regex = self.find.q.regex;
        let Some((d, s)) = self.doc().zip(self.view().map(|v| v.main())) else { return };
        let new = |r: std::ops::Range<usize>| {
            let t = d.slice(r);
            if regex { re.replace(&t, with.replace("\\n", "\n").replace("\\t", "\t").as_str()).into_owned() } else { with.clone() }
        };
        if all {
            let e: Vec<_> = self.find.matches.iter().map(|m| (m.0..m.1, new(m.0..m.1))).collect();
            let n = e.len();
            self.edit(|v, d, _, _| v.change_around(d, e));
            return self.note(&format!("Replaced {n} matches"));
        }
        if self.find.matches.contains(&(s.start(), s.end())) {
            let e = vec![(s.range(), new(s.range()))];
            self.edit(|v, d, _, _| v.change(d, e, false));
        }
        self.find_next(1);
    }

    // --- text boxes ---

    fn field_changed(&mut self, f: Field) {
        match f {
            Field::Palette => self.palette_changed(),
            Field::Find => self.find_typed(),
            Field::Search | Field::Include | Field::Exclude => self.later(Later::Search, 250),
            _ => {}
        }
        self.wake_caret();
        self.redraw();
    }

    fn field_key(&mut self, f: Field, vk: u16) -> bool {
        let (ctrl, shift, alt) = self.mods;
        if alt && !(f == Field::Find && [0x43, 0x57, 0x52].contains(&vk)) {
            return false;
        }
        if f == Field::Palette && self.palette_key(vk) {
            return true;
        }
        match (vk, f) {
            (0x0d, Field::Find) => self.find_next(if shift { -1 } else { 1 }),
            (0x0d, Field::Replace) => self.replace_next(ctrl),
            (0x0d, Field::Commit) if ctrl => self.commit(),
            (0x0d, Field::Commit) => self.put(f, "\n"),
            (0x0d, Field::FileName) => self.finish_name(),
            (0x0d, Field::Extensions) => self.market_search(),
            (0x0d, Field::Projects) => self.open_first_project(),
            (0x0d, Field::Media) => {}
            (0x0d, _) => self.search_now(),
            (0x1b, Field::FileName) => {
                self.files.edit = None;
                self.focus = Focus::Files;
            }
            (0x1b, Field::Find | Field::Replace) => {
                self.find.open = false;
                self.focus = Focus::Editor;
            }
            (0x1b, _) => self.focus = Focus::Editor,
            (0x09, _) if !ctrl => {
                let order: &[Field] = match f {
                    Field::Find | Field::Replace if self.find.replace => &[Field::Find, Field::Replace],
                    Field::Search | Field::SearchReplace | Field::Include | Field::Exclude => &[Field::Search, Field::SearchReplace, Field::Include, Field::Exclude],
                    _ => &[],
                };
                if let Some(i) = order.iter().position(|x| *x == f) {
                    let mut n = (i + if shift { order.len() - 1 } else { 1 }) % order.len();
                    if order[n] == Field::SearchReplace && self.search.no_replace {
                        n = (n + if shift { order.len() - 1 } else { 1 }) % order.len();
                    }
                    self.focus_field(order[n]);
                }
            }
            (0x43 | 0x57 | 0x52, Field::Find) if alt => {
                let q = &mut self.find.q;
                match vk {
                    0x43 => q.case = !q.case,
                    0x57 => q.word = !q.word,
                    _ => q.regex = !q.regex,
                }
                self.find.key = (0, 0);
            }
            _ => return self.input_key(f, vk, ctrl, shift),
        }
        self.redraw();
        true
    }

    pub fn put(&mut self, f: Field, s: &str) {
        let one = f != Field::Commit;
        let s = if one { s.lines().next().unwrap_or("").to_string() } else { s.to_string() };
        self.inputs.entry(f).or_default().insert(&s);
        self.field_changed(f);
    }

    fn input_key(&mut self, f: Field, vk: u16, ctrl: bool, shift: bool) -> bool {
        let hwnd = self.hwnd;
        let i = self.inputs.entry(f).or_default();
        let n = i.text.len();
        let left = |i: &Input| {
            let mut c = i.caret.saturating_sub(1);
            while ctrl && c > 0 && (is_word(i.text[c - 1]) || !is_word(i.text[c])) && !(is_word(i.text[c]) && !is_word(i.text[c - 1])) {
                c -= 1;
            }
            c
        };
        let right = |i: &Input| {
            let mut c = (i.caret + 1).min(n);
            while ctrl && c < n && !(is_word(i.text[c - 1]) && !is_word(i.text[c])) {
                c += 1;
            }
            c
        };
        let (line_start, line_end) = {
            let s = i.text[..i.caret].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
            (s, i.text[i.caret..].iter().position(|c| *c == '\n').map_or(n, |p| i.caret + p))
        };
        let (a, b) = i.range();
        let to = match vk {
            0x25 if a != b && !shift && !ctrl => a,
            0x27 if a != b && !shift && !ctrl => b,
            0x25 => left(i),
            0x27 => right(i),
            0x24 => if ctrl { 0 } else { line_start },
            0x23 => if ctrl { n } else { line_end },
            0x26 if f == Field::Commit && line_start > 0 => {
                let up = i.text[..line_start - 1].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
                (up + i.caret - line_start).min(line_start - 1)
            }
            0x28 if f == Field::Commit && line_end < n => {
                let end = i.text[line_end + 1..].iter().position(|c| *c == '\n').map_or(n, |p| line_end + 1 + p);
                (line_end + 1 + i.caret - line_start).min(end)
            }
            0x08 | 0x2e => {
                if a == b {
                    i.anchor = if vk == 0x08 { left(i) } else { right(i) };
                }
                if i.anchor != i.caret {
                    i.insert("");
                    self.field_changed(f);
                }
                return true;
            }
            0x41 if ctrl => {
                (i.anchor, i.caret) = (0, n);
                self.redraw();
                return true;
            }
            0x43 | 0x58 if ctrl => {
                if a != b {
                    win::set_clipboard(hwnd, &i.text[a..b].iter().collect::<String>(), false);
                    if vk == 0x58 {
                        i.insert("");
                        self.field_changed(f);
                    }
                }
                return true;
            }
            0x56 if ctrl && !shift => {
                if let Some((t, _)) = win::clipboard(hwnd) {
                    self.put(f, &t.replace("\r\n", "\n"));
                }
                return true;
            }
            0x5a if ctrl && !shift => {
                if let Some((t, c)) = i.undo.pop() {
                    (i.text, i.caret, i.anchor) = (t, c, c);
                    self.field_changed(f);
                }
                return true;
            }
            _ => return false,
        };
        i.caret = to;
        if !shift {
            i.anchor = to;
        }
        self.wake_caret();
        self.redraw();
        true
    }

    // --- the keyboard ---

    fn when(&self, w: &str) -> bool {
        let one = |t: &str| {
            let (t, not) = t.trim().strip_prefix('!').map_or((t.trim(), false), |t| (t, true));
            let lang = self.doc().map_or("", |d| &d.lang);
            let v = match t.split_once("==").map(|(a, b)| (a.trim(), b.trim().trim_matches('\''))) {
                Some(("editorLangId" | "resourceLangId", l)) => l == lang,
                Some(_) => false,
                None => match t {
                    "" | "true" => true,
                    "editorTextFocus" | "editorFocus" | "textInputFocus" => self.focus == Focus::Editor && self.view().is_some(),
                    "editorIsOpen" => self.tab().is_some(),
                    "terminalFocus" => self.focus == Focus::Terminal,
                    "filesExplorerFocus" | "explorerViewletFocus" => self.focus == Focus::Files,
                    "inputFocus" => matches!(self.focus, Focus::Field(_) | Focus::Editor),
                    "findWidgetVisible" => self.find.open,
                    "suggestWidgetVisible" => self.suggest.is_some(),
                    "editorHasSelection" => self.selected_text().is_some(),
                    "editorHasMultipleSelections" => self.view().is_some_and(|v| v.sels.len() > 1),
                    // Everything here can be written to, and nobody has these modes.
                    "editorReadonly" | "inQuickOpen" | "vim.active" | "isMac" | "isLinux" => false,
                    "isWindows" => true,
                    _ => false,
                },
            };
            v != not
        };
        w.split("||").any(|o| o.split("&&").all(one))
    }

    /// Handles a key press. False: it should become text.
    pub fn key(&mut self, vk: u16, ctrl: bool, shift: bool, alt: bool) -> bool {
        self.mods = (ctrl, shift, alt);
        if (0x10..=0x12).contains(&vk) || vk == 0x5b || vk == 0x5c || vk == 0x14 {
            return false;
        }
        if self.menu.is_some() {
            self.menu_key(vk);
            return true;
        }
        let name = keys::name(vk, crate::plain_key);
        let mut full = String::new();
        for (on, m) in [(ctrl, "ctrl+"), (shift, "shift+"), (alt, "alt+")] {
            if on {
                full += m;
            }
        }
        full += &name;
        if let Some(first) = self.chord.take() {
            let both = format!("{first} {full}");
            let cmd = self.keys.iter().rev().find(|b| b.keys == both && self.when(&b.when) && known(&b.command)).map(|b| b.command.clone());
            match cmd {
                Some(c) => self.run(&c),
                None => self.note(&format!("{} is not a shortcut", keys::pretty(&both))),
            }
            self.redraw();
            return true;
        }
        if vk == 0x1b && (self.tip.take().is_some() | !std::mem::take(&mut self.notes).is_empty()) && self.suggest.is_none() && self.focus == Focus::Editor && !self.find.open {
            self.redraw();
        }
        if let Focus::Field(f) = self.focus
            && self.field_key(f, vk)
        {
            return true;
        }
        if self.suggest.is_some() && self.focus == Focus::Editor && !ctrl && !alt && self.suggest_key(vk) {
            return true;
        }
        let terminal = self.focus == Focus::Terminal;
        let binding = self.keys.iter().rev().find(|b| {
            let (first, chord) = b.keys.split_once(' ').map_or((b.keys.as_str(), false), |k| (k.0, true));
            first == full && known(&b.command) && (chord || self.when(&b.when)) && (!terminal || !chord && keys::IN_TERMINAL.iter().any(|c| b.command.starts_with(c)))
        });
        if let Some(b) = binding {
            if b.keys.contains(' ') {
                self.chord = Some(full);
                self.redraw();
                return true;
            }
            let c = b.command.clone();
            self.run(&c);
            return true;
        }
        match self.focus {
            Focus::Terminal => self.terminal_key(vk, ctrl, shift, alt),
            Focus::Editor => self.editor_key(vk, ctrl, shift, alt),
            Focus::Files => self.files_key(vk, ctrl),
            _ => false,
        }
    }

    fn suggest_key(&mut self, vk: u16) -> bool {
        let row = self.cfg.line as f32;
        let Some(s) = &mut self.suggest else { return false };
        let n = s.shown.len();
        match vk {
            0x26 => s.sel = (s.sel + n - 1) % n,
            0x28 => s.sel = (s.sel + 1) % n,
            0x21 => s.sel = s.sel.saturating_sub(10),
            0x22 => s.sel = (s.sel + 10).min(n - 1),
            0x0d | 0x09 => {
                self.accept();
                return true;
            }
            0x1b => self.suggest = None,
            _ => return false,
        }
        if let Some(s) = &self.suggest {
            let y = s.sel as f32 * row;
            let top = self.scroll.entry(Area::Completion).or_default();
            *top = top.clamp((y + row - 10.0 * row).max(0.0), y);
        }
        self.redraw();
        true
    }

    fn terminal_key(&mut self, vk: u16, ctrl: bool, shift: bool, alt: bool) -> bool {
        let Some(t) = self.terms.get(self.term) else { return false };
        if ctrl && vk == 0x43
            && let Some(s) = t.selected()
        {
            t.term.lock().selection = None;
            self.set_clipboard(&s, false);
            self.redraw();
            return true;
        }
        if ctrl && vk == 0x56 || shift && vk == 0x2d {
            if let Some((s, _)) = win::clipboard(self.hwnd) {
                t.paste(&s);
            }
            return true;
        }
        if shift && !ctrl && (vk == 0x21 || vk == 0x22) {
            t.scroll(if vk == 0x21 { t.size.rows as i32 } else { -(t.size.rows as i32) });
            self.redraw();
            return true;
        }
        if t.ended.is_some() {
            if vk == 0x0d || vk == 0x1b {
                self.close_terminal(self.term);
            }
            return true;
        }
        match term::key_bytes(vk, ctrl, shift, alt, t.mode()) {
            Some(b) => {
                t.input(b);
                self.wake_caret();
                true
            }
            None => false,
        }
    }

    fn files_key(&mut self, vk: u16, ctrl: bool) -> bool {
        let rows = &self.files.rows;
        let at = rows.iter().position(|r| Some(&r.path) == self.files.sel.as_ref());
        let row = at.map(|i| rows[i].clone());
        let go = |app: &mut App, i: usize| {
            app.files.sel = app.files.rows.get(i).map(|r| r.path.clone());
            app.scroll_to_file();
        };
        match (vk, row) {
            (0x26, _) => go(self, at.map_or(0, |i| i.saturating_sub(1))),
            (0x28, _) => {
                let last = rows.len().saturating_sub(1);
                go(self, at.map_or(0, |i| (i + 1).min(last)))
            }
            (0x27, Some(r)) if r.dir => {
                if self.files.open.contains(&r.path) { go(self, at.unwrap_or(0) + 1) } else { self.toggle_dir(&r.path) }
            }
            (0x25, Some(r)) => {
                if r.dir && self.files.open.contains(&r.path) {
                    self.toggle_dir(&r.path);
                } else if let Some(i) = self.files.rows.iter().position(|x| Some(x.path.as_path()) == r.path.parent()) {
                    go(self, i);
                }
            }
            (0x0d | 0x20, Some(r)) => {
                if r.dir { self.toggle_dir(&r.path) } else { self.open_at(&r.path, None, vk == 0x20) }
            }
            (0x71, Some(r)) => self.start_name(Some(r.path), r.dir),
            (0x2e, Some(r)) => self.delete_file(&r.path),
            (0x43 | 0x58, Some(r)) if ctrl => self.files.cut = Some((r.path, vk == 0x58)),
            (0x56, Some(r)) if ctrl => {
                let dir = if r.dir { r.path } else { r.path.parent().map(Into::into).unwrap_or(r.path) };
                self.paste_file(&dir);
            }
            (0x1b, _) => self.focus = Focus::Editor,
            _ => return false,
        }
        self.redraw();
        true
    }

    fn editor_key(&mut self, vk: u16, ctrl: bool, shift: bool, alt: bool) -> bool {
        if alt {
            return false;
        }
        if vk == 0x1b {
            if self.find.open {
                self.find.open = false;
            }
            self.view_only(|v, _| {
                let m = v.main();
                v.set(if v.sels.len() > 1 { m } else { Sel::at(m.head) });
                v.stops.clear();
            });
            return true;
        }
        let m = match (vk, ctrl) {
            (0x25, false) => Move::Left,
            (0x25, true) => Move::WordLeft,
            (0x27, false) => Move::Right,
            (0x27, true) => Move::WordRight,
            (0x26, false) => Move::Up,
            (0x28, false) => Move::Down,
            (0x26 | 0x28, true) => {
                let by = if vk == 0x26 { -1.0 } else { 1.0 };
                self.scroll_by(Area::Editor(self.group), by * self.cfg.line as f32);
                return true;
            }
            (0x24, false) => Move::Home,
            (0x24, true) => Move::Top,
            (0x23, false) => Move::End,
            (0x23, true) => Move::Bottom,
            (0x21, _) => Move::PageUp,
            (0x22, _) => Move::PageDown,
            (0x08 | 0x2e, _) => {
                let m = match (vk, ctrl) {
                    (0x08, false) => Move::Left,
                    (0x08, true) => Move::WordLeft,
                    (_, false) => Move::Right,
                    (_, true) => Move::WordRight,
                };
                self.edit(|v, d, c, _| v.delete(d, m, c));
                self.suggest_filter();
                return true;
            }
            (0x0d, false) => {
                self.edit(|v, d, c, _| v.enter(d, c));
                return true;
            }
            (0x09, false) => {
                self.edit(|v, d, _, _| {
                    if shift {
                        return v.indent(d, false);
                    }
                    if v.next_stop() { vec![] } else { v.tab(d) }
                });
                return true;
            }
            _ => return false,
        };
        self.view_only(|v, d| v.go(d, m, shift));
        self.tip = None;
        if vk != 0x25 && vk != 0x27 || ctrl { self.suggest = None } else { self.suggest_filter() }
        true
    }

    /// Text from the keyboard or an input method.
    pub fn text(&mut self, s: &str) {
        let s: String = s.chars().filter(|c| !c.is_control()).collect();
        if s.is_empty() || self.menu.is_some() {
            return;
        }
        match self.focus {
            Focus::Field(f) => self.put(f, &s),
            Focus::Terminal => {
                if let Some(t) = self.terms.get(self.term) {
                    t.input(s.into_bytes());
                    self.wake_caret();
                }
            }
            Focus::Editor => {
                let auto = self.cfg.auto_close;
                for c in s.chars() {
                    self.edit(|v, d, cfg, reg| v.type_char(d, c, cfg, reg, auto));
                }
                self.typed(s.chars().last().unwrap_or(' '));
            }
            _ => {}
        }
    }

    /// Shows completions and parameter help while typing.
    fn typed(&mut self, c: char) {
        let Some((id, at)) = self.at_caret() else { return };
        let on = self.settings.bool("editor.quickSuggestions", true);
        if is_word(c) {
            if self.suggest.is_some() {
                let again = self.suggest.as_ref().is_some_and(|s| s.incomplete);
                self.suggest_filter();
                if !again {
                    return;
                }
            }
            let Some(d) = self.docs.get(&id) else { return };
            let quiet = d.kind_at(&self.reg, at) != 0 || ["plaintext", "markdown", "log", "git-commit"].contains(&d.lang.as_str());
            let number = d.char(d.word_at(at).start).is_some_and(|c| c.is_ascii_digit());
            if on && !quiet && !number {
                self.suggest_now(None);
            }
            return;
        }
        self.suggest = None;
        let Some(client) = self.clients.iter().find(|x| x.open.contains(&id)) else { return };
        if client.triggers("completionProvider").contains(c) && on {
            self.suggest_now(Some(c));
        } else if client.triggers("signatureHelpProvider").contains(c) {
            self.signature();
        } else if c == ')' || c == ';' {
            self.tip = None;
        }
    }

    /// A page that lent its keyboard to a menu gets it back.
    pub fn back_to_page(&self) {
        if let (Focus::Web, Some(Tab { body: Body::Web(w), .. })) = (self.focus, self.tab()) {
            crate::web::focus(w.id);
        }
    }

    pub fn menu_key(&mut self, vk: u16) {
        let Some(m) = &mut self.menu else { return };
        let n = m.items.len();
        let step = |from: Option<usize>, by: usize, items: &[MenuItem]| {
            let mut i = from.map_or(if by == 1 { 0 } else { n - 1 }, |i| (i + by) % n);
            while items[i].run.is_none() {
                i = (i + by) % n;
            }
            Some(i)
        };
        match vk {
            0x28 if n > 0 => m.sel = step(m.sel, 1, &m.items),
            0x26 if n > 0 => m.sel = step(m.sel, n - 1, &m.items),
            0x25 | 0x27 => {
                if let Some(b) = m.bar {
                    let count = crate::ui::MENUS.len();
                    self.open_bar((b + if vk == 0x27 { 1 } else { count - 1 }) % count);
                }
            }
            0x0d => {
                let run = m.sel.and_then(|i| m.items[i].run.clone());
                self.menu = None;
                if let Some(r) = run {
                    r(self);
                }
            }
            0x1b | 0x12 => {
                self.menu = None;
                self.back_to_page();
            }
            _ => {}
        }
        self.redraw();
    }
}

fn known(cmd: &str) -> bool {
    keys::COMMANDS.iter().any(|c| c.0 == cmd)
}

/// The icon for LSP's symbol kinds.
pub fn symbol_icon(k: u8) -> u32 {
    match k {
        1 => 0xeb60,
        2..=4 => 0xea8b,
        5 => 0xeb5b,
        6 | 9 | 12 => 0xea8c,
        7 => 0xeb65,
        8 => 0xeb5f,
        10 => 0xea95,
        11 => 0xeb61,
        14 => 0xeb5d,
        15 => 0xeb8d,
        22 => 0xeb5e,
        23 => 0xea91,
        _ => 0xea88,
    }
}

/// The icon and colour name for LSP's completion kinds.
pub fn completion_icon(k: u8) -> u32 {
    match k {
        2..=4 => 0xea8c,
        5 => 0xeb5f,
        6 => 0xea88,
        7 => 0xeb5b,
        8 => 0xeb61,
        9 => 0xea8b,
        10 => 0xeb65,
        11 => 0xea96,
        12 => 0xea95,
        13 => 0xea95,
        14 => 0xeb62,
        15 => 0xeb66,
        16 => 0xeb5c,
        17 => 0xeb60,
        18 => 0xea94,
        19 => 0xea83,
        20 => 0xeb5e,
        21 => 0xeb5d,
        22 => 0xea91,
        23 => 0xea86,
        24 => 0xeb64,
        25 => 0xea92,
        _ => 0xea93,
    }
}
