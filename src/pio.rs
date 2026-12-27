//! PlatformIO: finds projects and turns their environments into tasks.

use crate::bg;
use std::path::{Path, PathBuf};

#[derive(Clone, PartialEq, Debug)]
pub struct Project {
    pub dir: PathBuf,
    pub envs: Vec<Env>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Env {
    pub name: String,
    pub board: String,
}

pub const TASKS: &[(&str, u32, &str)] = &[
    ("Build", 0xeab2, "run"),
    ("Upload", 0xeac3, "run -t upload"),
    ("Serial Monitor", 0xeb2d, "device monitor"),
    ("Upload and Monitor", 0xeb2c, "run -t upload -t monitor"),
    ("Clean", 0xea81, "run -t clean"),
    ("Test", 0xea79, "test"),
    ("Check Code", 0xea70, "check"),
    ("Upload File System", 0xeac3, "run -t uploadfs"),
    ("Erase Flash", 0xea81, "run -t erase"),
];

pub fn core_dir() -> Option<PathBuf> {
    std::env::var_os("PLATFORMIO_CORE_DIR").map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".platformio"))).filter(|p| p.is_dir())
}

/// The `pio` program.
pub fn program() -> Option<String> {
    let own = core_dir().map(|d| d.join("penv/Scripts/pio.exe")).filter(|p| p.is_file());
    own.map(|p| bg::show(&p)).or_else(|| bg::which("pio")).or_else(|| bg::which("platformio"))
}

/// Projects in a folder, up to three levels down.
pub fn find(folder: &Path) -> Vec<Project> {
    fn look(dir: &Path, depth: u8, out: &mut Vec<Project>) {
        if let Some(p) = read(dir) {
            out.push(p);
            return;
        }
        if depth == 0 || out.len() > 50 {
            return;
        }
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if e.file_type().is_ok_and(|t| t.is_dir()) && !name.starts_with('.') && !["node_modules", "target", "build"].contains(&&*name) {
                look(&e.path(), depth - 1, out);
            }
        }
    }
    let mut out = vec![];
    look(folder, 3, &mut out);
    out
}

pub fn read(dir: &Path) -> Option<Project> {
    let text = std::fs::read_to_string(dir.join("platformio.ini")).ok()?;
    Some(Project { dir: dir.into(), envs: parse(&text) })
}

fn parse(ini: &str) -> Vec<Env> {
    let mut envs: Vec<Env> = vec![];
    let mut common = String::new();
    let mut section = "";
    for line in ini.lines() {
        let line = line.trim();
        if let Some(s) = line.strip_prefix('[').and_then(|l| l.split(']').next()) {
            section = s;
            if let Some(name) = s.strip_prefix("env:") {
                envs.push(Env { name: name.into(), board: String::new() });
            }
        } else if let Some((k, v)) = line.split_once('=')
            && k.trim() == "board"
        {
            match envs.last_mut().filter(|_| section.starts_with("env:")) {
                Some(e) => e.board = v.trim().into(),
                None if section == "env" => common = v.trim().into(),
                None => {}
            }
        }
    }
    for e in &mut envs {
        if e.board.is_empty() {
            e.board = common.clone();
        }
    }
    envs
}

/// Boards PlatformIO knows: id, name, and frameworks.
pub fn boards() -> Result<Vec<(String, String, Vec<String>)>, String> {
    let mut c = bg::command(&program().ok_or("PlatformIO was not found")?);
    c.args(["boards", "--json-output"]);
    let v: serde_json::Value = serde_json::from_slice(&bg::output(c, None)?).map_err(|e| e.to_string())?;
    let s = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
    Ok(v.as_array().into_iter().flatten().map(|b| (s(&b["id"]), format!("{} · {}", s(&b["name"]), s(&b["mcu"])), b["frameworks"].as_array().into_iter().flatten().map(s).collect())).collect())
}

pub fn ports() -> Vec<(String, String)> {
    let Some(p) = program() else { return vec![] };
    let mut c = bg::command(&p);
    c.args(["device", "list", "--json-output"]);
    let v: serde_json::Value = bg::output(c, None).ok().and_then(|o| serde_json::from_slice(&o).ok()).unwrap_or_default();
    v.as_array().into_iter().flatten().filter_map(|d| Some((d["port"].as_str()?.to_string(), d["description"].as_str().unwrap_or("").to_string()))).collect()
}

/// Tells clangd how the project is compiled. Its compilers' own flags would only confuse clang.
pub fn index(dir: &Path, env: Option<&str>) -> Result<(), String> {
    let mut c = bg::command(&program().ok_or("PlatformIO was not found")?);
    c.args(["run", "-t", "compiledb"]).current_dir(dir);
    if let Some(e) = env {
        c.args(["-e", e]);
    }
    let made = dir.join("compile_commands.json");
    let had = made.exists();
    bg::output(c, None)?;
    let text = std::fs::read_to_string(&made).map_err(|e| e.to_string())?;
    let mut v: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    for e in v.as_array_mut().into_iter().flatten() {
        if let Some(cmd) = e["command"].as_str() {
            e["command"] = clean(cmd).into();
        }
    }
    let to = dir.join(".pio/code-studio");
    std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
    std::fs::write(to.join("compile_commands.json"), v.to_string()).map_err(|e| e.to_string())?;
    if !had {
        let _ = std::fs::remove_file(made);
    }
    Ok(())
}

fn clean(cmd: &str) -> String {
    const DROP: &[&str] = &["-mlongcalls", "-mtext-section-literals", "-mno-target-align", "-mtarget-align", "-fstrict-volatile-bitfields", "-fno-tree-switch-conversion", "-mdisable-hardware-atomics", "-mno-serialize-volatile", "-fno-shrink-wrap", "-freorder-blocks", "-mforce-l32", "-flto", "-fno-fat-lto-objects", "-fuse-linker-plugin", "-fipa-pta", "-free"];
    const DROP_START: &[&str] = &["-mfix-esp32", "-mdynconfig", "-fno-jump-tables", "-fstrub", "-mtune=", "-specs=", "--specs=", "-mfloat-abi=softfp"];
    cmd.split(' ').filter(|f| !DROP.contains(f) && !DROP_START.iter().any(|d| f.starts_with(d))).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environments() {
        let e = parse("[platformio]\ndefault_envs = a\n[env]\nboard = uno\n[env:a]\nplatform = x\n[env:b]\nboard = esp32dev\n");
        assert_eq!(e, [Env { name: "a".into(), board: "uno".into() }, Env { name: "b".into(), board: "esp32dev".into() }]);
        assert_eq!(clean("gcc -mlongcalls -O2 a.c"), "gcc -O2 a.c");
    }
}
