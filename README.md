# Code Studio

A light code editor for Windows, written in Rust. It looks and behaves like VS Code where that matters, and leaves out the rest. It draws its own window (Win32 and DirectWrite), so there is no browser engine behind the editor. WebView2 runs only while a draw.io, PDF, preview, llama-ui, GitHub or portfolio tab is open.

## What it does

- Files, folders and multi-folder workspaces (`.code-workspace`), tabs, split editors, session restore, *Auto Save* (File menu; its state is on the menu), *Start with Windows* (gear menu)
- Explorer with Git colours: ignored files are dimmed, a dot marks files that are not saved, and the end of each row says in words what its mark means
- Timeline of the selected file: its commits, a copy from each save (also when another program changed it while it was open), and the copies VS Code made. Compare them or put one back
- Code map beside the text (View > Code Map)
- Syntax colouring with VS Code's own grammars, folding, bracket pairs, indent guides, several cursors, snippets
- *Project Manager* in the side bar (Ctrl+Alt+R): every Git project below `codeStudio.projectFolders` (or Project Manager's `projectManager.git.baseFolders`), and folders added there that have no Git (yet), marked and filtered as public, private or local. Click to switch, pin, open in a new window, clone. Whether a project is public comes from GitHub through `gh`: one request the first time, then only with the GitHub button. A project that is only here goes to GitHub with one button (it makes the first commit and the repository, links them and pushes; files over 100 MB and files with keys stay out; if the account has a repository of that name, it goes into that one and both histories are joined), several at once with the button at the top, and another button switches a repository between public and private
- The icons at the left can be dragged into another order. A right click hides and shows them
- *Pictures and Videos* in the side bar, and a right click on a file: an `.ico` from a picture (16 to 256 pixels), a GIF from a video (needs `ffmpeg`), one or many at once. Always new files, the originals are not touched
- Selecting a word marks every other place with it, in the text and on the code map
- Find and replace in a file and in the whole project (all, one file or one match), quick open, command palette, configurable shortcuts
- Git: changes (plain, by folder or by kind), diffs, staging, commits, branches, history of all branches with the lines of their merges, stash, pull and push, merge conflicts
- Terminals, tasks, *Run File*, problems found in the output of compilers. *Run > Commands for Each Language* sets what runs before a file, like `activate base`, and the command for the file itself (`codeStudio.run`). The conda of `python.defaultInterpreterPath` works in every terminal
- Right click in the explorer: the structure of the project as Markdown, also in the clipboard (`codeStudio.structureIgnore` says what to leave out), a `.gitignore` for the common languages, and *Ignore This*
- Language servers: completion, errors, hover, definitions, references, *Rename in All Files* (F2), quick fixes, formatting
- PlatformIO: environments, build, upload, serial monitor, tests, new projects, PlatformIO Home
- LaTeX with the TeX distribution on the computer: *Run* builds with `latexmk` and shows the PDF beside the text, errors go to their lines, formatting uses `latexindent`. `% !TEX root` and `% !TEX program` count. Every `\section` has a colour of its own in the editor (`"codeStudio.latexSectionColors": false` turns it off)
- GitHub: sign in and clone your repositories from a list (needs GitHub's program `gh`, which keeps the login)
- AI agents: `pi` and `goose` run in a terminal in the open folder and can be told about the open file or the selection. llama-ui opens in a tab (`codeStudio.llamaUrl`, `http://127.0.0.1:9931/` by default)
- Two icons at the left open your GitHub page and your portfolio in a tab (`codeStudio.githubUrl`, `codeStudio.portfolioUrl`)
- Formatting with the tools of the extensions, plus its own for XML and for HTML texts that are spread over lines
- draw.io diagrams (needs the *Draw.io Integration* extension): edit them, choose the look of draw.io in the status bar, and compare versions as pictures or as text
- Markdown (with a copy button on code) and PDF preview, pictures, which can be compared too

## Extensions

Code Studio reads the extensions that VS Code has installed, and can install more from Open VSX or a `.vsix` file. It uses what an extension *contains*: colour themes, icon themes, grammars, language settings, snippets, and the language servers and formatters it brings along. It does not run extension code. What VS Code installs or uninstalls while Code Studio runs is noticed within seconds.

## A local model for pi and goose

Choose it under *AI Agents → Model*. New sessions then work with that model, and the settings of `pi` and `goose` themselves are not touched. If no llama server runs, Code Studio starts one with 32768 tokens of context (`codeStudio.llamaContext`) and without long thinking (`codeStudio.llamaThinking`), and ends it when the window closes. The server the Llama app starts may have only 4096 tokens on a small graphics card, less than an agent's first message; Code Studio offers to restart it. A right click on the llama icon stops the server and the app in the system tray.

## Settings

Settings come from, in this order: `.vscode/settings.json` of the workspace, Code Studio's own `settings.json`, and VS Code's user settings, which are only read. Names are the same as in VS Code. Everything Code Studio writes is in the folder `data` beside the program, also the copies for the timeline (`data/history`: at most 30 per file, files up to 2 MB; `"workbench.localHistory.enabled": false` turns them off). The one exception is *Start with Windows*, an entry in the user's `Run` key of the registry.

## Building

    cargo build --release

`assets/builtin.zip` is made by `tools/pack_assets.py`, `assets/app.res` from `assets/app.rc`. Tests: `cargo test`.

## Not there

A graphical debugger (debuggers run in the terminal), semantic colouring, Emmet, and extensions that need VS Code's API.

Licensed under MIT, see [LICENSE](LICENSE). For the parts that come from others, see [THIRD-PARTY.txt](THIRD-PARTY.txt).
