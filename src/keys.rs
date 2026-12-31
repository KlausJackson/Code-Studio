//! Commands with VS Code's names and keys. `keybindings.json` has VS Code's format too.

use crate::json;
use std::path::Path;

pub struct Binding {
    pub keys: String,
    pub command: String,
    pub when: String,
}

/// Command, title, keys (several with `|`), and when they count.
#[rustfmt::skip]
pub const COMMANDS: &[(&str, &str, &str, &str)] = &[
    ("workbench.action.showCommands", "Show All Commands", "ctrl+shift+p|f1", ""),
    ("workbench.action.quickOpen", "Go to File…", "ctrl+p", ""),
    ("workbench.action.gotoLine", "Go to Line…", "ctrl+g", ""),
    ("workbench.action.gotoSymbol", "Go to Symbol in File…", "ctrl+shift+o", ""),
    ("workbench.action.files.newUntitledFile", "File: New File", "ctrl+n", ""),
    ("workbench.action.files.openFile", "File: Open File…", "ctrl+o", ""),
    ("workbench.action.files.openFolder", "File: Open Folder…", "ctrl+k ctrl+o", ""),
    ("codeStudio.openProject", "File: Open Project or Recent…", "ctrl+r", "!terminalFocus"),
    ("workbench.action.addRootFolder", "Workspace: Add Folder…", "", ""),
    ("workbench.action.openWorkspace", "Workspace: Open from File…", "", ""),
    ("workbench.action.saveWorkspaceAs", "Workspace: Save Workspace As…", "", ""),
    ("workbench.action.files.save", "File: Save", "ctrl+s", ""),
    ("workbench.action.files.saveAs", "File: Save As…", "ctrl+shift+s", ""),
    ("workbench.action.files.saveAll", "File: Save All", "ctrl+k s", ""),
    ("workbench.action.toggleAutoSave", "File: Auto Save", "", ""),
    ("workbench.action.closeActiveEditor", "View: Close Editor", "ctrl+w|ctrl+f4", ""),
    ("workbench.action.closeAllEditors", "View: Close All Editors", "ctrl+k ctrl+w", ""),
    ("workbench.action.closeOtherEditors", "View: Close Other Editors", "", ""),
    ("workbench.action.reopenClosedEditor", "View: Reopen Closed Editor", "ctrl+shift+t", ""),
    ("workbench.action.closeFolder", "File: Close Folder", "ctrl+k f", ""),
    ("workbench.action.newWindow", "File: New Window", "ctrl+shift+n", ""),
    ("workbench.action.quit", "File: Exit", "alt+f4", ""),
    ("workbench.action.splitEditor", "View: Split Editor", "ctrl+\\", ""),
    ("workbench.action.focusActiveEditorGroup", "View: Focus Active Editor", "", ""),
    ("workbench.action.focusFirstEditorGroup", "View: Focus First Editor Group", "ctrl+1", ""),
    ("workbench.action.focusSecondEditorGroup", "View: Focus Second Editor Group", "ctrl+2", ""),
    ("workbench.action.nextEditor", "View: Next Editor", "ctrl+tab|ctrl+pagedown", ""),
    ("workbench.action.previousEditor", "View: Previous Editor", "ctrl+shift+tab|ctrl+pageup", ""),
    ("workbench.action.navigateBack", "Go Back", "alt+left", ""),
    ("workbench.action.navigateForward", "Go Forward", "alt+right", ""),
    ("workbench.action.toggleSidebarVisibility", "View: Toggle Side Bar", "ctrl+b", ""),
    ("workbench.action.togglePanel", "View: Toggle Panel", "ctrl+j", ""),
    ("workbench.view.explorer", "View: Explorer", "ctrl+shift+e", ""),
    ("workbench.view.search", "Edit: Find in Files", "ctrl+shift+f", ""),
    ("workbench.view.scm", "View: Source Control", "ctrl+shift+g", ""),
    ("workbench.view.extensions", "View: Extensions", "ctrl+shift+x", ""),
    ("codeStudio.view.platformio", "View: PlatformIO", "ctrl+alt+p", ""),
    ("codeStudio.view.agents", "View: AI Agents", "ctrl+alt+a", ""),
    ("codeStudio.view.projects", "View: Project Manager", "ctrl+alt+r", ""),
    ("codeStudio.view.media", "View: Pictures and Videos", "", ""),
    ("codeStudio.toIco", "Media: Convert Picture to ICO", "", ""),
    ("codeStudio.toGif", "Media: Make a GIF from a Video…", "", ""),
    ("codeStudio.openReadme", "View: README of This Project", "", ""),
    ("codeStudio.openGithub", "View: Your GitHub Page", "", ""),
    ("codeStudio.openPortfolio", "View: Your Portfolio", "", ""),
    ("codeStudio.openLlama", "View: llama-ui", "", ""),
    ("workbench.actions.view.problems", "View: Problems", "ctrl+shift+m", ""),
    ("workbench.action.terminal.toggleTerminal", "Terminal: Toggle Terminal", "ctrl+`", ""),
    ("workbench.action.terminal.new", "Terminal: New Terminal", "ctrl+shift+`", ""),
    ("workbench.action.terminal.kill", "Terminal: Close Terminal", "", ""),
    ("workbench.action.terminal.clear", "Terminal: Clear", "", ""),
    ("workbench.action.terminal.selectDefaultShell", "Terminal: Select Default Shell…", "", ""),
    ("workbench.action.selectTheme", "Preferences: Color Theme…", "ctrl+k ctrl+t", ""),
    ("workbench.action.selectIconTheme", "Preferences: File Icon Theme…", "", ""),
    ("workbench.action.openSettings", "Preferences: Open Settings", "ctrl+,", ""),
    ("codeStudio.openProjectSettings", "Preferences: Open Project Settings", "", ""),
    ("workbench.action.openGlobalKeybindings", "Preferences: Open Keyboard Shortcuts", "ctrl+k ctrl+s", ""),
    ("codeStudio.openSnippets", "Preferences: Open Snippets for This Language", "", ""),
    ("codeStudio.structure", "File: Generate Structure Markdown", "", ""),
    ("codeStudio.structureIgnore", "Preferences: Leave Out of Structure Markdown…", "", ""),
    ("codeStudio.gitignore", "Git: Add .gitignore for Common Languages", "", ""),
    ("codeStudio.toggleStartup", "Preferences: Start with Windows", "", ""),
    ("workbench.action.zoomIn", "View: Zoom In", "ctrl+=|ctrl+num+", ""),
    ("workbench.action.zoomOut", "View: Zoom Out", "ctrl+-|ctrl+num-", ""),
    ("workbench.action.zoomReset", "View: Reset Zoom", "ctrl+num0", ""),
    ("editor.action.toggleWordWrap", "View: Word Wrap", "alt+z", ""),
    ("editor.action.toggleMinimap", "View: Code Map", "", ""),
    ("workbench.action.editor.changeLanguageMode", "Change Language Mode…", "ctrl+k m", ""),
    ("workbench.action.editor.changeEOL", "Change End of Line…", "", ""),
    ("workbench.action.editor.changeEncoding", "Change File Encoding…", "", ""),
    ("editor.action.changeIndentation", "Change Indentation…", "", ""),
    ("undo", "Edit: Undo", "ctrl+z", "editorTextFocus"),
    ("redo", "Edit: Redo", "ctrl+y|ctrl+shift+z", "editorTextFocus"),
    ("editor.action.clipboardCutAction", "Edit: Cut", "ctrl+x|shift+delete", "editorTextFocus"),
    ("editor.action.clipboardCopyAction", "Edit: Copy", "ctrl+c|ctrl+insert", "editorTextFocus"),
    ("editor.action.clipboardPasteAction", "Edit: Paste", "ctrl+v|shift+insert", "editorTextFocus"),
    ("editor.action.selectAll", "Edit: Select All", "ctrl+a", "editorTextFocus"),
    ("actions.find", "Edit: Find", "ctrl+f", ""),
    ("editor.action.startFindReplaceAction", "Edit: Replace", "ctrl+h", ""),
    ("editor.action.nextMatchFindAction", "Edit: Find Next", "f3", ""),
    ("editor.action.previousMatchFindAction", "Edit: Find Previous", "shift+f3", ""),
    ("workbench.action.replaceInFiles", "Edit: Replace in Files", "ctrl+shift+h", ""),
    ("editor.action.addSelectionToNextFindMatch", "Edit: Add Next Occurrence", "ctrl+d", "editorTextFocus"),
    ("editor.action.selectHighlights", "Edit: Select All Occurrences", "ctrl+shift+l", "editorTextFocus"),
    ("editor.action.insertCursorAbove", "Edit: Add Cursor Above", "ctrl+alt+up", "editorTextFocus"),
    ("editor.action.insertCursorBelow", "Edit: Add Cursor Below", "ctrl+alt+down", "editorTextFocus"),
    ("expandLineSelection", "Edit: Select Line", "ctrl+l", "editorTextFocus"),
    ("editor.action.commentLine", "Edit: Toggle Line Comment", "ctrl+/", "editorTextFocus"),
    ("editor.action.blockComment", "Edit: Toggle Block Comment", "shift+alt+a", "editorTextFocus"),
    ("editor.action.indentLines", "Edit: Indent Line", "ctrl+]", "editorTextFocus"),
    ("editor.action.outdentLines", "Edit: Outdent Line", "ctrl+[", "editorTextFocus"),
    ("editor.action.moveLinesUpAction", "Edit: Move Line Up", "alt+up", "editorTextFocus"),
    ("editor.action.moveLinesDownAction", "Edit: Move Line Down", "alt+down", "editorTextFocus"),
    ("editor.action.copyLinesUpAction", "Edit: Copy Line Up", "shift+alt+up", "editorTextFocus"),
    ("editor.action.copyLinesDownAction", "Edit: Copy Line Down", "shift+alt+down", "editorTextFocus"),
    ("editor.action.deleteLines", "Edit: Delete Line", "ctrl+shift+k", "editorTextFocus"),
    ("editor.action.insertLineAfter", "Edit: Insert Line Below", "ctrl+enter", "editorTextFocus"),
    ("editor.action.insertLineBefore", "Edit: Insert Line Above", "ctrl+shift+enter", "editorTextFocus"),
    ("editor.action.sortLinesAscending", "Edit: Sort Lines", "", ""),
    ("editor.action.transformToUppercase", "Edit: Transform to Uppercase", "", ""),
    ("editor.action.transformToLowercase", "Edit: Transform to Lowercase", "", ""),
    ("editor.action.trimTrailingWhitespace", "Edit: Trim Trailing Whitespace", "ctrl+k ctrl+x", "editorTextFocus"),
    ("editor.action.jumpToBracket", "Go to Bracket", "ctrl+shift+\\", "editorTextFocus"),
    ("editor.fold", "Fold", "ctrl+shift+[", "editorTextFocus"),
    ("editor.unfold", "Unfold", "ctrl+shift+]", "editorTextFocus"),
    ("editor.foldAll", "Fold All", "ctrl+k ctrl+0", "editorTextFocus"),
    ("editor.unfoldAll", "Unfold All", "ctrl+k ctrl+j", "editorTextFocus"),
    ("editor.action.formatDocument", "Format Document", "shift+alt+f", "editorTextFocus"),
    ("editor.action.rename", "Rename in All Files…", "f2", "editorTextFocus"),
    ("editor.action.revealDefinition", "Go to Definition", "f12", "editorTextFocus"),
    ("editor.action.goToReferences", "Find All References", "shift+f12", "editorTextFocus"),
    ("editor.action.quickFix", "Quick Fix…", "ctrl+.", "editorTextFocus"),
    ("editor.action.triggerSuggest", "Trigger Suggest", "ctrl+space", "editorTextFocus"),
    ("editor.action.triggerParameterHints", "Trigger Parameter Hints", "ctrl+shift+space", "editorTextFocus"),
    ("editor.action.showHover", "Show Hover", "ctrl+k ctrl+i", "editorTextFocus"),
    ("editor.action.marker.nextInFiles", "Go to Next Problem", "f8", ""),
    ("editor.action.marker.prevInFiles", "Go to Previous Problem", "shift+f8", ""),
    ("codeStudio.restartServers", "Restart Language Servers", "", ""),
    ("codeStudio.runFile", "Run: Run File", "ctrl+f5|ctrl+alt+n", ""),
    ("codeStudio.debugFile", "Run: Debug File in Terminal", "f5", ""),
    ("codeStudio.runSettings", "Run: Commands for Each Language…", "", ""),
    ("workbench.action.tasks.runTask", "Tasks: Run Task…", "ctrl+shift+b", ""),
    ("workbench.action.tasks.configure", "Tasks: Edit tasks.json", "", ""),
    ("markdown.showPreviewToSide", "Open Preview to the Side", "ctrl+k v|ctrl+shift+v", ""),
    ("revealInExplorer", "File: Reveal in File Explorer", "shift+alt+r", ""),
    ("copyFilePath", "File: Copy Path", "shift+alt+c", ""),
    ("copyRelativeFilePath", "File: Copy Relative Path", "", ""),
    ("explorer.newFile", "File: New File in Explorer…", "", ""),
    ("explorer.newFolder", "File: New Folder in Explorer…", "", ""),
    ("workbench.action.compareWithSaved", "File: Compare with Saved", "ctrl+k d", ""),
    ("workbench.extensions.action.installVSIX", "Extensions: Install from VSIX…", "", ""),
    ("git.refresh", "Git: Refresh", "", ""),
    ("git.commit", "Git: Commit", "", ""),
    ("git.stageAll", "Git: Stage All Changes", "", ""),
    ("git.unstageAll", "Git: Unstage All Changes", "", ""),
    ("git.stage", "Git: Stage This File", "", ""),
    ("git.openChange", "Git: Show Changes of This File", "", ""),
    ("git.fileHistory", "Git: History of This File…", "", ""),
    ("git.sync", "Git: Sync (Pull and Push)", "", ""),
    ("git.pull", "Git: Pull", "", ""),
    ("git.push", "Git: Push", "", ""),
    ("git.fetch", "Git: Fetch", "", ""),
    ("git.checkout", "Git: Switch Branch…", "", ""),
    ("git.branch", "Git: Create Branch…", "", ""),
    ("git.merge", "Git: Merge Branch…", "", ""),
    ("git.deleteBranch", "Git: Delete Branch…", "", ""),
    ("git.mergeAbort", "Git: Abort Merge", "", ""),
    ("git.stash", "Git: Stash", "", ""),
    ("git.stashPop", "Git: Pop Stash", "", ""),
    ("git.undoCommit", "Git: Undo Last Commit", "", ""),
    ("git.amend", "Git: Amend Last Commit", "", ""),
    ("git.init", "Git: Initialize Repository", "", ""),
    ("git.clone", "Git: Clone Repository…", "", ""),
    ("github.publish", "Git: Put Projects on GitHub…", "", ""),
    ("github.signIn", "Git: Sign In to GitHub…", "", ""),
    ("codeStudio.toggleBranches", "Git: History of All Branches or the Current One", "", ""),
    ("codeStudio.compareAsText", "View: Compare as Text or as Picture", "", ""),
    ("codeStudio.reopenDiagram", "View: Show Diagram as Text or as Picture", "", ""),
    ("codeStudio.drawioTheme", "Preferences: draw.io Theme", "", ""),
    ("codeStudio.agentModel", "AI Agents: Choose Local Model", "", ""),
    ("codeStudio.stopLlama", "AI Agents: Stop llama Server", "", ""),
    ("latex.build", "LaTeX: Build and Show the PDF", "", ""),
    ("codeStudio.agent.pi", "AI: Start pi in This Folder", "", ""),
    ("codeStudio.agent.goose", "AI: Start goose in This Folder", "", ""),
    ("codeStudio.agent.file", "AI: Tell the Agent About This File", "", ""),
    ("codeStudio.agent.selection", "AI: Send the Selection to the Agent", "", ""),
    ("platformio.build", "PlatformIO: Build", "ctrl+alt+b", ""),
    ("platformio.upload", "PlatformIO: Upload", "ctrl+alt+u", ""),
    ("platformio.monitor", "PlatformIO: Serial Monitor", "ctrl+alt+s", ""),
    ("platformio.uploadMonitor", "PlatformIO: Upload and Monitor", "", ""),
    ("platformio.clean", "PlatformIO: Clean", "", ""),
    ("platformio.new", "PlatformIO: New Project…", "", ""),
    ("platformio.home", "PlatformIO: Home", "", ""),
    ("platformio.port", "PlatformIO: Select Port…", "", ""),
    ("platformio.env", "PlatformIO: Select Environment…", "", ""),
    ("platformio.index", "PlatformIO: Rebuild Code Completion", "", ""),
    ("workbench.action.reloadWindow", "Reload Extensions and Settings", "", ""),
];

/// Commands that work even while the terminal has the keyboard. The rest of the keys go to the shell.
pub const IN_TERMINAL: &[&str] = &[
    "workbench.action.showCommands",
    "workbench.action.quickOpen",
    "workbench.action.terminal.",
    "workbench.action.toggle",
    "workbench.action.focus",
    "workbench.action.nextEditor",
    "workbench.action.previousEditor",
    "workbench.view.",
    "workbench.actions.view.",
    "workbench.action.zoom",
    "workbench.action.quit",
    "workbench.action.newWindow",
    "workbench.action.closeActiveEditor",
    "platformio.",
    "codeStudio.",
    "workbench.action.tasks.",
];

pub fn normal(keys: &str) -> String {
    let one = |k: &str| {
        let k = k.to_lowercase();
        // A trailing `+` or `-` is a key of its own.
        let (mods, key) = match k.rfind('+') {
            Some(i) if i + 1 < k.len() => (&k[..i], &k[i + 1..]),
            Some(i) if k.ends_with("num+") => (&k[..i - 3], &k[i - 3..]),
            Some(i) if i > 0 => (&k[..i.saturating_sub(1)], &k[i..]),
            _ => ("", k.as_str()),
        };
        let has = |m: &str| mods.split('+').any(|x| x == m);
        let mut out = String::new();
        for m in ["ctrl", "shift", "alt"] {
            if has(m) {
                out += m;
                out.push('+');
            }
        }
        out + match key {
            "escape" => "esc",
            "del" => "delete",
            "return" => "enter",
            k => k,
        }
    };
    keys.split_whitespace().map(one).collect::<Vec<_>>().join(" ")
}

pub const TEMPLATE: &str = r#"// Keyboard shortcuts, in VS Code's format. Later ones win. A "-" before a command takes its key away.
[
	// { "key": "ctrl+shift+d", "command": "editor.action.copyLinesDownAction", "when": "editorTextFocus" },
	// { "key": "ctrl+d", "command": "-editor.action.addSelectionToNextFindMatch" }
]
"#;

pub fn load(own: &Path) -> Vec<Binding> {
    let mut all: Vec<Binding> = vec![];
    for (command, _, keys, when) in COMMANDS {
        all.extend(keys.split('|').filter(|k| !k.is_empty()).map(|k| Binding { keys: normal(k), command: command.to_string(), when: when.to_string() }));
    }
    let vscode = std::env::var_os("APPDATA").map(|a| Path::new(&a).join("Code/User/keybindings.json"));
    for file in vscode.iter().map(|p| p.as_path()).chain([own]) {
        let v = std::fs::read(file).ok().and_then(|b| json::parse_bytes(&b)).unwrap_or_default();
        for b in v.as_array().into_iter().flatten() {
            let (Some(k), Some(c)) = (b["key"].as_str(), b["command"].as_str()) else { continue };
            let k = normal(k);
            match c.strip_prefix('-') {
                Some(c) => all.retain(|b| b.command != c || b.keys != k),
                None => all.push(Binding { keys: k, command: c.into(), when: b["when"].as_str().unwrap_or("").into() }),
            }
        }
    }
    all
}

/// Shows keys as on the menus: `Ctrl+Shift+P`.
pub fn pretty(keys: &str) -> String {
    let one = |k: &str| {
        let up = |p: &str| p.chars().next().map_or(String::new(), |c| c.to_uppercase().chain(p.chars().skip(1)).collect::<String>());
        k.split('+').map(up).collect::<Vec<_>>().join("+")
    };
    keys.split(' ').map(one).collect::<Vec<_>>().join(" ")
}

/// The name of a key, from its virtual key code.
pub fn name(vk: u16, plain: impl Fn(u16) -> Option<char>) -> String {
    match vk {
        0x08 => "backspace".into(),
        0x09 => "tab".into(),
        0x0d => "enter".into(),
        0x1b => "esc".into(),
        0x20 => "space".into(),
        0x21 => "pageup".into(),
        0x22 => "pagedown".into(),
        0x23 => "end".into(),
        0x24 => "home".into(),
        0x25 => "left".into(),
        0x26 => "up".into(),
        0x27 => "right".into(),
        0x28 => "down".into(),
        0x2d => "insert".into(),
        0x2e => "delete".into(),
        0x60..=0x69 => format!("num{}", vk - 0x60),
        0x6b => "num+".into(),
        0x6d => "num-".into(),
        0x70..=0x87 => format!("f{}", vk - 0x6f),
        _ => plain(vk).map_or(String::new(), |c| c.to_lowercase().collect()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_names() {
        assert_eq!(normal("Shift+Ctrl+P"), "ctrl+shift+p");
        assert_eq!(normal("ctrl+k ctrl+S"), "ctrl+k ctrl+s");
        assert_eq!(normal("ctrl+num+"), "ctrl+num+");
        assert_eq!(normal("ctrl+-"), "ctrl+-");
        assert_eq!(pretty("ctrl+k s"), "Ctrl+K S");
        let mut seen = std::collections::HashSet::new();
        for c in COMMANDS {
            assert!(seen.insert(c.0), "{} is there twice", c.0);
        }
    }
}
