//! Finding code and files on the device the way Claude Code's Grep and Glob do:
//! a regex search with context lines, a file-glob filter and three output modes,
//! and a file finder by pattern sorted by modification time. Both walk the tree
//! honouring `.gitignore`, skipping hidden entries, symlinks and build output.

use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::path::Path;

/// Directories never worth walking even when not ignored by git.
pub const SKIP_DIRS: &[&str] = &[".git", "node_modules", "target", ".venv", "__pycache__", "dist", "build", "Library", "obj", "bin"];
const FILE_MAX: u64 = 1024 * 1024; // larger files are not searched
const MATCH_MAX: usize = 100;
const MATCH_CAP: usize = 1000;
const FILES_MAX: usize = 500;
const LINE_SHOWN: usize = 300;

/// How a search is asked for (see `fs_search`'s schema).
pub struct SearchOpts {
    pub pattern: String,
    /// `pattern` is plain text, not a regex.
    pub literal: bool,
    pub ignore_case: bool,
    /// Only files whose root-relative path matches this glob (`*.cs`, `src/**/*.ts`).
    pub glob: Option<String>,
    /// Lines shown before and after each match.
    pub context: usize,
    /// "content" (default), "files" (paths with a match) or "count" (matches per file).
    pub mode: String,
    pub max: Option<usize>,
}

/// Forward slashes on every platform: the model reads and passes these back.
fn rel_of(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap_or(p).to_string_lossy().replace('\\', "/")
}

/// A glob over root-relative paths; a bare name or `*.ext` matches at any depth.
fn glob_matcher(pat: &str) -> Result<globset::GlobMatcher> {
    let pat = pat.trim().trim_start_matches("./");
    let pat = if pat.contains('/') { pat.to_string() } else { format!("**/{pat}") };
    globset::GlobBuilder::new(&pat)
        .literal_separator(true)
        .build()
        .map(|g| g.compile_matcher())
        .map_err(|e| anyhow!("bad glob {pat:?}: {e}"))
}

/// Files under `dir` worth looking at, in a stable order: gitignored, hidden and
/// vendored entries skipped, symlinks not followed.
fn walk(dir: &Path, max_size: Option<u64>) -> impl Iterator<Item = ignore::DirEntry> {
    let mut b = ignore::WalkBuilder::new(dir);
    b.hidden(true).git_ignore(true).require_git(false).git_global(false).git_exclude(true).follow_links(false).max_filesize(max_size).sort_by_file_name(|a, b| a.cmp(b));
    b.filter_entry(|e| !(e.file_type().map(|t| t.is_dir()).unwrap_or(false) && SKIP_DIRS.contains(&e.file_name().to_string_lossy().as_ref())));
    b.build().flatten().filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
}

/// Grep: matches of a regex in text files under `dir` (paths root-relative).
/// Content mode returns `matches` as `{path, line, text}` plus context lines marked
/// `ctx: true`; files mode `files`; count mode `counts` as `{path, count}` and `total`.
pub fn search(root: &Path, dir: &Path, o: &SearchOpts) -> Result<Value> {
    if o.pattern.is_empty() {
        return Err(anyhow!("pattern must not be empty"));
    }
    let pat = if o.literal { regex::escape(&o.pattern) } else { o.pattern.clone() };
    let re = regex::RegexBuilder::new(&pat)
        .case_insensitive(o.ignore_case)
        .size_limit(1 << 20)
        .build()
        .map_err(|e| anyhow!("bad regex: {e}"))?;
    let glob = o.glob.as_deref().filter(|g| !g.trim().is_empty()).map(glob_matcher).transpose()?;
    let mode = o.mode.as_str();
    let max = o.max.unwrap_or(if mode == "content" { MATCH_MAX } else { FILES_MAX }).clamp(1, MATCH_CAP);
    let mut matches = Vec::new();
    let mut files = Vec::new();
    let mut counts = Vec::new();
    let mut total = 0usize;
    let mut scanned = 0usize;
    let mut more = false;
    'walk: for e in walk(dir, Some(FILE_MAX)) {
        let path = e.path();
        let rel = rel_of(root, path);
        if let Some(g) = &glob {
            if !g.is_match(&rel) {
                continue;
            }
        }
        let Ok(bytes) = std::fs::read(path) else { continue };
        if bytes.contains(&0) {
            continue; // binary
        }
        scanned += 1;
        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        let hits: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| re.is_match(l)).map(|(i, _)| i).collect();
        let in_file = hits.len();
        total += in_file;
        match mode {
            "files" if in_file > 0 => {
                if files.len() == max {
                    more = true;
                    break 'walk;
                }
                files.push(rel.clone());
            }
            "files" | "count" => {}
            _ => {
                // Match lines with their context, each line once, in order.
                let mut emitted = 0usize; // lines before this index are already out
                for &i in &hits {
                    if matches.len() >= max {
                        more = true;
                        break 'walk;
                    }
                    let from = i.saturating_sub(o.context).max(emitted);
                    let to = (i + o.context + 1).min(lines.len());
                    for (j, l) in lines.iter().enumerate().take(to).skip(from) {
                        if hits.binary_search(&j).is_ok() {
                            matches.push(json!({ "path": rel, "line": j + 1, "text": shown(l) }));
                        } else {
                            matches.push(json!({ "path": rel, "line": j + 1, "text": shown(l), "ctx": true }));
                        }
                    }
                    emitted = to;
                }
            }
        }
        if mode == "count" && in_file > 0 {
            if counts.len() == max {
                more = true;
                break;
            }
            counts.push(json!({ "path": rel, "count": in_file }));
        }
    }
    let mut v = match mode {
        "files" => json!({ "files": files }),
        "count" => json!({ "counts": counts, "total": total }),
        _ => json!({ "matches": matches }),
    };
    v["files_scanned"] = json!(scanned);
    if more {
        v["truncated"] = json!(true);
    }
    Ok(v)
}

fn shown(line: &str) -> String {
    let t = line.trim_end();
    if t.chars().count() > LINE_SHOWN {
        let cut: String = t.chars().take(LINE_SHOWN).collect();
        format!("{cut}…")
    } else {
        t.to_string()
    }
}

/// Glob: files under `dir` whose root-relative path matches `pattern`, most recently
/// modified first, at most `max` (default 500).
pub fn glob(root: &Path, dir: &Path, pattern: &str, max: Option<usize>) -> Result<Value> {
    let m = glob_matcher(pattern)?;
    let max = max.unwrap_or(FILES_MAX).clamp(1, MATCH_CAP);
    let mut hits: Vec<(std::time::SystemTime, String)> = walk(dir, None)
        .filter_map(|e| {
            let rel = rel_of(root, e.path());
            if !m.is_match(&rel) {
                return None;
            }
            let t = e.metadata().ok().and_then(|md| md.modified().ok()).unwrap_or(std::time::UNIX_EPOCH);
            Some((t, rel))
        })
        .collect();
    let total = hits.len();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    hits.truncate(max);
    let mut v = json!({ "files": hits.into_iter().map(|(_, r)| r).collect::<Vec<_>>() });
    if total > max {
        v["total"] = json!(total);
        v["truncated"] = json!(true);
    }
    Ok(v)
}

/// A directory tree under `dir` down to `depth` levels (1 = the directory itself,
/// as `fs_list` always did): entries relative to `dir`, directories ending in `/`,
/// gitignored and vendored entries skipped below the first level.
pub fn tree(dir: &Path, depth: usize, max: usize) -> Result<Value> {
    let depth = depth.clamp(1, 6);
    let mut b = ignore::WalkBuilder::new(dir);
    b.hidden(false).git_ignore(true).require_git(false).git_global(false).follow_links(false).max_depth(Some(depth)).sort_by_file_name(|a, b| a.cmp(b));
    b.filter_entry(move |e| {
        // A vendored directory is listed but not entered; `.git` is not shown at all.
        let inside_vendored = e.depth() > 1
            && e.path().parent().and_then(|p| p.file_name()).map(|n| SKIP_DIRS.contains(&n.to_string_lossy().as_ref())).unwrap_or(false);
        !inside_vendored && e.file_name() != ".git"
    });
    let mut entries = Vec::new();
    let mut total = 0usize;
    for e in b.build().flatten().filter(|e| e.depth() >= 1) {
        total += 1;
        if entries.len() >= max {
            continue;
        }
        let mut rel = e.path().strip_prefix(dir).unwrap_or(e.path()).to_string_lossy().replace('\\', "/");
        if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            rel.push('/');
        }
        entries.push(rel);
    }
    let mut v = json!({ "entries": entries });
    if total > max {
        v["total"] = json!(total);
        v["truncated"] = json!(true);
    }
    Ok(v)
}

/// The edits of one `fs_edit` call applied in order to `text`: every one must apply
/// (an exact snippet found once, or `replace_all`), else nothing changes.
pub fn edit_all(text: &str, edits: &[(String, String, bool)]) -> Result<(String, usize)> {
    let mut out = text.to_string();
    let mut n = 0;
    for (i, (old, new, all)) in edits.iter().enumerate() {
        let (t, k) = edit_text(&out, old, new, *all).map_err(|e| if edits.len() > 1 { anyhow!("edit {}: {e}", i + 1) } else { e })?;
        out = t;
        n += k;
    }
    Ok((out, n))
}

/// One exact snippet replaced (once, or every occurrence); a CRLF file matches an
/// LF snippet and keeps its endings.
pub fn edit_text(text: &str, old: &str, new: &str, all: bool) -> Result<(String, usize)> {
    if old.is_empty() {
        return Err(anyhow!("old_text must not be empty; use fs_write to create a file"));
    }
    if old == new {
        return Err(anyhow!("old_text and new_text are the same; nothing to change"));
    }
    let crlf = |s: &str| s.replace("\r\n", "\n").replace('\n', "\r\n");
    let (old, new) = if !text.contains(old) && text.contains("\r\n") { (crlf(old), crlf(new)) } else { (old.to_string(), new.to_string()) };
    match text.matches(old.as_str()).count() {
        0 => Err(anyhow!("old_text was not found{}", nearest(text, &old))),
        n if n > 1 && !all => Err(anyhow!("old_text occurs {n} times; include more surrounding lines to make it unique, or set replace_all")),
        n if all => Ok((text.replace(old.as_str(), &new), n)),
        _ => Ok((text.replacen(old.as_str(), &new, 1), 1)),
    }
}

/// Where a snippet that was not found most likely is: the lines matching its first
/// distinctive line once whitespace is set aside, shown as they really are, so the
/// next try can copy them instead of reading the whole file again.
fn nearest(text: &str, old: &str) -> String {
    const ADVICE: &str = "; read the file again and copy the snippet exactly, including whitespace";
    let squash = |l: &str| l.split_whitespace().collect::<String>();
    let Some(key) = old.lines().map(squash).find(|l| l.chars().count() >= 4) else { return ADVICE.into() };
    let lines: Vec<&str> = text.lines().collect();
    let hits: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| squash(l) == key).map(|(i, _)| i).take(3).collect();
    if hits.is_empty() {
        return format!("{ADVICE} (its first line is not in the file either: it may have changed since it was read)");
    }
    let span = old.lines().count().clamp(1, 8);
    let mut out = String::from("; the file's text where it most likely is (copy from here, whitespace as shown):");
    for i in hits {
        out.push_str(&format!("\nline {}:\n", i + 1));
        for l in lines.iter().skip(i).take(span) {
            out.push_str(&format!("{l:?}\n"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missed_snippet_says_where_the_text_really_is() {
        let file = "fn main() {\n\tlet total = 1;\n\tprint(total);\n}\n";
        let e = edit_text(file, "    let total = 1;\n    print(total);", "x", false).unwrap_err().to_string();
        assert!(e.contains("line 2:") && e.contains("\"\\tlet total = 1;\""), "{e}");
        let e = edit_text(file, "let gone = 2;", "x", false).unwrap_err().to_string();
        assert!(e.contains("may have changed"), "{e}");
    }

    fn project(name: &str) -> std::path::PathBuf {
        let a = std::env::temp_dir().join(format!("c2ly-find-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&a);
        std::fs::create_dir_all(a.join("src/ui")).unwrap();
        std::fs::create_dir_all(a.join("node_modules/x")).unwrap();
        std::fs::create_dir_all(a.join("gen")).unwrap();
        std::fs::write(a.join(".gitignore"), "gen/\n").unwrap();
        std::fs::write(a.join("src/main.rs"), "fn main() {\n    hello();\n}\nfn hello() {}\n").unwrap();
        std::fs::write(a.join("src/ui/app.js"), "function hello() {}\nhello();\nHELLO\n").unwrap();
        std::fs::write(a.join("node_modules/x/i.js"), "hello()\n").unwrap();
        std::fs::write(a.join("gen/out.rs"), "hello()\n").unwrap();
        std::fs::write(a.join("README.md"), "# hi\n").unwrap();
        a
    }
    fn opts(p: &str) -> SearchOpts {
        SearchOpts { pattern: p.into(), literal: false, ignore_case: false, glob: None, context: 0, mode: "content".into(), max: None }
    }

    #[test]
    fn search_is_a_regex_grep_with_glob_context_and_modes() {
        let a = project("search");
        // Regex, gitignore and vendored dirs honoured.
        let r = search(&a, &a, &opts(r"hello\(\)")).unwrap();
        let paths: Vec<&str> = r["matches"].as_array().unwrap().iter().map(|m| m["path"].as_str().unwrap()).collect();
        assert_eq!(paths, ["src/main.rs", "src/main.rs", "src/ui/app.js", "src/ui/app.js"]);
        // Literal: the parentheses are not regex syntax.
        let r = search(&a, &a, &SearchOpts { literal: true, ..opts("hello()") }).unwrap();
        assert_eq!(r["matches"].as_array().unwrap().len(), 4);
        assert_eq!(search(&a, &a, &SearchOpts { literal: true, ..opts("hello(") }).unwrap()["matches"].as_array().unwrap().len(), 4);
        // Case folding and a glob.
        let r = search(&a, &a, &SearchOpts { ignore_case: true, glob: Some("*.js".into()), ..opts("^hello$") }).unwrap();
        assert_eq!(r["matches"].as_array().unwrap().len(), 1);
        assert_eq!(r["matches"][0]["line"], 3);
        // Context lines are marked and not repeated.
        let r = search(&a, &a, &SearchOpts { context: 1, glob: Some("src/*.rs".into()), ..opts("hello") }).unwrap();
        let m = r["matches"].as_array().unwrap();
        assert_eq!(m.iter().map(|x| (x["line"].as_u64().unwrap(), x["ctx"] == true)).collect::<Vec<_>>(), [(1, true), (2, false), (3, true), (4, false)]);
        // Files and count modes.
        let r = search(&a, &a, &SearchOpts { mode: "files".into(), ..opts("hello") }).unwrap();
        assert_eq!(r["files"], json!(["src/main.rs", "src/ui/app.js"]));
        let r = search(&a, &a, &SearchOpts { mode: "count".into(), ..opts("hello") }).unwrap();
        assert_eq!(r["total"], 4);
        assert_eq!(r["counts"][1], json!({ "path": "src/ui/app.js", "count": 2 }));
        // A cap says there is more.
        let r = search(&a, &a, &SearchOpts { max: Some(1), ..opts("hello") }).unwrap();
        assert_eq!(r["truncated"], true);
        assert!(search(&a, &a, &opts("(")).is_err());
        std::fs::remove_dir_all(&a).unwrap();
    }

    #[test]
    fn glob_finds_files_by_pattern_newest_first() {
        let a = project("glob");
        let r = glob(&a, &a, "*.rs", None).unwrap();
        assert_eq!(r["files"], json!(["src/main.rs"]));
        let r = glob(&a, &a, "src/**/*.js", None).unwrap();
        assert_eq!(r["files"], json!(["src/ui/app.js"]));
        let r = glob(&a, &a.join("src"), "**/*", None).unwrap();
        assert_eq!(r["files"].as_array().unwrap().len(), 2);
        let r = glob(&a, &a, "*.md", Some(1)).unwrap();
        assert_eq!(r["files"], json!(["README.md"]));
        std::fs::remove_dir_all(&a).unwrap();
    }

    #[test]
    fn tree_lists_to_a_depth_skipping_vendored_trees_below_the_top() {
        let a = project("tree");
        let r = tree(&a, 1, 500).unwrap();
        assert_eq!(r["entries"], json!([".gitignore", "README.md", "node_modules/", "src/"]));
        let r = tree(&a, 3, 500).unwrap();
        let e: Vec<&str> = r["entries"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        assert!(e.contains(&"src/ui/app.js") && e.contains(&"node_modules/") && !e.iter().any(|x| x.starts_with("node_modules/x")) && !e.contains(&"gen/"));
        std::fs::remove_dir_all(&a).unwrap();
    }

    #[test]
    fn edits_apply_in_order_or_not_at_all() {
        assert_eq!(edit_text("a\nb\nc\n", "b\n", "B\n", false).unwrap(), ("a\nB\nc\n".into(), 1));
        assert!(edit_text("x x", "x", "y", false).unwrap_err().to_string().contains("2 times"));
        assert_eq!(edit_text("x x", "x", "y", true).unwrap(), ("y y".into(), 2));
        assert_eq!(edit_text("a\r\nb\r\n", "a\nb\n", "c\n", false).unwrap(), ("c\r\n".into(), 1));
        let e = vec![("a".to_string(), "b".to_string(), false), ("b".to_string(), "c".to_string(), true)];
        assert_eq!(edit_all("a b", &e).unwrap(), ("c c".into(), 3));
        let bad = vec![("a".to_string(), "b".to_string(), false), ("zz".to_string(), "c".to_string(), false)];
        assert!(edit_all("a", &bad).unwrap_err().to_string().starts_with("edit 2:"));
    }
}
