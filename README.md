# Code Studio

A light code editor for Windows, written in Rust. It looks and behaves like VS Code where that matters, reads the themes and settings VS Code already has, and brings along things that VS Code does not have or only gets from extensions.

![Code Studio with a Python file, the explorer, the timeline and the code map](docs/pictures/code.png)

It draws its own window with Win32 and DirectWrite, so there is no browser engine behind the editor. WebView2 runs only while a tab shows a page: draw.io, a PDF, a preview, Word or Excel, llama-ui, GitHub or the portfolio.

**Contents:** [Only here](#only-here) · [Also in it](#also-in-it) · [Extensions](#extensions) · [A local model](#a-local-model-for-pi-and-goose) · [Settings](#settings) · [Building](#building) · [Not there](#not-there)

## Only here

What a plain VS Code does not do. Everything below is in the program itself, with no extension to install unless it says so.

| | |
|---|---|
| [Project Manager](#all-projects-in-one-list) | every project of the computer in one list, public, private or local |
| [To GitHub with one click](#to-github-with-one-click) | makes the repository, links it and pushes |
| [Word and Excel](#word-and-excel) | read `.docx` and `.xlsx` in a tab |
| [README button](#readme-and-previews) | the README of a project, ready to read |
| [Right click tools](#right-click-tools) | ZIP, structure as Markdown, `.gitignore` |
| [Pictures and Videos](#pictures-and-videos) | ICO from pictures, GIF from videos |
| [draw.io compare](#drawio-compared-as-pictures) | what changed in a diagram, as a picture |
| [LaTeX](#latex-with-a-colour-for-each-section) | a colour for each section, the PDF beside it |
| [Timeline](#a-timeline-that-misses-nothing) | commits and copies, also of changes by other programs |
| [AI agents](#ai-agents-on-your-own-computer) | `pi`, `goose` and a local llama server |
| [PlatformIO](#platformio) | build, upload and monitor from the side bar |
| [Commands for each language](#commands-for-each-language) | what runs before a file, such as `activate base` |

### All projects in one list

![The Project Manager with the menu of a project](docs/pictures/projects.png)

*Project Manager* (Ctrl+Alt+R) finds every Git project below `codeStudio.projectFolders`, and folders added there that have no Git yet. Click to switch, pin, open in a new window, clone. Each project keeps its own tabs: switching back shows the files and previews that were open there.

Whether a project is public comes from GitHub through `gh`: one request the first time, then only with the GitHub button.

### To GitHub with one click

A project that is only on this computer goes to GitHub with the cloud button in its row, or several at once with the button at the top. It makes the first commit and the repository, links the two and pushes. Files over 100 MB and files with keys stay out. If the account has a repository of that name already, it goes into that one and both histories are joined.

*Make Private on GitHub…* and *Make Public on GitHub…* are in the right click menu of a project, away from accidental clicks. This all needs GitHub's program [`gh`](https://cli.github.com), which keeps the login.

### Word and Excel

![An Excel workbook in a tab](docs/pictures/excel.png)

![A Word document in a tab](docs/pictures/word.png)

`.docx` with its styles, lists, tables, pictures, footnotes and formulas; `.xlsx` with all sheets, colours, merged cells, and numbers and dates as Excel writes them. The formula of a cell shows when the mouse rests on it. They are for reading: *Open in Its Own Program* is in the right click menu and at the right of the tabs. Charts, headers and footers are not shown, and the old `.doc` and `.xls` open only in their own program.

### README and previews

![The preview of a README](docs/pictures/readme.png)

The book button in the explorer opens the README of the project ready to read, also from the Project Manager without switching to that project. Links in it work: other files, folders, and headings on the same page. Code has a copy button. The size of the page and of the whole window stands at the right of the status bar; a click on it goes back to 100%.

### Right click tools

![The right click menu of the explorer](docs/pictures/menu.png)

- *Compress to ZIP*, and for folders also *Compress to ZIP without Ignored Files*, which leaves out what `.gitignore` names, such as `node_modules` and `target`. The ZIP is made beside the original, and nothing is overwritten
- *Generate Structure Markdown*: the tree of the project as a file and in the clipboard (`codeStudio.structureIgnore` says what to leave out)
- *Add .gitignore for Common Languages*, or complete the one that is there, and *Ignore This in .gitignore*

### Pictures and Videos

![The list of pictures and videos](docs/pictures/media.png)

An `.ico` from a picture (16 to 256 pixels) and a GIF from a video (needs `ffmpeg`), one or many at once, here or with a right click on the file. Always new files, the originals are not touched. Two versions of a picture can be compared too.

### draw.io compared as pictures

![Two versions of a diagram side by side](docs/pictures/drawio.png)

Diagrams open for editing, and their changes show as two pictures with what is new, changed and deleted, or as text. The look of draw.io is chosen in the status bar. Needs the *Draw.io Integration* extension, whose files it uses.

### LaTeX with a colour for each section

![LaTeX with coloured sections and the PDF](docs/pictures/latex.png)

Every `\section` has a colour of its own (`"codeStudio.latexSectionColors": false` turns it off). *Run* builds with `latexmk` of the TeX distribution on the computer and shows the PDF beside the text, errors go to their lines, and formatting uses `latexindent`. `% !TEX root` and `% !TEX program` count.

### A timeline that misses nothing

![The timeline of a file and one of its versions](docs/pictures/timeline.png)

Below the explorer: the commits of the file, a copy from each save, also when another program changed it while it was open, and the copies VS Code made. Compare them or put one back.

### AI agents on your own computer

![The panel of the AI agents](docs/pictures/agents.png)

`pi` and `goose` run in a terminal in the open folder and can be told about the open file or the selection. llama-ui opens in a tab. See [A local model](#a-local-model-for-pi-and-goose).

### PlatformIO

![The PlatformIO panel](docs/pictures/platformio.png)

Environments, build, upload, serial monitor, tests, new projects and PlatformIO Home (Ctrl+Alt+P), with the PlatformIO that is on the computer.

### Commands for each language

![The list of languages](docs/pictures/run.png)

*Run > Commands for Each Language* sets what runs before a file, like `activate base`, and the command for the file itself (`codeStudio.run`). The conda of `python.defaultInterpreterPath` works in every terminal.

### And small things

- Two icons at the left open your GitHub page and your portfolio in a tab (`codeStudio.githubUrl`, `codeStudio.portfolioUrl`)
- The end of each row in the explorer says in words what its mark means
- *Start with Windows* in the gear menu

## Also in it

- Files, folders and multi-folder workspaces (`.code-workspace`), tabs, split editors, *Auto Save*. What was open comes back at the next start: files, previews, Word and Excel files, pages, and where the cursor was
- Syntax colouring with VS Code's own grammars, folding, bracket pairs, indent guides, several cursors, snippets, code map. Selecting a word marks every other place with it
- Find and replace in a file and in the whole project (all, one file or one match), quick open, command palette, configurable shortcuts
- Git: changes (plain, by folder or by kind), diffs, staging, commits, branches, history of all branches with the lines of their merges, stash, pull and push, merge conflicts, clone from a list of your repositories
- Terminals, tasks, *Run File*, problems found in the output of compilers
- Language servers: completion, errors, hover, definitions, references, *Rename in All Files* (F2), quick fixes, formatting
- Formatting with the tools of the extensions, plus its own for XML and for HTML texts that are spread over lines
- Markdown, HTML and PDF preview, pictures
- The icons at the left can be dragged into another order. A right click hides and shows them

## Extensions

Code Studio reads the extensions that VS Code has installed, and can install more from Open VSX or a `.vsix` file. It uses what an extension *contains*: colour themes, icon themes, grammars, language settings, snippets, and the language servers and formatters it brings along. It does not run extension code. What VS Code installs or uninstalls while Code Studio runs is noticed within seconds.

## A local model for pi and goose

Choose it under *AI Agents → Model*. New sessions then work with that model, and the settings of `pi` and `goose` themselves are not touched. If no llama server runs, Code Studio starts one with 32768 tokens of context (`codeStudio.llamaContext`) and without long thinking (`codeStudio.llamaThinking`), and ends it when the window closes. The server the Llama app starts may have only 4096 tokens on a small graphics card, less than an agent's first message; Code Studio offers to restart it. A right click on the llama icon stops the server and the app in the system tray.

## Settings

Settings come from, in this order: `.vscode/settings.json` of the workspace, Code Studio's own `settings.json`, and VS Code's user settings, which are only read. Names are the same as in VS Code. Everything Code Studio writes is in the folder `data` beside the program, also the copies for the timeline (`data/history`: at most 30 per file, files up to 2 MB; `"workbench.localHistory.enabled": false` turns them off) and the pages made from Word and Excel files (`data/cache/office`, removed again when they are closed). The one exception is *Start with Windows*, an entry in the user's `Run` key of the registry.

## Building

    cargo build --release

`assets/builtin.zip` is made by `tools/pack_assets.py`, `assets/app.res` from `assets/app.rc`. Tests: `cargo test`.

## Not there

A graphical debugger (debuggers run in the terminal), semantic colouring, Emmet, and extensions that need VS Code's API.

Licensed under MIT, see [LICENSE](LICENSE). For the parts that come from others, see [THIRD-PARTY.txt](THIRD-PARTY.txt).
