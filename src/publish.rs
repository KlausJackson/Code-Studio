//! Puts projects of this computer on GitHub, and makes those there public or private.

use crate::{app::*, bg, git, github, win};
use std::path::{Path, PathBuf};

/// GitHub refuses larger files.
const MOST: u64 = 100 << 20;

/// What would go to GitHub.
#[derive(Clone, Default)]
struct Plan {
    path: PathBuf,
    name: String,
    /// Nothing was committed yet, so this makes the first commit.
    fresh: bool,
    files: usize,
    size: u64,
    /// Lines for `.gitignore`.
    ignore: Vec<String>,
    /// Files that stay here, with the reason.
    out: Vec<String>,
    /// The repository of this name that the account has already.
    there: Option<github::Own>,
    /// Files that are in the commits already but shouldn't be.
    bad: Vec<String>,
}

/// A folder's name as GitHub takes it.
fn repo_name(folder: &str) -> String {
    let mut s = String::new();
    for c in folder.chars() {
        let c = if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '-' };
        if c != '-' || !s.ends_with('-') {
            s.push(c);
        }
    }
    let s = s.trim_matches(['-', '.']);
    if s.is_empty() { "project".into() } else { s.into() }
}

/// Files that usually hold passwords or keys.
fn is_secret(path: &str) -> bool {
    let n = path.rsplit('/').next().unwrap_or(path).to_lowercase();
    let env = n == ".env" || n.starts_with(".env.") && !["example", "sample", "template", "dist"].iter().any(|e| n.ends_with(e));
    env || [".pem", ".pfx", ".p12", ".key", ".jks", ".keystore", ".ppk"].iter().any(|e| n.ends_with(e)) || ["id_rsa", "id_ed25519", "id_ecdsa", "credentials.json", ".git-credentials"].contains(&n.as_str())
}

/// A line of `.gitignore` for just this file.
fn ignore_line(path: &str) -> String {
    let mut s = String::from("/");
    for c in path.chars() {
        if "\\*?[ ".contains(c) {
            s.push('\\');
        }
        s.push(c);
    }
    s
}

fn megabytes(n: u64) -> String {
    if n < 1 << 20 { format!("{} KB", n.div_ceil(1024)) } else { format!("{} MB", n >> 20) }
}

fn has_commits(d: &Path) -> bool {
    d.join(".git").exists() && git::git(d, &["rev-parse", "--verify", "-q", "HEAD"]).is_ok()
}

/// Looks at a project without changing anything in it.
fn plan(path: PathBuf) -> Result<Plan, String> {
    let mut p = Plan { name: repo_name(&file_name(&path)), fresh: !has_commits(&path), path, ..Default::default() };
    if !p.fresh {
        let text = git::git(&p.path, &["ls-tree", "-r", "-l", "-z", "HEAD"])?;
        for l in text.split('\0') {
            let Some((head, name)) = l.split_once('\t') else { continue };
            let size: u64 = head.rsplit(' ').next().and_then(|s| s.parse().ok()).unwrap_or(0);
            (p.files, p.size) = (p.files + 1, p.size + size);
            if size > MOST || is_secret(name) {
                p.bad.push(if size > MOST { format!("{name} ({}, GitHub refuses it)", megabytes(size)) } else { name.into() });
            }
        }
        return Ok(p);
    }
    if !p.path.join(".gitignore").exists() {
        if ["Cargo.toml", "pom.xml"].iter().any(|f| p.path.join(f).exists()) {
            p.ignore.push("target/".into());
        }
        p.ignore.extend(["node_modules/", "__pycache__/", ".venv/"].map(Into::into));
    }
    // An empty repository elsewhere tells which files Git would take.
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let own = std::env::temp_dir().join(format!("code-studio-{}-{}.git", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let (dir, tree) = (format!("--git-dir={}", bg::show(&own)), format!("--work-tree={}", bg::show(&p.path)));
    let mut args = vec![&dir[..], &tree, "ls-files", "-o", "-z", "--exclude-standard"];
    args.extend(p.ignore.iter().flat_map(|i| ["-x", i]));
    let text = git::git(&p.path, &["init", "-q", "--bare", &bg::show(&own)]).and_then(|_| git::git(&p.path, &args));
    let _ = std::fs::remove_dir_all(&own);
    for name in text?.split('\0').filter(|n| !n.is_empty()) {
        let size = std::fs::metadata(p.path.join(name)).map_or(0, |m| m.len());
        let why = if name.ends_with('/') {
            "has a Git repository of its own".into()
        } else if size > MOST {
            megabytes(size)
        } else if is_secret(name) {
            "may hold a password or key".into()
        } else {
            (p.files, p.size) = (p.files + 1, p.size + size);
            continue;
        };
        p.ignore.push(ignore_line(name));
        p.out.push(format!("{name} ({why})"));
    }
    if p.files == 0 { Err("it has no files to put there".into()) } else { Ok(p) }
}

/// Does it, and returns `owner/name`.
fn put(p: &Plan, private: bool) -> Result<String, String> {
    let d = &p.path;
    if !d.join(".git").exists() {
        git::git(d, &["init", "-q", "-b", "main"])?;
    }
    if !has_commits(d) {
        if !p.ignore.is_empty() {
            let f = d.join(".gitignore");
            let mut t = if f.exists() { std::fs::read_to_string(&f).map_err(|e| format!(".gitignore: {e}"))? } else { String::new() };
            let new: Vec<&str> = p.ignore.iter().map(|i| i.as_str()).filter(|i| !t.lines().any(|l| l == *i)).collect();
            if !t.is_empty() && !t.ends_with('\n') {
                t.push('\n');
            }
            new.iter().for_each(|l| t += &format!("{l}\n"));
            std::fs::write(&f, t).map_err(|e| format!(".gitignore: {e}"))?;
        }
        git::git(d, &["add", "-A"])?;
        git::git(d, &["commit", "-q", "-m", "First commit"])?;
    }
    if let Some(o) = &p.there {
        git::link(d, &format!("https://github.com/{}.git", o.name)).map_err(|e| format!("it is linked to {}, but not uploaded: {e}", o.name))?;
        return Ok(o.name.to_lowercase());
    }
    let r = github::gh(&["repo", "create", &p.name, if private { "--private" } else { "--public" }, "--source", &bg::show(d), "--remote", "origin", "--push"]);
    let made = git::git(d, &["remote", "get-url", "origin"]).ok().and_then(|u| crate::projects::on_github(u.trim()));
    match (r, made) {
        (Ok(_), Some(n)) => Ok(n),
        (Ok(_), None) => Err("GitHub's answer was not understood".into()),
        (Err(e), Some(n)) => Err(format!("{n} was made on GitHub, but the files did not get there. Try Publish in Source Control. {e}")),
        (Err(e), None) => Err(e),
    }
}

fn some(l: &[String]) -> String {
    let more = if l.len() > 4 { format!(" and {} more", l.len() - 4) } else { String::new() };
    format!("{}{more}", l.iter().take(4).cloned().collect::<Vec<_>>().join(", "))
}

fn word(private: bool) -> &'static str {
    if private { "private" } else { "public" }
}

impl App {
    /// Asks how one project goes to GitHub.
    pub fn put_on_github(&mut self, path: PathBuf) {
        if bg::which("gh").is_none() {
            return self.note("This needs GitHub's program gh: cli.github.com");
        }
        let items = vec![Item::new("Private", "only you see it", 0xea75).data("private"), Item::new("Public", "everybody sees it", 0xeb01)];
        self.pick(&format!("Put {} on GitHub", file_name(&path)), items, move |app, i| app.look_before_github(vec![path.clone()], i.data == "private"));
    }

    /// Lets the user mark several projects that are only on this computer.
    pub fn put_many_on_github(&mut self) {
        if bg::which("gh").is_none() {
            return self.note("This needs GitHub's program gh: cli.github.com");
        }
        let all = self.local_projects();
        if all.is_empty() {
            return self.note("Every project here has a copy elsewhere already");
        }
        self.mark_for_github(all.into_iter().map(|p| (p, false)).collect(), 2);
    }

    fn mark_for_github(&mut self, all: Vec<(PathBuf, bool)>, sel: usize) {
        let n = all.iter().filter(|a| a.1).count();
        let what = if n == 0 { "mark projects below first".to_string() } else { format!("{n} marked") };
        let mut items = vec![Item::new("Put the Marked Ones on GitHub as Private", &what, 0xea75).data("private"), Item::new("Put the Marked Ones on GitHub as Public", &what, 0xeb01).data("public")];
        items.extend(all.iter().enumerate().map(|(i, (p, on))| Item::new(file_name(p), p.parent().map(bg::show).unwrap_or_default(), if *on { 0xeab2 } else { 0xeabc }).data(i.to_string())));
        self.pick("Projects that are only on this computer (Enter marks one)", items, move |app, i| {
            let mut all = all.clone();
            if let Ok(n) = i.data.parse::<usize>() {
                all[n].1 ^= true;
                return app.mark_for_github(all, n + 2);
            }
            let marked: Vec<PathBuf> = all.iter().filter(|a| a.1).map(|a| a.0.clone()).collect();
            if marked.is_empty() { app.mark_for_github(all, 2) } else { app.look_before_github(marked, i.data == "private") }
        });
        if let Some(p) = &mut self.palette {
            p.sel = sel;
        }
    }

    /// Says what would be uploaded, and does it when the user agrees.
    pub fn look_before_github(&mut self, paths: Vec<PathBuf>, private: bool) {
        if self.git_is_locked() {
            return;
        }
        (self.git_task, self.git_locked) = (Some("GitHub".into()), true);
        self.redraw();
        bg::run(
            move || {
                let signed_in = github::signed_in();
                let mut plans: Vec<_> = paths.into_iter().map(|p| (file_name(&p), plan(p))).collect();
                let names: Vec<String> = plans.iter().filter_map(|p| p.1.as_ref().ok()).map(|p| p.name.clone()).collect();
                if signed_in && !names.is_empty() {
                    match github::own(&names) {
                        Ok(l) => plans.iter_mut().filter_map(|p| p.1.as_mut().ok()).zip(l).for_each(|(p, o)| p.there = o),
                        // Without knowing what is there, nothing goes there.
                        Err(e) => plans.iter_mut().for_each(|p| p.1 = Err(format!("GitHub did not answer. {e}"))),
                    }
                }
                (signed_in, plans)
            },
            move |app, (signed_in, plans)| {
                (app.git_task, app.git_locked) = (None, false);
                app.redraw();
                if !signed_in {
                    app.note("Sign in to GitHub first, then try again");
                    return app.github_sign_in();
                }
                let mut good = vec![];
                for (name, p) in plans {
                    match p {
                        Ok(p) => good.push(p),
                        Err(e) => app.note(&format!("{name}: {e}")),
                    }
                }
                if good.is_empty() {
                    return;
                }
                let mut text: Vec<String> = good.iter().map(|p| {
                    let mut t = format!("• {}: {} files, {}", p.name, p.files, megabytes(p.size));
                    if let Some(o) = &p.there {
                        t += &match o.commits {
                            0 => format!("\n   Goes into your empty repository {}, which stays {}", o.name, word(o.private)),
                            n => format!("\n   Goes into your repository {}, which stays {}. It has {n} commit{} already: they are kept, files that are only there come here, and where both have a file, yours counts", o.name, word(o.private), if n == 1 { "" } else { "s" }),
                        };
                    }
                    if !p.out.is_empty() {
                        t += &format!("\n   Stays here (goes into .gitignore): {}", some(&p.out));
                    }
                    if !p.bad.is_empty() {
                        t += &format!("\n   Look at these, they are in its commits: {}", some(&p.bad));
                    }
                    t
                }).collect();
                if good.iter().any(|p| p.fresh) {
                    text.push("Those without any commit yet get their first one now.".into());
                }
                if good.iter().any(|p| !p.fresh) {
                    text.push("Of those with commits, only what is committed is uploaded.".into());
                }
                let one = good.len() == 1;
                let taken = good.iter().filter(|p| p.there.is_some()).count();
                let q = match &good[..] {
                    [p] if taken == 1 => format!("You have a repository {} on GitHub already. Put this project into it?", p.name),
                    [p] => format!("Put {} on GitHub? It will be {}.", p.name, word(private)),
                    _ if taken == 0 => format!("Put {} projects on GitHub? They will be {}.", good.len(), word(private)),
                    _ => format!("Put {} projects on GitHub? {taken} go into repositories you have already, new ones will be {}.", good.len(), word(private)),
                };
                if one && taken == 1 {
                    text.push("No: make a new repository with another name.".into());
                }
                match win::ask(app.hwnd, &q, &text.join("\n"), one && taken == 1) {
                    Some(true) => app.upload(good, private),
                    Some(false) if one && taken == 1 => app.name_for_github(good.remove(0), private),
                    _ => {}
                }
            },
        );
    }

    fn name_for_github(&mut self, p: Plan, private: bool) {
        self.note(&format!("Type another name for {} at the top", p.name));
        self.ask_text("Name on GitHub", &format!("{}-2", p.name), move |app, name| {
            if !name.trim().is_empty() {
                app.upload(vec![Plan { name: repo_name(name.trim()), there: None, ..p.clone() }], private);
            }
        });
    }

    /// Pushes a branch the server does not know from here yet. If it has commits of its own, both are joined when the user agrees.
    pub fn publish_to(&mut self, root: PathBuf, remote: String) {
        if self.git_is_locked() {
            return;
        }
        (self.git_task, self.git_locked) = (Some("Publish".into()), true);
        self.redraw();
        let (d, r) = (root.clone(), remote.clone());
        bg::run(
            move || {
                let Err(e) = git::git(&d, &["push", "-u", &r, "HEAD"]) else { return Ok(None) };
                // Refused, and not for another reason than commits that are not here?
                match git::branch(&d).and_then(|b| Ok((git::ahead(&d, &r, &b)?, b))) {
                    Ok((a, b)) if a.commits > 0 => Ok(Some((a, b))),
                    _ => Err(e),
                }
            },
            move |app, r| {
                (app.git_task, app.git_locked) = (None, false);
                match r {
                    Ok(None) => {}
                    Err(e) => app.note(&format!("Publish: {e}")),
                    Ok(Some((a, b))) => {
                        let mut t = vec!["They are kept. Nothing on the server is overwritten.".to_string()];
                        if !a.files.is_empty() {
                            t.push(format!("Files that come here: {}", some(&a.files)));
                        }
                        if a.unrelated {
                            t.push("Where both have a file, yours counts.".into());
                        }
                        let q = format!("The server has {} commit{} that {} not here. Join them with yours and publish?", a.commits, if a.commits == 1 { "" } else { "s" }, if a.commits == 1 { "is" } else { "are" });
                        if win::ask(app.hwnd, &q, &t.join("\n"), false) == Some(true) {
                            app.join_server(root.clone(), remote.clone(), b);
                        }
                    }
                }
                app.git_refresh();
                app.redraw();
            },
        );
    }

    fn join_server(&mut self, root: PathBuf, remote: String, branch: String) {
        if self.git_is_locked() {
            return;
        }
        self.save_all(false);
        (self.git_task, self.git_locked) = (Some("Publish".into()), true);
        bg::run(
            move || git::join(&root, &remote, &branch),
            |app, r| {
                (app.git_task, app.git_locked) = (None, false);
                app.note(&r.map_or_else(|e| format!("Publish: {e}"), |_| "Published, together with what was on the server".into()));
                app.reload_from_disk();
                app.refresh_tree();
                app.git_refresh();
                app.redraw();
            },
        );
    }

    fn upload(&mut self, plans: Vec<Plan>, private: bool) {
        if self.git_is_locked() {
            return;
        }
        (self.git_task, self.git_locked) = (Some("Uploading to GitHub".into()), true);
        self.redraw();
        bg::run(
            move || plans.into_iter().map(|p| (put(&p, private), p)).collect::<Vec<_>>(),
            move |app, done| {
                (app.git_task, app.git_locked) = (None, false);
                let mut there = vec![];
                for (r, p) in done {
                    match r {
                        Ok(n) => {
                            app.manager.private.insert(n.clone(), p.there.as_ref().map_or(private, |o| o.private));
                            there.push(p.name);
                        }
                        Err(e) => app.note(&format!("{}: {e}", p.name)),
                    }
                }
                if !there.is_empty() {
                    app.note(&format!("On GitHub now: {}", there.join(", ")));
                }
                app.save_projects();
                app.load_projects();
                app.git_refresh();
                app.refresh_tree();
                app.redraw();
            },
        );
    }

    /// Makes a public repository private, or the other way round.
    pub fn flip_visibility(&mut self, name: String) {
        let Some(private) = self.manager.private.get(&name).map(|p| !p) else { return };
        let detail = if private { "Only you and those you invited will see it. Its stars and watchers are lost, and its GitHub Pages may go offline." } else { "Everybody will see its files, and every earlier version of them too." };
        if win::ask(self.hwnd, &format!("Make {name} {}?", word(private)), detail, false) != Some(true) {
            return;
        }
        let q = name.clone();
        bg::run(
            move || github::gh(&["api", "-X", "PATCH", &format!("repos/{q}"), "-F", &format!("private={private}"), "--jq", ".private"]),
            move |app, r| {
                match r {
                    Ok(now) => {
                        let now = now.trim() == "true";
                        app.manager.private.insert(name.clone(), now);
                        app.save_projects();
                        app.note(&format!("{name} is {} now", word(now)));
                    }
                    Err(e) if e.contains("404") || e.contains("403") => app.note(&format!("{name} was not changed. Only its owner can do that")),
                    Err(e) => app.note(&format!("{name} was not changed: {e}")),
                }
                app.redraw();
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for (a, b) in [("Audio Studio", "Audio-Studio"), ("abstract-studio", "abstract-studio"), ("My  App (2).x", "My-App-2-.x"), ("ảnh", "nh"), ("...", "project")] {
            assert_eq!(repo_name(a), b);
        }
        for s in [".env", "a/.env.local", "x/Server.PEM", "id_rsa", "credentials.json"] {
            assert!(is_secret(s), "{s}");
        }
        for s in [".env.example", "environment.rs", "keys.rs", "id_rsa.pub"] {
            assert!(!is_secret(s), "{s}");
        }
        assert_eq!(ignore_line("a b/[x].txt"), "/a\\ b/\\[x].txt");
    }

    #[test]
    fn plans() {
        let d = std::env::temp_dir().join(format!("cs publish {}", std::process::id()));
        std::fs::create_dir_all(d.join("target")).unwrap();
        for f in ["Cargo.toml", "target/x.o", "main.rs", ".env", "two words [1].key"] {
            std::fs::write(d.join(f), "text").unwrap();
        }
        std::fs::File::create(d.join("model.bin")).unwrap().set_len(MOST + 1).unwrap();
        let p = plan(d.clone()).unwrap();
        assert!(p.fresh && !d.join(".git").exists() && !d.join(".gitignore").exists());
        assert_eq!((p.files, p.size, p.out.len()), (2, 8, 3), "{:?}", p.out);
        // What it says is what Git then takes.
        std::fs::write(d.join(".gitignore"), p.ignore.join("\n")).unwrap();
        git::git(&d, &["init", "-q"]).unwrap();
        assert_eq!(git::git(&d, &["ls-files", "-o", "--exclude-standard"]).unwrap(), ".gitignore\nCargo.toml\nmain.rs\n");
        std::fs::remove_dir_all(d).unwrap();
    }
}
