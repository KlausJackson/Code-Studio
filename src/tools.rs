//! Programs that already exist on the computer: language servers, formatters and compilers.
//! Many VS Code extensions bring theirs along, so those are used where they are.

use crate::{bg, ext, settings::Settings};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub struct Server {
    pub name: String,
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub init: Value,
    /// Speaks TypeScript's own protocol.
    pub ts: bool,
}

/// What an extension without themes or grammars is still good for here.
pub fn uses_of(id: &str) -> Option<&'static str> {
    Some(match id {
        "rust-lang.rust-analyzer" | "golang.go" | "redhat.vscode-yaml" | "redhat.java" | "llvm-vs-code-extensions.vscode-clangd" | "dart-code.dart-code" | "ms-vscode.vscode-typescript-next" => "language server",
        "ms-python.python" => "language server",
        "esbenp.prettier-vscode" | "ms-python.black-formatter" | "ms-vscode.cpptools" => "formatter",
        "hediet.vscode-drawio" => "diagram editor",
        "platformio.platformio-ide" => "built in: PlatformIO view",
        "usernamehw.errorlens" => "built in: problems at the end of the line",
        "eamodio.gitlens" | "mhutchie.git-graph" | "donjayamanne.githistory" => "built in: commit history",
        "alefragnani.project-manager" => "built in: Open Project",
        "formulahendry.code-runner" => "built in: Run File",
        "tomoki1207.pdf" | "shd101wyy.markdown-preview-enhanced" => "built in: preview",
        "james-yu.latex-workshop" => "built in: LaTeX build, PDF and formatting",
        "dotjoshjohnson.xml" => "built in: XML formatting",
        _ => return None,
    })
}

pub fn first(dir: &Path, test: impl Fn(&str) -> bool) -> Option<PathBuf> {
    let mut all: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| test(&p.file_name().unwrap_or_default().to_string_lossy())).collect();
    all.sort();
    all.pop()
}

/// The `extensions` folder inside VS Code itself.
pub fn vscode_builtin() -> Option<PathBuf> {
    let from_path = bg::which("code").and_then(|c| Some(PathBuf::from(c).parent()?.parent()?.to_path_buf()));
    let local = std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join("Programs/Microsoft VS Code"));
    let all = std::env::var_os("ProgramFiles").map(|l| PathBuf::from(l).join("Microsoft VS Code"));
    for root in [from_path, local, all].into_iter().flatten() {
        // Newer versions have a folder named after their commit in between.
        for d in std::iter::once(root.clone()).chain(std::fs::read_dir(&root).into_iter().flatten().flatten().map(|e| e.path())) {
            let e = d.join("resources/app/extensions");
            if e.is_dir() {
                return Some(e);
            }
        }
    }
    None
}

pub fn clangd(data: &Path, s: &Settings) -> Option<String> {
    let set = s.trusted("clangd.path").as_str().filter(|p| Path::new(p).is_file()).map(String::from);
    let own = || first(&data.join("tools"), |n| n.starts_with("clangd")).map(|d| d.join("bin/clangd.exe")).filter(|p| p.is_file());
    let vscode = || {
        let install = PathBuf::from(std::env::var_os("APPDATA")?).join("Code/User/globalStorage/llvm-vs-code-extensions.vscode-clangd/install");
        let v = first(&install, |_| true)?;
        Some(first(&v, |n| n.starts_with("clangd"))?.join("bin/clangd.exe")).filter(|p| p.is_file())
    };
    set.or_else(|| bg::which("clangd")).or_else(|| own().or_else(vscode).map(|p| bg::show(&p)))
}

/// The language server for a language, or a hint what to do to get one.
pub fn server(lang: &str, root: &Path, data: &Path, s: &Settings) -> Result<Server, Option<String>> {
    let own = data.join("extensions");
    let set = &s.trusted("codeStudio.languageServers")[lang];
    if set == false || !s.bool("codeStudio.languageServers.enabled", true) {
        return Err(None);
    }
    let make = |name: &str, program: String, args: &[&str]| Server { name: name.into(), program, args: args.iter().map(|a| a.to_string()).collect(), env: vec![], init: Value::Null, ts: false };
    if let Some(c) = set["command"].as_array() {
        let c: Vec<String> = c.iter().filter_map(|c| c.as_str()).map(Into::into).collect();
        let Some((program, args)) = c.split_first() else { return Err(None) };
        return Ok(Server { args: args.to_vec(), init: set["initializationOptions"].clone(), ..make(lang, program.clone(), &[]) });
    }
    let node = |name: &str, script: PathBuf| match bg::which("node") {
        Some(n) if script.is_file() => Ok(make(name, n, &[&bg::show(&script), "--stdio"])),
        Some(_) => Err(None),
        None => Err(Some(format!("{name} needs Node.js"))),
    };
    let builtin = |kind: &str| {
        let d = vscode_builtin().ok_or(None)?;
        let mut s = node(&format!("{kind} language server"), d.join(format!("{kind}-language-features/server/dist/node/{kind}ServerMain.js")))?;
        s.init = json!({"provideFormatter": true, "embeddedLanguages": {"css": true, "javascript": true}});
        Ok(s)
    };
    match lang {
        "rust" => {
            let e = ext::find("rust-lang.rust-analyzer", &own).map(|d| d.join("server/rust-analyzer.exe")).filter(|p| p.is_file());
            let p = e.map(|p| bg::show(&p)).or_else(|| bg::which("rust-analyzer")).ok_or(Some("Install rust-analyzer: rustup component add rust-analyzer".to_string()))?;
            // Checking on save is what makes it heavy, but also what shows the errors.
            Ok(Server { init: s.section("rust-analyzer"), ..make("rust-analyzer", p, &[]) })
        }
        "c" | "cpp" | "cuda-cpp" | "objective-c" => {
            let p = clangd(data, s).ok_or(Some("C and C++ help needs clangd: put it on the PATH, or set clangd.path".to_string()))?;
            let mut args = vec!["--header-insertion=never".to_string(), "--background-index-priority=background".into(), "-j=2".into(), "--pch-storage=disk".into()];
            let db = root.join(".pio/code-studio");
            if db.join("compile_commands.json").is_file() {
                args.push(format!("--compile-commands-dir={}", bg::show(&db)));
            }
            // Lets clangd ask PlatformIO's own compilers for their include folders, and nobody else's.
            if let Some(core) = crate::pio::core_dir() {
                args.push(format!("--query-driver={}/packages/**", bg::show(&core).replace('\\', "/")));
            }
            Ok(Server { args, ..make("clangd", p, &[]) })
        }
        "python" => {
            for name in ["basedpyright-langserver", "pyright-langserver"] {
                if let Some(p) = bg::which(name) {
                    return Ok(make(name, p, &["--stdio"]));
                }
            }
            if let Some(p) = bg::which("pylsp") {
                return Ok(make("pylsp", p, &[]));
            }
            let script = ext::find("ms-python.python", &own).map(|d| d.join("python_files/run-jedi-language-server.py")).filter(|p| p.is_file());
            let script = script.ok_or(Some("For Python help: npm install -g pyright".to_string()))?;
            Ok(make("jedi", python(root, s).ok_or(Some("Python was not found".to_string()))?, &[&bg::show(&script)]))
        }
        "go" => bg::which("gopls").map(|p| make("gopls", p, &[])).ok_or(Some("For Go help: go install golang.org/x/tools/gopls@latest".into())),
        "javascript" | "typescript" | "javascriptreact" | "typescriptreact" => {
            let own_ts = root.join("node_modules/typescript/lib/tsserver.js");
            let next = || ext::find("ms-vscode.vscode-typescript-next", &own).map(|d| d.join("node_modules/typescript/lib/tsserver.js"));
            let code = || vscode_builtin().map(|d| d.join("node_modules/typescript/lib/tsserver.js"));
            // A project's own TypeScript would be a program from the project, so it is only a last resort.
            let script = [code(), next(), Some(own_ts)].into_iter().flatten().find(|p| p.is_file()).ok_or(Some("For JavaScript and TypeScript help: npm install typescript".to_string()))?;
            let mut sv = node("TypeScript", script)?;
            sv.args = vec!["--max-old-space-size=2048".into(), sv.args[0].clone(), "--disableAutomaticTypingAcquisition".into()];
            sv.ts = true;
            Ok(sv)
        }
        "html" => builtin("html"),
        "css" | "scss" | "less" => builtin("css"),
        "json" | "jsonc" => builtin("json"),
        "yaml" | "dockercompose" => {
            let d = ext::find("redhat.vscode-yaml", &own).ok_or(None)?;
            node("YAML", d.join("dist/languageserver.js"))
        }
        "dart" => bg::which("dart").map(|p| make("Dart", p, &["language-server", "--protocol=lsp"])).ok_or(None),
        "java" => {
            let d = ext::find("redhat.java", &own).ok_or(Some("For Java help, install the extension redhat.java".to_string()))?;
            let jar = first(&d.join("server/plugins"), |n| n.starts_with("org.eclipse.equinox.launcher_")).ok_or(None)?;
            let java = first(&d.join("jre"), |_| true).map(|j| bg::show(&j.join("bin/java.exe"))).or_else(|| bg::which("java")).ok_or(Some("Java was not found".to_string()))?;
            let name: String = bg::show(root).chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect();
            let (jar, conf, ws) = (bg::show(&jar), bg::show(&d.join("server/config_win")), bg::show(&data.join("cache/java").join(name)));
            Ok(make(
                "Java",
                java,
                &["-Declipse.application=org.eclipse.jdt.ls.core.id1", "-Dosgi.bundles.defaultStartLevel=4", "-Declipse.product=org.eclipse.jdt.ls.core.product", "-XX:+UseSerialGC", "-Xmx1G", "--add-modules=ALL-SYSTEM", "--add-opens", "java.base/java.util=ALL-UNNAMED", "--add-opens", "java.base/java.lang=ALL-UNNAMED", "-jar", &jar, "-configuration", &conf, "-data", &ws],
            ))
        }
        _ => Err(None),
    }
}

/// A project's virtual environment, the configured interpreter, or the one on the PATH.
pub fn python(root: &Path, s: &Settings) -> Option<String> {
    let venv = [".venv", "venv"].iter().map(|d| root.join(d).join("Scripts/python.exe")).find(|p| p.is_file());
    let set = s.trusted("python.defaultInterpreterPath").as_str().map(PathBuf::from).filter(|p| p.is_file());
    venv.or(set).map(|p| bg::show(&p)).or_else(|| bg::which("python"))
}

/// A command that reads a file's text and writes it formatted.
pub fn formatter(lang: &str, path: &Path, root: &Path, data: &Path, s: &Settings) -> Option<std::process::Command> {
    let own = data.join("extensions");
    let dir = path.parent().unwrap_or(root);
    let mut c = match lang {
        "rust" => {
            let mut c = bg::command(&bg::which("rustfmt")?);
            let edition = root.ancestors().chain(dir.ancestors()).find_map(|d| std::fs::read_to_string(d.join("Cargo.toml")).ok()).and_then(|t| {
                let l = t.lines().find(|l| l.trim_start().starts_with("edition") && l.contains('"'))?.to_string();
                l.split('"').nth(1).map(String::from)
            });
            c.args(["--emit", "stdout", "--edition", &edition.unwrap_or("2021".into())]);
            c
        }
        "go" => bg::command(&bg::which("gofmt")?),
        "c" | "cpp" | "objective-c" | "cuda-cpp" => {
            let e = ext::find("ms-vscode.cpptools", &own).map(|d| d.join("LLVM/bin/clang-format.exe")).filter(|p| p.is_file());
            let clangd = clangd(data, s).map(|p| Path::new(&p).with_file_name("clang-format.exe")).filter(|p| p.is_file());
            let mut c = bg::command(&bg::which("clang-format").or(e.or(clangd).map(|p| bg::show(&p)))?);
            let style = s.str("C_Cpp.clang_format_fallbackStyle", "Visual Studio");
            let style = if style == "Visual Studio" { "{ BasedOnStyle: LLVM, UseTab: Never, IndentWidth: 4, TabWidth: 4, BreakBeforeBraces: Allman, AllowShortIfStatementsOnASingleLine: false, IndentCaseLabels: false, ColumnLimit: 0, AccessModifierOffset: -4 }" } else { style };
            c.arg("--style=file").arg(format!("--fallback-style={}", if style.starts_with('{') { "LLVM" } else { style })).arg(format!("--assume-filename={}", bg::show(path)));
            if style.starts_with('{') && !dir.ancestors().any(|d| d.join(".clang-format").is_file() || d.join("_clang-format").is_file()) {
                let program = c.get_program().to_os_string();
                c = bg::command(&program.to_string_lossy());
                c.arg(format!("--style={style}")).arg(format!("--assume-filename={}", bg::show(path)));
            }
            c
        }
        "python" => {
            let mut c = bg::command(&python(root, s)?);
            let libs = ext::find("ms-python.black-formatter", &own).map(|d| d.join("bundled/libs")).filter(|d| d.is_dir());
            if let Some(l) = libs {
                c.env("PYTHONPATH", l);
            }
            c.args(["-m", "black", "-q", "-"]);
            c
        }
        "javascript" | "typescript" | "javascriptreact" | "typescriptreact" | "css" | "scss" | "less" | "html" | "vue" | "json" | "jsonc" | "markdown" | "yaml" | "graphql" => {
            // HTML and CSS may be set to VS Code's own formatters, which are language servers.
            if s.lang(lang, "editor.defaultFormatter").as_str().is_some_and(|f| f.starts_with("vscode.")) {
                return None;
            }
            let script = ext::find("esbenp.prettier-vscode", &own)?.join("node_modules/prettier/bin/prettier.cjs");
            if !script.is_file() {
                return None;
            }
            let mut c = bg::command(&bg::which("node")?);
            c.arg(script).arg("--stdin-filepath").arg(path);
            for (key, flag) in [("tabWidth", "tab-width"), ("printWidth", "print-width"), ("trailingComma", "trailing-comma"), ("arrowParens", "arrow-parens"), ("proseWrap", "prose-wrap")] {
                match s.get(&format!("prettier.{key}")) {
                    Value::Null => {}
                    Value::String(v) => _ = c.arg(format!("--{flag}={v}")),
                    v => _ = c.arg(format!("--{flag}={v}")),
                }
            }
            for (key, yes, no) in [("useTabs", "--use-tabs", ""), ("semi", "", "--no-semi"), ("singleQuote", "--single-quote", ""), ("jsxSingleQuote", "--jsx-single-quote", ""), ("bracketSameLine", "--bracket-same-line", ""), ("bracketSpacing", "", "--no-bracket-spacing")] {
                match s.get(&format!("prettier.{key}")).as_bool() {
                    Some(true) if !yes.is_empty() => _ = c.arg(yes),
                    Some(false) if !no.is_empty() => _ = c.arg(no),
                    _ => {}
                }
            }
            c.arg("--config-precedence=prefer-file");
            c
        }
        "latex" | "tex" => {
            // Its log goes to the null device and not beside the file.
            let mut c = bg::command(&bg::which("latexindent")?);
            c.args(["-g=nul", "-"]);
            c
        }
        _ => return None,
    };
    c.current_dir(dir);
    Some(c)
}

/// Whether there is something to run for a language. Quick, because it is asked with every frame.
pub fn can_run(lang: &str, s: &Settings) -> bool {
    ["python", "javascript", "typescript", "go", "c", "cpp", "rust", "java", "powershell", "bat", "shellscript", "php", "ruby", "lua", "perl", "dart", "r", "latex", "tex"].contains(&lang) || own(lang, "command", s).is_some() || s.trusted("code-runner.executorMap")[lang].is_string()
}

/// What the user set under "codeStudio.run" for a language.
fn own<'a>(lang: &str, key: &str, s: &'a Settings) -> Option<&'a str> {
    s.trusted("codeStudio.run")[lang][key].as_str().filter(|c| !c.trim().is_empty())
}

/// Puts the commands that come first, like the one that activates an environment, in front of a command.
pub fn with_first(lang: &str, command: String, path: &Path, root: &Path, s: &Settings) -> String {
    match own(lang, "before", s) {
        Some(b) => format!("{} && {command}", fill(b, path, root)),
        None => command,
    }
}

/// The Python to call: the one of the environment, if a command that comes first sets one up.
fn python_name(root: &Path, s: &Settings) -> Option<String> {
    if own("python", "before", s).is_some() { Some("python".into()) } else { python(root, s) }
}

/// Folder of the commands of the conda in the settings: `activate` and `conda` then work in terminals.
pub fn conda(s: &Settings) -> Option<String> {
    let dirs = ["python.defaultInterpreterPath", "python.condaPath"].iter().filter_map(|k| Path::new(s.trusted(k).as_str()?).parent().map(Path::to_path_buf));
    dirs.flat_map(|d| [d.join("condabin"), d.join("../condabin"), d.join("../../condabin")]).find(|d| d.join("conda.bat").is_file()).map(|d| bg::show(&std::path::absolute(&d).unwrap_or(d)))
}

/// The command that runs a file, in the notation of the Code Runner extension.
pub fn run_command(lang: &str, path: &Path, root: &Path, s: &Settings) -> Option<String> {
    if let Some(c) = own(lang, "command", s) {
        return Some(fill(&if c.contains('$') { c.to_string() } else { format!("{c} $fileName") }, path, root));
    }
    if lang == "rust" && path.ancestors().any(|d| d.join("Cargo.toml").is_file()) {
        return Some("cargo run".into());
    }
    if lang == "python" {
        let py = python_name(root, s).unwrap_or("python".into());
        return Some(fill(&format!("\"{py}\" -u $fullFileName"), path, root));
    }
    if let Some(c) = standard(lang) {
        return Some(fill(&c, path, root));
    }
    let own = s.trusted("code-runner.executorMap")[lang].as_str()?;
    let own = if own.contains('$') { own.to_string() } else { format!("{own} $fileName") };
    Some(fill(&own, path, root))
}

/// What runs a language when nobody says otherwise.
pub fn standard(lang: &str) -> Option<String> {
    let exe = "\"$dir$fileNameWithoutExt.exe\"";
    let (c, cpp, rs) = (format!("gcc $fileName -o {exe} && {exe}"), format!("g++ -std=c++17 $fileName -o {exe} && {exe}"), format!("rustc $fileName -o {exe} && {exe}"));
    let standard = match lang {
        "python" => "python -u $fullFileName",
        "javascript" => "node $fileName",
        "typescript" => "npx ts-node $fileName",
        "go" => "go run $fileName",
        "c" => &c,
        "cpp" => &cpp,
        "rust" => &rs,
        "java" => "java $fileName",
        "powershell" => "powershell -ExecutionPolicy ByPass -File $fileName",
        "bat" => "$fileName",
        "shellscript" => "bash $fileName",
        "php" => "php $fileName",
        "ruby" => "ruby $fileName",
        "lua" => "lua $fileName",
        "perl" => "perl $fileName",
        "dart" => "dart $fileName",
        "r" => "Rscript $fileName",
        _ => return None,
    };
    Some(standard.into())
}

fn fill(c: &str, path: &Path, root: &Path) -> String {
    let dir = bg::show(path.parent().unwrap_or(root)) + "\\";
    let q = |s: &str| if s.contains([' ', '&', '(', ')', '^']) && !s.contains('"') { format!("\"{s}\"") } else { s.to_string() };
    let name = |o: Option<&std::ffi::OsStr>| o.unwrap_or_default().to_string_lossy().into_owned();
    let (file, stem) = (name(path.file_name()), name(path.file_stem()));
    let quoted = c.replace("\"$dir$fileNameWithoutExt.exe\"", &format!("\"{dir}{stem}.exe\""));
    quoted.replace("$workspaceRoot", &q(&bg::show(root))).replace("$fullFileName", &q(&bg::show(path))).replace("$fileNameWithoutExt", &q(&stem)).replace("$fileName", &q(&file)).replace("$dirWithoutTrailingSlash", &q(dir.trim_end_matches('\\'))).replace("$dir", &q(&dir))
}

/// A debugger that works in the terminal.
pub fn debug_command(lang: &str, path: &Path, root: &Path, s: &Settings) -> Option<String> {
    Some(fill(
        match lang {
            "python" => return Some(fill(&format!("\"{}\" -m pdb $fullFileName", python_name(root, s)?), path, root)),
            "javascript" => "node inspect $fileName",
            "go" => "dlv debug $fileName",
            "c" => "gcc -g -O0 $fileName -o \"$dir$fileNameWithoutExt.exe\" && gdb -q \"$dir$fileNameWithoutExt.exe\"",
            "cpp" => "g++ -g -O0 $fileName -o \"$dir$fileNameWithoutExt.exe\" && gdb -q \"$dir$fileNameWithoutExt.exe\"",
            _ => return None,
        },
        path,
        root,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_commands() {
        let c = fill("gcc $fileName -o \"$dir$fileNameWithoutExt.exe\"", Path::new("C:\\a b\\x.c"), Path::new("C:\\a b"));
        assert_eq!(c, "gcc x.c -o \"C:\\a b\\x.exe\"");
    }
}
