//! The project folders the device owner has added in the app (M10). A conversation can
//! work in any of them: the server names the folder with each call, and the device
//! accepts only folders on this list (and the connection's own root). The list lives
//! in the app; it is handed here whenever it changes.

use anyhow::{anyhow, Result};
use std::path::PathBuf;
use std::sync::Mutex;

static FOLDERS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Replace the list (paths as the app shows them; missing folders are skipped).
pub fn set(list: &[String]) {
    let canon: Vec<PathBuf> = list
        .iter()
        .filter_map(|p| std::fs::canonicalize(p.trim()).ok())
        .map(crate::plain_path)
        .collect();
    *FOLDERS.lock().unwrap_or_else(|e| e.into_inner()) = canon;
}

/// The folder `root` names, if the owner has added it; else an error saying so.
pub fn allowed(root: &str) -> Result<PathBuf> {
    let p = std::fs::canonicalize(root)
        .map(crate::plain_path)
        .map_err(|_| anyhow!("the folder {root} does not exist on this computer"))?;
    if FOLDERS.lock().unwrap_or_else(|e| e.into_inner()).contains(&p) {
        Ok(p)
    } else {
        Err(anyhow!("the folder {root} is not one of this computer's project folders (add it in the app)"))
    }
}

/// A path inside one of the owner's folders, for the app to show or open: `rel` is relative,
/// with no `..`, and after links are followed it is still inside the folder.
pub fn inside(root: &str, rel: &str) -> Result<PathBuf> {
    let base = allowed(root)?;
    let rel = std::path::Path::new(rel);
    if rel.components().any(|c| !matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir)) {
        return Err(anyhow!("not a path inside the folder"));
    }
    let p = std::fs::canonicalize(base.join(rel)).map(crate::plain_path).map_err(|e| anyhow!("{e}"))?;
    if !p.starts_with(&base) {
        return Err(anyhow!("not a path inside the folder"));
    }
    Ok(p)
}

/// Directories hidden from the panel's file tree (still listed by the agent's tools).
const HIDDEN: &[&str] = &[".git", "node_modules", "target", ".venv", "__pycache__", ".DS_Store"];
const LIST_MAX: usize = 1000;
/// Largest file the panel opens.
pub const VIEW_MAX: u64 = 512 * 1024;

/// One directory of a folder for the panel: `[{name, dir}]`, directories first.
pub fn list(root: &str, rel: &str) -> Result<Vec<(String, bool)>> {
    let dir = inside(root, rel)?;
    let mut out: Vec<(String, bool)> = std::fs::read_dir(&dir)?
        .filter_map(|e| e.ok())
        .map(|e| (e.file_name().to_string_lossy().to_string(), e.file_type().map(|t| t.is_dir()).unwrap_or(false)))
        .filter(|(n, _)| !HIDDEN.contains(&n.as_str()))
        .collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())));
    out.truncate(LIST_MAX);
    Ok(out)
}

/// Where a path the answer named is in the folder: itself when it exists there, else
/// every file deeper in the tree whose path ends with it (`room.json` finds
/// `Assets/Data/room.json`), vendored and build directories skipped, at most a few.
/// Empty: nowhere. `exact`: it names one file (a link's whole path, one on the screen already), and
/// only that one is it, however alike another is.
pub fn find(root: &str, rel: &str, exact: bool) -> Result<Vec<String>> {
    const SKIP: &[&str] = &[".git", "node_modules", "target", ".venv", "__pycache__", "Library", "obj", "bin", "dist", "build", "vendor"];
    const DEPTH: usize = 10;
    const VISIT_MAX: usize = 50_000;
    const HITS_MAX: usize = 5;
    let base = allowed(root)?;
    let rel = rel.trim().trim_start_matches("./").replace('\\', "/");
    let want: Vec<&str> = rel.split('/').filter(|c| !c.is_empty() && *c != ".").collect();
    if want.is_empty() || want.iter().any(|c| *c == "..") {
        return Err(anyhow!("not a path inside the folder"));
    }
    if base.join(&rel).is_file() {
        return Ok(vec![rel]);
    }
    if exact {
        return Ok(vec![]);
    }
    let mut hits = Vec::new();
    let mut seen = 0usize;
    let mut stack: Vec<(PathBuf, usize)> = vec![(base.clone(), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.filter_map(|e| e.ok()) {
            seen += 1;
            if seen > VISIT_MAX || hits.len() >= HITS_MAX {
                return Ok(hits);
            }
            let name = e.file_name().to_string_lossy().to_string();
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir {
                if depth < DEPTH && !SKIP.contains(&name.as_str()) && !name.starts_with('.') {
                    stack.push((e.path(), depth + 1));
                }
            } else if name == *want.last().unwrap() {
                let p = e.path();
                let parts: Vec<String> = p.strip_prefix(&base).unwrap_or(&p).components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect();
                if parts.len() >= want.len() && parts[parts.len() - want.len()..].iter().zip(&want).all(|(a, b)| a == b) {
                    hits.push(parts.join("/"));
                }
            }
        }
    }
    hits.sort();
    Ok(hits)
}

/// A text file of a folder for the panel, or why it cannot be shown.
pub fn read(root: &str, rel: &str) -> Result<String> {
    let p = inside(root, rel)?;
    let len = std::fs::metadata(&p)?.len();
    if len > VIEW_MAX {
        return Err(anyhow!("the file is {} KB; the panel opens files up to {} KB", len / 1024, VIEW_MAX / 1024));
    }
    let bytes = std::fs::read(&p)?;
    String::from_utf8(bytes).map_err(|_| anyhow!("not a text file"))
}

/// Put a file back as it was before one of the agent's changes (M14, from the panel's
/// Changes tab). `rel` is as the call named it (an absolute path replaces the root).
/// A rewrite (`edit` false) is undone only while the file still holds exactly `new`
/// (`old` None: the file was created, so it is removed); an edit only while `new` is
/// still in it (the first occurrence goes back, or every one with `all`).
pub fn undo(root: &str, rel: &str, old: Option<&str>, new: &str, edit: bool, all: bool) -> Result<()> {
    let path = allowed(root)?.join(rel);
    let bytes = std::fs::read(&path).map_err(|e| anyhow!("cannot read {}: {e}", path.display()))?;
    let (now, enc) = crate::textfile::decode(&bytes)?;
    let write = |text: &str| std::fs::write(&path, crate::textfile::encode(text, enc));
    if edit {
        if new.is_empty() || !now.contains(new) {
            return Err(anyhow!("the file has changed since; nothing was undone"));
        }
        let back = if all { now.replace(new, old.unwrap_or("")) } else { now.replacen(new, old.unwrap_or(""), 1) };
        write(&back)?;
        return Ok(());
    }
    if now != new {
        return Err(anyhow!("the file has changed since; nothing was undone"));
    }
    match old {
        Some(text) => write(text)?,
        None => std::fs::remove_file(&path)?,
    }
    Ok(())
}

/// `git` with these arguments; its trimmed output, or an error with what it said.
fn git(args: &[&str]) -> Result<String> {
    let mut cmd = std::process::Command::new("git");
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window
    }
    let out = cmd.output().map_err(|e| anyhow!("git is not available on this computer: {e}"))?;
    if !out.status.success() {
        return Err(anyhow!("{}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// A new Git worktree of the repository holding `root`, on a new branch `c2/<time>`,
/// beside the repository (`<repo>-c2-<time>`), as `claude --worktree` gives a session
/// its own copy to change. Its path.
pub fn new_worktree(root: &str) -> Result<String> {
    let base = allowed(root)?;
    let b = base.to_string_lossy().to_string();
    let top = git(&["-C", &b, "rev-parse", "--show-toplevel"]).map_err(|_| anyhow!("{root} is not in a Git repository"))?;
    let top = PathBuf::from(top);
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let name = top.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "repo".into());
    let parent = top.parent().ok_or_else(|| anyhow!("the repository has no parent folder"))?;
    // Seconds since 2020 in base 36: short, ordered, and unique enough for one person.
    let stamp = to_base36(secs.saturating_sub(1_577_836_800));
    let mut n = 0;
    let (dir, branch) = loop {
        let tag = if n == 0 { stamp.clone() } else { format!("{stamp}-{n}") };
        let dir = parent.join(format!("{name}-c2-{tag}"));
        if !dir.exists() {
            break (dir, format!("c2/{tag}"));
        }
        n += 1;
    };
    let d = dir.to_string_lossy().to_string();
    git(&["-C", &top.to_string_lossy(), "worktree", "add", "-b", &branch, &d])?;
    Ok(crate::plain_path(std::fs::canonicalize(&dir)?).to_string_lossy().to_string())
}

fn to_base36(mut n: u64) -> String {
    const D: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = vec![];
    loop {
        out.push(D[(n % 36) as usize]);
        n /= 36;
        if n == 0 {
            break;
        }
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_undone_only_while_the_file_still_shows_it() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let a = crate::test_tmp::TestDir::new("c2ly-undo");
        let s = a.to_string_lossy().to_string();
        set(std::slice::from_ref(&s));
        std::fs::write(a.join("f.txt"), "a\nb\nc\n").unwrap();
        // An edit: b -> B, undone.
        std::fs::write(a.join("f.txt"), "a\nB\nc\n").unwrap();
        undo(&s, "f.txt", Some("b"), "B", true, false).unwrap();
        assert_eq!(std::fs::read_to_string(a.join("f.txt")).unwrap(), "a\nb\nc\n");
        // Undone twice: the file no longer shows the change.
        assert!(undo(&s, "f.txt", Some("b"), "B", true, false).is_err());
        // A rewrite of a file that did not exist: removed.
        std::fs::write(a.join("new.txt"), "x").unwrap();
        undo(&s, "new.txt", None, "x", false, false).unwrap();
        assert!(!a.join("new.txt").exists());
        // A rewrite whose file moved on since: left alone.
        std::fs::write(a.join("g.txt"), "later").unwrap();
        assert!(undo(&s, "g.txt", Some("before"), "after", false, false).is_err());
        assert_eq!(std::fs::read_to_string(a.join("g.txt")).unwrap(), "later");
        set(&[]);
    }

    #[test]
    fn a_bare_name_is_found_in_the_tree_and_an_ambiguous_one_lists_every_place() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let a = crate::test_tmp::TestDir::new("c2ly-find");
        std::fs::create_dir_all(a.join("Assets/Data")).unwrap();
        std::fs::create_dir_all(a.join("Library/x")).unwrap();
        std::fs::create_dir_all(a.join("src/ui")).unwrap();
        let s = a.to_string_lossy().to_string();
        set(std::slice::from_ref(&s));
        std::fs::write(a.join("top.json"), "{}").unwrap();
        std::fs::write(a.join("Assets/Data/room.json"), "{}").unwrap();
        std::fs::write(a.join("Library/x/room.json"), "{}").unwrap(); // vendored: skipped
        std::fs::write(a.join("src/app.js"), "").unwrap();
        std::fs::write(a.join("src/ui/app.js"), "").unwrap();
        assert_eq!(find(&s, "top.json", false).unwrap(), vec!["top.json"]);
        assert_eq!(find(&s, "room.json", false).unwrap(), vec!["Assets/Data/room.json"]);
        assert_eq!(find(&s, "Data/room.json", false).unwrap(), vec!["Assets/Data/room.json"]);
        assert_eq!(find(&s, "app.js", false).unwrap(), vec!["src/app.js", "src/ui/app.js"]);
        assert_eq!(find(&s, "ui/app.js", false).unwrap(), vec!["src/ui/app.js"]);
        assert!(find(&s, "nothing.json", false).unwrap().is_empty());
        // One that is named whole is that one or none.
        assert_eq!(find(&s, "ui/app.js", true).unwrap(), Vec::<String>::new());
        assert_eq!(find(&s, "room.json", true).unwrap(), Vec::<String>::new());
        assert_eq!(find(&s, "src/ui/app.js", true).unwrap(), vec!["src/ui/app.js"]);
        assert!(find(&s, "../room.json", true).is_err());
        assert!(find(&s, "../room.json", false).is_err());
        set(&[]);
    }

    // The list is global: tests that set it take turns.
    static TURN: Mutex<()> = Mutex::new(());

    #[test]
    fn the_panel_sees_only_inside_added_folders() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let a = crate::test_tmp::TestDir::new("c2ly-browse");
        std::fs::create_dir_all(a.join("src")).unwrap();
        std::fs::create_dir_all(a.join(".git")).unwrap();
        std::fs::write(a.join("src/main.rs"), "fn main() {}\n").unwrap();
        let s = a.to_string_lossy().to_string();
        set(std::slice::from_ref(&s));
        assert_eq!(list(&s, "").unwrap(), vec![("src".to_string(), true)]);
        assert_eq!(read(&s, "src/main.rs").unwrap(), "fn main() {}\n");
        assert!(read(&s, "../x").is_err());
        assert!(read(&s, "/etc/hosts").is_err());
        set(&[]);
        assert!(list(&s, "").is_err());
    }

    #[test]
    fn only_added_folders_are_accepted() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let a = crate::test_tmp::TestDir::new("c2ly-folders");
        let s = a.to_string_lossy().to_string();
        set(&[]);
        assert!(allowed(&s).is_err());
        set(std::slice::from_ref(&s));
        assert!(allowed(&s).is_ok());
        assert!(allowed("/definitely/not/here").is_err());
    }

    #[test]
    fn a_worktree_is_made_beside_the_repository() {
        let _turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
        let base = crate::test_tmp::TestDir::new("c2ly-wt");
        let repo = base.join("proj");
        std::fs::create_dir_all(&repo).unwrap();
        let r = repo.to_string_lossy().to_string();
        for a in [&["init", "-q"][..], &["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-q", "--allow-empty", "-m", "first"][..]] {
            let mut args = vec!["-C", &r];
            args.extend_from_slice(a);
            git(&args).unwrap();
        }
        set(&[r.clone()]);
        let wt = new_worktree(&r).unwrap();
        let wtp = PathBuf::from(&wt);
        assert!(wtp.file_name().unwrap().to_string_lossy().starts_with("proj-c2-"), "{wt}");
        assert_eq!(wtp.parent(), std::fs::canonicalize(&base).ok().map(crate::plain_path).as_deref());
        assert!(git(&["-C", &wt, "branch", "--show-current"]).unwrap().starts_with("c2/"));
        // A second one right after gets its own folder.
        let wt2 = new_worktree(&r).unwrap();
        assert_ne!(wt, wt2);
        // Not a repository: said plainly.
        let plain = base.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        let p = plain.to_string_lossy().to_string();
        set(&[p.clone()]);
        assert!(new_worktree(&p).unwrap_err().to_string().contains("not in a Git repository"));
        set(&[]);
    }
}
