//! Source control through the `git` program, so its settings, hooks and logins all work.

use crate::bg;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
    Conflict,
}

impl Kind {
    pub fn letter(self) -> &'static str {
        match self {
            Kind::Modified => "M",
            Kind::Added => "A",
            Kind::Deleted => "D",
            Kind::Renamed => "R",
            Kind::Untracked => "U",
            Kind::Conflict => "!",
        }
    }
    pub fn color(self) -> &'static str {
        match self {
            Kind::Modified => "gitDecoration.modifiedResourceForeground",
            Kind::Added | Kind::Renamed => "gitDecoration.addedResourceForeground",
            Kind::Deleted => "gitDecoration.deletedResourceForeground",
            Kind::Untracked => "gitDecoration.untrackedResourceForeground",
            Kind::Conflict => "gitDecoration.conflictingResourceForeground",
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Change {
    /// Relative to the repository, with forward slashes.
    pub path: String,
    pub kind: Kind,
    /// The name before a rename.
    pub from: Option<String>,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Repo {
    pub root: PathBuf,
    pub branch: String,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub conflicts: Vec<Change>,
    pub staged: Vec<Change>,
    pub changes: Vec<Change>,
    /// Files and folders that `.gitignore` leaves out. Folders end with a slash.
    pub ignored: Vec<String>,
    /// Files in commits that were not pushed yet.
    pub unpushed: Vec<String>,
    pub merging: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Commit {
    /// Shortened, for people.
    pub hash: String,
    pub id: String,
    pub parents: Vec<String>,
    pub author: String,
    pub when: String,
    pub refs: String,
    pub subject: String,
    /// Seconds since 1970.
    pub time: i64,
}

/// How the list of changes is divided.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Grouping {
    None,
    Folder,
    Kind,
}

/// Names of the groups and the places of their changes in the list.
pub fn groups(list: &[Change], by: Grouping) -> Vec<(String, Vec<usize>)> {
    let mut out: Vec<(u8, String, Vec<usize>)> = vec![];
    for (i, c) in list.iter().enumerate() {
        let (order, name) = match by {
            Grouping::None => (0, String::new()),
            Grouping::Folder => (0, c.path.trim_end_matches('/').rsplit_once('/').map_or("(top folder)", |p| p.0).to_string()),
            Grouping::Kind => match c.kind {
                Kind::Added | Kind::Untracked => (0, "Added".into()),
                Kind::Modified => (1, "Modified".into()),
                Kind::Renamed => (2, "Renamed".into()),
                Kind::Deleted => (3, "Deleted".into()),
                Kind::Conflict => (4, "Conflicts".into()),
            },
        };
        match out.iter_mut().find(|g| g.1 == name) {
            Some(g) => g.2.push(i),
            None => out.push((order, name, vec![i])),
        }
    }
    out.sort();
    out.into_iter().map(|g| (g.1, g.2)).collect()
}

pub fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    git_input(dir, args, None)
}

pub fn git_input(dir: &Path, args: &[&str], input: Option<&[u8]>) -> Result<String, String> {
    let mut c = bg::command("git");
    // Without the optional lock, a background look never gets in the way of a command the user runs.
    // Git's own file monitor would leave a process behind for every repository.
    c.current_dir(dir).args(["-c", "core.fsmonitor=false"]).args(args).env("GIT_OPTIONAL_LOCKS", "0").env("GIT_TERMINAL_PROMPT", "0").env("GIT_EDITOR", "true");
    bg::output(c, input).map(|o| String::from_utf8_lossy(&o).into_owned())
}

/// The repositories of a folder: the one it is in, or those directly below it.
pub fn find(folder: &Path) -> Vec<PathBuf> {
    if let Some(root) = folder.ancestors().find(|a| a.join(".git").exists()) {
        return vec![root.into()];
    }
    let below = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    let mut all: Vec<PathBuf> = below.filter(|p| p.join(".git").exists()).take(12).collect();
    all.sort();
    all
}

pub fn status(root: &Path) -> Result<Repo, String> {
    let text = git(root, &["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=all", "--ignored=matching"])?;
    let mut r = parse_status(&text);
    if r.ahead > 0 && r.upstream.is_some() {
        let names = git(root, &["diff", "--name-only", "-z", "@{upstream}...HEAD"]).unwrap_or_default();
        r.unpushed = names.split('\0').filter(|n| !n.is_empty()).map(Into::into).collect();
    }
    r.root = root.into();
    r.merging = root.join(".git/MERGE_HEAD").exists();
    Ok(r)
}

fn parse_status(text: &str) -> Repo {
    let mut r = Repo::default();
    let mut parts = text.split('\0');
    while let Some(p) = parts.next() {
        let kind = |c: u8| match c {
            b'A' => Kind::Added,
            b'D' => Kind::Deleted,
            b'R' | b'C' => Kind::Renamed,
            _ => Kind::Modified,
        };
        if let Some(h) = p.strip_prefix("# branch.") {
            match h.split_once(' ') {
                Some(("head", b)) => r.branch = b.into(),
                Some(("upstream", u)) => r.upstream = Some(u.into()),
                Some(("ab", ab)) => {
                    let n: Vec<u32> = ab.split(' ').filter_map(|x| x[1..].parse().ok()).collect();
                    if let [a, b] = n[..] {
                        (r.ahead, r.behind) = (a, b);
                    }
                }
                _ => {}
            }
        } else if p.starts_with("1 ") || p.starts_with("2 ") {
            let renamed = p.starts_with("2 ");
            let xy = p.as_bytes()[2..4].to_vec();
            let path = p.splitn(if renamed { 10 } else { 9 }, ' ').last().unwrap_or("").to_string();
            let from = if renamed { parts.next().map(Into::into) } else { None };
            if xy[0] != b'.' {
                r.staged.push(Change { path: path.clone(), kind: kind(xy[0]), from: from.clone() });
            }
            if xy[1] != b'.' {
                r.changes.push(Change { path, kind: kind(xy[1]), from: None });
            }
        } else if p.starts_with("u ") {
            r.conflicts.push(Change { path: p.splitn(11, ' ').last().unwrap_or("").into(), kind: Kind::Conflict, from: None });
        } else if let Some(path) = p.strip_prefix("? ") {
            r.changes.push(Change { path: path.into(), kind: Kind::Untracked, from: None });
        } else if let Some(path) = p.strip_prefix("! ") {
            r.ignored.push(path.into());
        }
    }
    r
}

/// Local and remote branches, the newest first.
pub fn branches(root: &Path) -> Vec<(String, bool, String)> {
    let f = "--format=%(refname)%09%(committerdate:relative)";
    let text = git(root, &["for-each-ref", "--sort=-committerdate", f, "refs/heads", "refs/remotes"]).unwrap_or_default();
    let one = |l: &str| {
        let (name, when) = l.split_once('\t')?;
        let remote = name.starts_with("refs/remotes/");
        let short = name.trim_start_matches("refs/heads/").trim_start_matches("refs/remotes/");
        (!short.ends_with("/HEAD")).then(|| (short.to_string(), remote, when.to_string()))
    };
    text.lines().filter_map(one).collect()
}

const FORMAT: &str = "%h%x1f%an%x1f%ar%x1f%D%x1f%at%x1f%H%x1f%P%x1f%s";

/// The commits of the current branch, or with `all` those of every branch, also of the ones on the server.
pub fn log(root: &Path, path: Option<&str>, all: bool) -> Vec<Commit> {
    let format = format!("--format={FORMAT}");
    let mut args = vec!["log", "-n", "600", "--topo-order", &format];
    if all {
        args.extend(["--branches", "--remotes", "--tags", "HEAD"]);
    }
    if let Some(p) = path {
        args.extend(["--follow", "--", p]);
    }
    git(root, &args).unwrap_or_default().lines().filter_map(commit).collect()
}

fn commit(l: &str) -> Option<Commit> {
    let p: Vec<&str> = l.splitn(8, '\x1f').collect();
    let [hash, author, when, refs, time, id, parents, subject] = p[..] else { return None };
    Some(Commit { id: id.into(), parents: parents.split(' ').filter(|p| !p.is_empty()).map(Into::into).collect(), hash: hash.into(), author: author.into(), when: when.into(), refs: refs.into(), subject: subject.into(), time: time.parse().unwrap_or(0) })
}

/// The commits of one file, with the name it had in each.
pub fn file_log(root: &Path, path: &str) -> Vec<(Commit, String)> {
    let args = ["-c", "core.quotepath=false", "log", "-n", "100", "--follow", "--name-only", &format!("--format=%x1e{FORMAT}"), "--", path];
    let text = git(root, &args).unwrap_or_default();
    let one = |r: &str| {
        let (head, names) = r.split_once('\n').unwrap_or((r, ""));
        let name = names.lines().find(|l| !l.is_empty()).unwrap_or(path);
        Some((commit(head)?, name.to_string()))
    };
    text.split('\x1e').filter_map(one).collect()
}

/// One row of the picture of the branches: a commit, and the lines that pass it. Lines are (column, colour).
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Lanes {
    pub at: usize,
    pub color: usize,
    /// Lines that go by without touching the commit.
    pub pass: Vec<(usize, usize)>,
    /// Lines from above that end here.
    pub ups: Vec<(usize, usize)>,
    /// Lines that leave downwards, to the parents.
    pub downs: Vec<(usize, usize)>,
    pub width: usize,
}

/// Lays out the branches. Each line keeps its column until its commit comes.
pub fn lanes(log: &[Commit]) -> Vec<Lanes> {
    // The commit each column waits for.
    let mut open: Vec<Option<(&str, usize)>> = vec![];
    let mut colors = 0;
    let mut color = || {
        colors += 1;
        colors - 1
    };
    let free = |open: &mut Vec<Option<(&str, usize)>>| {
        open.iter().position(Option::is_none).unwrap_or_else(|| {
            open.push(None);
            open.len() - 1
        })
    };
    let mut out = vec![];
    for c in log {
        let mut row = Lanes::default();
        for (i, o) in open.iter().enumerate() {
            if let Some((want, k)) = o {
                if *want == c.id { row.ups.push((i, *k)) } else { row.pass.push((i, *k)) }
            }
        }
        (row.at, row.color) = match row.ups.first() {
            Some(u) => *u,
            None => (free(&mut open), color()),
        };
        for (i, _) in &row.ups {
            open[*i] = None;
        }
        for (n, p) in c.parents.iter().enumerate() {
            if n == 0 {
                open[row.at] = Some((p, row.color));
                row.downs.push((row.at, row.color));
            } else if let Some(i) = open.iter().position(|o| o.is_some_and(|o| o.0 == p)) {
                row.downs.push((i, open[i].map_or(0, |o| o.1)));
            } else {
                let (i, k) = (free(&mut open), color());
                open[i] = Some((p, k));
                row.downs.push((i, k));
            }
        }
        while open.last().is_some_and(Option::is_none) {
            open.pop();
        }
        row.width = 1 + row.pass.iter().chain(&row.ups).chain(&row.downs).map(|l| l.0).max().unwrap_or(0).max(row.at);
        out.push(row);
    }
    out
}

/// Asks the servers what is new, without any window that wants a login.
pub fn fetch_quietly(root: &Path) -> bool {
    if git(root, &["remote"]).unwrap_or_default().trim().is_empty() {
        return false;
    }
    let mut c = bg::command("git");
    c.current_dir(root).args(["-c", "core.fsmonitor=false", "fetch", "--all", "--quiet"]).env("GIT_TERMINAL_PROMPT", "0").env("GCM_INTERACTIVE", "never");
    bg::output(c, None).is_ok()
}

/// Files a commit changed.
pub fn commit_files(root: &Path, hash: &str) -> Vec<Change> {
    let text = git(root, &["diff-tree", "-r", "--root", "--no-commit-id", "--name-status", "-z", "-m", "--first-parent", hash]).unwrap_or_default();
    let mut parts = text.split('\0');
    let mut out = vec![];
    while let (Some(k), Some(p)) = (parts.next(), parts.next()) {
        let kind = match k.as_bytes().first() {
            Some(b'A') => Kind::Added,
            Some(b'D') => Kind::Deleted,
            Some(_) => Kind::Modified,
            None => break,
        };
        out.push(Change { path: p.into(), kind, from: None });
    }
    out
}

/// A file as it is in a commit, or in the index when `rev` is empty.
pub fn show(root: &Path, rev: &str, path: &str) -> Option<String> {
    let mut c = bg::command("git");
    c.current_dir(root).args(["show", &format!("{rev}:{path}")]);
    bg::output(c, None).ok().map(|b| crate::doc::decode(&b).0)
}

/// A file as it is in a commit, byte by byte. None when the commit does not have it.
pub fn bytes(root: &Path, rev: &str, path: &str) -> Option<Vec<u8>> {
    let mut c = bg::command("git");
    c.current_dir(root).args(["show", &format!("{rev}:{path}")]);
    bg::output(c, None).ok()
}

/// The three parts of a merge conflict, as line numbers of the markers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Conflict {
    pub start: usize,
    /// Where `|||||||` begins the common ancestor, if it is there.
    pub base: Option<usize>,
    pub middle: usize,
    pub end: usize,
}

pub fn conflicts(text: &ropey::Rope) -> Vec<Conflict> {
    let mut out = vec![];
    let (mut start, mut base, mut middle) = (None, None, None);
    for (i, l) in text.lines().enumerate() {
        let is = |m: &str| l.len_bytes() >= 7 && l.chars().zip(m.chars()).all(|(a, b)| a == b);
        if is("<<<<<<<") {
            (start, base, middle) = (Some(i), None, None);
        } else if start.is_some() && is("|||||||") {
            base = Some(i);
        } else if start.is_some() && middle.is_none() && is("=======") {
            middle = Some(i);
        } else if is(">>>>>>>")
            && let (Some(s), Some(m)) = (start.take(), middle)
        {
            out.push(Conflict { start: s, base, middle: m, end: i });
        }
    }
    out
}

/// What a branch on the server has that is not here.
pub struct Ahead {
    pub commits: usize,
    /// Files that are only there.
    pub files: Vec<String>,
    /// Both sides began on their own, as when the repository was made on the server's page.
    pub unrelated: bool,
}

fn there(remote: &str, branch: &str) -> String {
    format!("refs/remotes/{remote}/{branch}")
}

pub fn branch(root: &Path) -> Result<String, String> {
    Ok(git(root, &["symbolic-ref", "--short", "HEAD"])?.trim().into())
}

/// Asks the server first.
pub fn ahead(root: &Path, remote: &str, branch: &str) -> Result<Ahead, String> {
    git(root, &["fetch", "-q", remote])?;
    let at = there(remote, branch);
    let names = |r: &str| git(root, &["ls-tree", "-r", "-z", "--name-only", r]).map(|t| t.split('\0').filter(|n| !n.is_empty()).map(String::from).collect::<Vec<_>>());
    let own: std::collections::HashSet<String> = names("HEAD")?.into_iter().collect();
    Ok(Ahead {
        commits: git(root, &["rev-list", "--count", &format!("HEAD..{at}")])?.trim().parse().unwrap_or(0),
        files: names(&at)?.into_iter().filter(|n| !own.contains(n)).collect(),
        unrelated: git(root, &["merge-base", "HEAD", &at]).is_err(),
    })
}

/// Brings the commits of a branch on the server and those here together, and pushes. Nothing is overwritten there.
/// When both sides began on their own, the files here win where both have one; the others stay in the history.
pub fn join(root: &Path, remote: &str, branch: &str) -> Result<(), String> {
    let at = there(remote, branch);
    if git(root, &["merge-base", "--is-ancestor", &at, "HEAD"]).is_err() {
        let mut args = vec!["merge", "--no-edit"];
        if git(root, &["merge-base", "HEAD", &at]).is_err() {
            args.extend(["--allow-unrelated-histories", "-X", "ours"]);
        }
        args.push(&at);
        if let Err(e) = git(root, &args) {
            let conflict = git(root, &["rev-parse", "--verify", "-q", "MERGE_HEAD"]).is_ok();
            return Err(if conflict { "both sides changed the same lines. Resolve the conflicts in Source Control, finish the merge and publish again".into() } else { e });
        }
    }
    git(root, &["push", "-u", remote, &format!("HEAD:refs/heads/{branch}")]).map(|_| ())
}

/// Links a project without remotes to a repository that is on the server already, and uploads its commits there.
pub fn link(root: &Path, url: &str) -> Result<(), String> {
    git(root, &["remote", "add", "origin", "--", url])?;
    let head = git(root, &["ls-remote", "--symref", "origin", "HEAD"])?;
    let Some(main) = head.lines().find_map(|l| l.strip_prefix("ref: refs/heads/")?.strip_suffix("\tHEAD")) else {
        // Nothing is in it yet.
        return git(root, &["push", "-u", "origin", "HEAD"]).map(|_| ());
    };
    // The main branch has one name on both sides.
    if branch(root)? != main {
        git(root, &["branch", "-m", main])?;
    }
    git(root, &["fetch", "-q", "origin"])?;
    join(root, "origin", main)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_lines() {
        let r = parse_status("# branch.oid abc\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +2 -1\01 MM N... 100644 100644 100644 a b src/a b.rs\02 R. N... 100644 100644 100644 a b R100 new.rs\0old.rs\0u UU N... 1 2 3 4 a b c x.c\0? new file\0! target/\0");
        assert_eq!(r.ignored, ["target/"]);
        assert_eq!((r.branch.as_str(), r.ahead, r.behind), ("main", 2, 1));
        assert_eq!(r.staged.len(), 2);
        assert_eq!(r.staged[0].path, "src/a b.rs");
        assert_eq!(r.staged[1].from.as_deref(), Some("old.rs"));
        assert_eq!(r.conflicts[0].path, "x.c");
        assert_eq!(r.changes.iter().map(|c| c.kind).collect::<Vec<_>>(), [Kind::Modified, Kind::Untracked]);
    }

    #[test]
    fn grouping() {
        let c = |path: &str, kind| Change { path: path.into(), kind, from: None };
        let l = [c("b/x", Kind::Modified), c("a.txt", Kind::Untracked), c("b/y", Kind::Deleted), c("b/c/z", Kind::Added)];
        let names = |by| groups(&l, by).into_iter().map(|g| (g.0, g.1)).collect::<Vec<_>>();
        assert_eq!(names(Grouping::Folder), [("(top folder)".into(), vec![1]), ("b".into(), vec![0, 2]), ("b/c".to_string(), vec![3])]);
        assert_eq!(names(Grouping::Kind), [("Added".into(), vec![1, 3]), ("Modified".into(), vec![0]), ("Deleted".to_string(), vec![2])]);
        assert_eq!(names(Grouping::None).len(), 1);
    }

    #[test]
    fn branches_and_merges() {
        let c = |id: &str, parents: &[&str]| Commit { id: id.into(), parents: parents.iter().map(|p| p.to_string()).collect(), ..Default::default() };
        // m merges b into a; both come from r. x is a branch of its own from r.
        let l = lanes(&[c("m", &["a", "b"]), c("b", &["r"]), c("a", &["r"]), c("x", &["r"]), c("r", &[])]);
        assert_eq!((l[0].at, l[0].downs.clone()), (0, vec![(0, 0), (1, 1)]));
        assert_eq!((l[1].at, l[1].pass.clone()), (1, vec![(0, 0)]));
        assert_eq!((l[2].at, l[2].pass.clone()), (0, vec![(1, 1)]));
        assert_eq!((l[3].at, l[3].ups.len(), l[3].width), (2, 0, 3));
        assert_eq!((l[4].at, l[4].ups.len(), l[4].downs.len()), (0, 3, 0));
    }

    #[test]
    fn conflict_markers() {
        let t = ropey::Rope::from_str("a\n<<<<<<< HEAD\nb\n=======\nc\n>>>>>>> x\nd\n=======\n");
        assert_eq!(conflicts(&t), [Conflict { start: 1, base: None, middle: 3, end: 5 }]);
    }

    #[test]
    fn joins_what_is_on_the_server() {
        let d = std::env::temp_dir().join(format!("cs-join-{}", std::process::id()));
        let (bare, web, here) = (d.join("server.git"), d.join("web"), d.join("here"));
        for p in [&bare, &web, &here] {
            std::fs::create_dir_all(p).unwrap();
        }
        let url = bare.to_string_lossy().into_owned();
        let run = |at: &Path, args: &[&str]| git(at, args).unwrap();
        let commit = |at: &Path, files: &[(&str, &str)]| {
            files.iter().for_each(|f| std::fs::write(at.join(f.0), f.1).unwrap());
            run(at, &["add", "-A"]);
            run(at, &["-c", "user.name=t", "-c", "user.email=t@example.com", "commit", "-qm", "x"]);
        };
        // Like a repository made on GitHub's page, with a main branch of another name.
        run(&bare, &["init", "-q", "--bare", "-b", "master"]);
        run(&web, &["init", "-q", "-b", "master"]);
        commit(&web, &[("README.md", "# old\n"), ("LICENSE", "mit\n")]);
        run(&web, &["push", "-q", &url, "master"]);
        run(&here, &["init", "-q", "-b", "main"]);
        run(&here, &["config", "user.name", "t"]);
        run(&here, &["config", "user.email", "t@example.com"]);
        commit(&here, &[("README.md", "# mine\nold\n"), ("a.rs", "1\n")]);
        link(&here, &url).unwrap();
        assert_eq!(run(&bare, &["show", "master:README.md"]), "# mine\nold\n");
        assert_eq!(run(&bare, &["ls-tree", "--name-only", "master"]), "LICENSE\nREADME.md\na.rs\n");
        assert_eq!(run(&bare, &["rev-list", "--count", "master"]).trim(), "3");
        assert_eq!(branch(&here).unwrap(), "master");
        assert!(here.join("LICENSE").exists());
        // Somebody pushes meanwhile: other files are joined, the same lines are left to the user.
        run(&web, &["pull", "-q", &url, "master"]);
        commit(&web, &[("b.rs", "2\n")]);
        run(&web, &["push", "-q", &url, "master"]);
        commit(&here, &[("a.rs", "3\n")]);
        let a = ahead(&here, "origin", "master").unwrap();
        assert_eq!((a.commits, a.files, a.unrelated), (1, vec!["b.rs".to_string()], false));
        join(&here, "origin", "master").unwrap();
        run(&web, &["pull", "-q", &url, "master"]);
        commit(&web, &[("a.rs", "4\n")]);
        run(&web, &["push", "-q", &url, "master"]);
        commit(&here, &[("a.rs", "5\n")]);
        ahead(&here, "origin", "master").unwrap();
        assert!(join(&here, "origin", "master").unwrap_err().contains("conflicts"));
        assert_eq!(run(&bare, &["show", "master:a.rs"]), "4\n");
        // One that is still empty.
        let (new, two) = (d.join("new.git"), d.join("two"));
        std::fs::create_dir_all(&new).unwrap();
        std::fs::create_dir_all(&two).unwrap();
        run(&new, &["init", "-q", "--bare", "-b", "main"]);
        run(&two, &["init", "-q", "-b", "main"]);
        commit(&two, &[("x", "1")]);
        link(&two, &new.to_string_lossy()).unwrap();
        assert_eq!(run(&new, &["rev-list", "--count", "main"]).trim(), "1");
        std::fs::remove_dir_all(d).unwrap();
    }
}
