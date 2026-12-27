//! The user's repositories on GitHub, through GitHub's own program `gh`, which also keeps the login.

use crate::{app::*, bg, win};
use std::{collections::HashMap, path::PathBuf};

pub const SIGN_IN: &str = "GitHub Sign In";

struct Remote {
    name: String,
    private: bool,
    about: String,
    pushed: String,
}

enum Answer {
    SignedOut,
    Failed(String),
    List(String, Vec<Remote>),
}

pub fn gh(args: &[&str]) -> Result<String, String> {
    let mut c = bg::command(&bg::which("gh").ok_or("gh was not found")?);
    c.args(args).env("GH_PROMPT_DISABLED", "1");
    bg::output(c, None).map(|o| String::from_utf8_lossy(&o).into_owned())
}

pub fn signed_in() -> bool {
    gh(&["auth", "token", "--hostname", "github.com"]).is_ok()
}

fn parse(text: &str) -> Vec<Remote> {
    let one = |l: &str| {
        let p: Vec<&str> = l.split('\t').collect();
        let [name, private, pushed, about] = p[..] else { return None };
        Some(Remote { name: name.into(), private: private == "true", pushed: pushed.chars().take(10).collect(), about: about.into() })
    };
    text.lines().filter_map(one).collect()
}

fn ask_github() -> Answer {
    if !signed_in() {
        return Answer::SignedOut;
    }
    // Own ones, those one works on with others, and those of organizations.
    let user = std::thread::spawn(|| gh(&["api", "user", "--jq", ".login"]));
    let list = gh(&["api", "--paginate", "user/repos?per_page=100&sort=pushed", "--jq", ".[] | [.full_name, .private, .pushed_at, .description // \"\"] | @tsv"]);
    match (list, user.join()) {
        (Ok(l), Ok(Ok(u))) => Answer::List(u.trim().into(), parse(&l)),
        (Err(e), _) | (_, Ok(Err(e))) => Answer::Failed(e),
        _ => Answer::Failed("no answer".into()),
    }
}

/// One question about many repositories. Their names must be checked before, as they become part of it.
fn question(names: &[String]) -> String {
    let one = |(i, n): (usize, &String)| n.split_once('/').map(|(o, n)| format!("a{i}:repository(owner:\"{o}\",name:\"{n}\"){{isPrivate}}"));
    format!("query={{{}}}", names.iter().enumerate().filter_map(one).collect::<Vec<_>>().join(" "))
}

/// Which of these repositories (`owner/name`, in small letters) are private. Those the account can't see are left out.
/// This is a single request for up to 100 of them.
pub fn visibility(names: &[String]) -> Result<HashMap<String, bool>, String> {
    let mut known = HashMap::new();
    for names in names.chunks(100) {
        let mut c = bg::command(&bg::which("gh").ok_or("gh was not found")?);
        c.args(["api", "graphql", "-f", &question(names)]).env("GH_PROMPT_DISABLED", "1").stdin(std::process::Stdio::null());
        // `gh` calls it a failure when a single one was not found, but the answer has the others.
        let out = c.output().map_err(|e| e.to_string())?;
        let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
        let Some(data) = v["data"].as_object() else { return Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) };
        known.extend(names.iter().enumerate().filter_map(|(i, n)| Some((n.clone(), data.get(&format!("a{i}"))?["isPrivate"].as_bool()?))));
    }
    Ok(known)
}

/// A repository of the user's own account.
#[derive(Clone, Debug, PartialEq)]
pub struct Own {
    /// `owner/name` as GitHub writes it.
    pub name: String,
    pub private: bool,
    pub commits: u64,
}

fn own_question(names: &[String]) -> String {
    let one = |(i, n): (usize, &String)| format!("a{i}:repository(name:\"{n}\",followRenames:false){{nameWithOwner isPrivate defaultBranchRef{{target{{... on Commit{{history{{totalCount}}}}}}}}}}");
    format!("query={{viewer{{login {}}}}}", names.iter().enumerate().map(one).collect::<Vec<_>>().join(" "))
}

fn own_answer(text: &[u8], n: usize) -> Option<Vec<Option<Own>>> {
    let v: serde_json::Value = serde_json::from_slice(text).ok()?;
    let data = v["data"]["viewer"].as_object()?;
    let one = |i| {
        let r = data.get(&format!("a{i}"))?;
        Some(Own { name: r["nameWithOwner"].as_str()?.into(), private: r["isPrivate"].as_bool()?, commits: r["defaultBranchRef"]["target"]["history"]["totalCount"].as_u64().unwrap_or(0) })
    };
    Some((0..n).map(one).collect())
}

/// Which of these names the user's account has already. Names must be checked before, as in `question`.
pub fn own(names: &[String]) -> Result<Vec<Option<Own>>, String> {
    let mut c = bg::command(&bg::which("gh").ok_or("gh was not found")?);
    c.args(["api", "graphql", "-f", &own_question(names)]).env("GH_PROMPT_DISABLED", "1").stdin(std::process::Stdio::null());
    // As above: a name that is not there counts as a failure.
    let out = c.output().map_err(|e| e.to_string())?;
    own_answer(&out.stdout, names.len()).ok_or_else(|| String::from_utf8_lossy(&out.stderr).trim().to_string())
}

impl App {
    /// Offers the repositories of the user's account, or any address.
    pub fn clone_repository(&mut self) {
        if bg::which("gh").is_none() {
            self.note("With GitHub's program gh (cli.github.com), your repositories are listed here");
            return self.clone_address();
        }
        self.git_task = Some("GitHub".into());
        self.redraw();
        bg::run(ask_github, |app, a| {
            app.git_task = None;
            let address = Item::new("From an Address…", "https://… or git@…", 0xeb01).data("address");
            let (hint, items) = match a {
                Answer::SignedOut => ("Clone a repository", vec![Item::new("Sign In to GitHub…", "to choose from your repositories", 0xea84).data("login"), address]),
                Answer::Failed(e) => {
                    app.note(&format!("GitHub: {e}"));
                    ("Clone a repository", vec![address, Item::new("Sign In to GitHub Again…", "", 0xea84).data("login")])
                }
                Answer::List(user, list) => {
                    let mut items: Vec<Item> = vec![address];
                    // One's own first, each half by the last push.
                    let own = format!("{user}/");
                    let (mine, others): (Vec<_>, Vec<_>) = list.into_iter().partition(|r| r.name.starts_with(&own));
                    items.extend(mine.into_iter().chain(others).map(|r| {
                        let detail = format!("{}{}{}", r.pushed, if r.about.is_empty() { "" } else { " · " }, r.about);
                        // One's own need no owner in front.
                        let label = r.name.strip_prefix(&own).unwrap_or(&r.name).to_string();
                        Item::new(label, detail, if r.private { 0xea75 } else { 0xea62 }).data(format!("repo:{}", r.name))
                    }));
                    items.push(Item::new("Use Another GitHub Account…", format!("signed in as {user}"), 0xea84).data("login"));
                    ("Clone a repository from GitHub", items)
                }
            };
            app.pick(hint, items, |app, i| match i.data.strip_prefix("repo:") {
                Some(name) => app.clone_into(name.to_string(), true),
                None if i.data == "login" => app.github_sign_in(),
                None => app.clone_address(),
            });
            app.redraw();
        });
    }

    /// `gh` shows a code and opens GitHub's page in the browser. Nothing of it passes through here.
    pub fn github_sign_in(&mut self) {
        let Some(gh) = bg::which("gh") else { return self.note("Install GitHub's program gh first: cli.github.com") };
        let dir = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_default();
        self.run_task(SIGN_IN, &format!("\"{gh}\" auth login --hostname github.com --git-protocol https --web"), dir);
    }

    fn clone_address(&mut self) {
        self.ask_text("Address of the repository to clone", "", |app, url| {
            if !url.trim().is_empty() {
                app.clone_into(url.trim().to_string(), false);
            }
        });
    }

    fn clone_into(&mut self, from: String, github: bool) {
        let Some(dir) = win::folder_dialog(self.hwnd, "Clone into") else { return };
        let name = from.trim_end_matches('/').rsplit(['/', ':']).next().unwrap_or("repo").trim_end_matches(".git").to_string();
        let to = dir.join(&name);
        if std::fs::read_dir(&to).is_ok_and(|mut d| d.next().is_some()) {
            return self.note(&format!("{} is already there and not empty", bg::show(&to)));
        }
        self.git_task = Some(format!("Cloning {name}"));
        self.redraw();
        bg::run(
            move || {
                if github { gh(&["repo", "clone", &from, &bg::show(&to)]).map(|_| to) } else { crate::git::git(&dir, &["clone", "--", &from, &name]).map(|_| to) }
            },
            |app, r| {
                app.git_task = None;
                match r {
                    Ok(d) => app.open_folder(vec![d], None),
                    Err(e) => app.note(&format!("Clone: {e}")),
                }
                app.redraw();
            },
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn lists() {
        let l = super::parse("a/b\ttrue\t2026-01-02T03:04:05Z\tText\na/c\tfalse\t2025-01-02T03:04:05Z\t\nbroken\n");
        assert_eq!(l.len(), 2);
        assert!(l[0].private && !l[1].private);
        assert_eq!((l[0].name.as_str(), l[0].pushed.as_str(), l[1].about.as_str()), ("a/b", "2026-01-02", ""));
    }

    #[test]
    fn own_ones() {
        let t = br#"{"data":{"viewer":{"login":"o","a0":{"nameWithOwner":"o/A","isPrivate":true,"defaultBranchRef":{"target":{"history":{"totalCount":3}}}},"a1":null,"a2":{"nameWithOwner":"o/E","isPrivate":false,"defaultBranchRef":null}}},"errors":[{"type":"NOT_FOUND"}]}"#;
        let own = |name: &str, private, commits| Some(super::Own { name: name.into(), private, commits });
        assert_eq!(super::own_answer(t, 3), Some(vec![own("o/A", true, 3), None, own("o/E", false, 0)]));
        assert_eq!(super::own_answer(b"", 1), None);
    }

    #[test]
    fn one_question() {
        let q = super::question(&["o/n".into(), "p/m.x".into()]);
        assert_eq!(q, "query={a0:repository(owner:\"o\",name:\"n\"){isPrivate} a1:repository(owner:\"p\",name:\"m.x\"){isPrivate}}");
    }
}
