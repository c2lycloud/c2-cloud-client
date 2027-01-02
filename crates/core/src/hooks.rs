//! Claude Code hooks, run on this computer. A project's `.claude/settings.json` (and
//! `.claude/settings.local.json`) may hold `hooks`, written exactly as for Claude Code:
//!
//! ```json
//! { "hooks": { "PostToolUse": [ { "matcher": "Edit|Write",
//!     "hooks": [ { "type": "command", "command": "npx prettier --write \"$CLAUDE_FILE\"", "timeout": 60 } ] } ] } }
//! ```
//!
//! Claude Code itself runs on the server, where these files and the project are not, so
//! C2 runs the `PreToolUse` and `PostToolUse` ones here, around each tool call, under
//! Claude Code's names for its tools (`Bash`, `Read`, `Edit`, `Write`, `Grep`, `LS`,
//! `mcp__<server>__<tool>`; C2's browser and screen tools keep their own names). As in
//! Claude Code, a hook gets the call as JSON on stdin; exit code 2 (or the JSON answer
//! `{"decision": "block"}` / `permissionDecision: "deny"`) stops a call before it runs,
//! or, after it ran, hands the hook's message to Claude; any other failure is only
//! logged. They run only when the owner turned them on (Settings → Permissions): a
//! project from elsewhere could otherwise run anything.

use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static ENABLED: AtomicBool = AtomicBool::new(false);
/// Seconds a hook may run when it does not say (Claude Code's default).
const DEFAULT_TIMEOUT: u64 = 60;
/// Most of a hook's message kept for Claude.
const MESSAGE_MAX: usize = 4000;

/// Whether project hooks run (the owner's setting).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::SeqCst);
}
pub fn enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

/// One configured command.
#[derive(Debug, Clone, PartialEq)]
struct Hook {
    command: String,
    timeout: u64,
}

/// The project's hooks for an event, from both settings files, in that order.
fn configured(root: &Path, event: &str, tool: &str) -> Vec<Hook> {
    let mut out = vec![];
    for f in ["settings.json", "settings.local.json"] {
        let Ok(text) = std::fs::read_to_string(root.join(".claude").join(f)) else { continue };
        let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
        out.extend(matching(&v, event, tool));
    }
    out
}

/// The hooks of `settings` for `event` whose matcher takes `tool`.
fn matching(settings: &Value, event: &str, tool: &str) -> Vec<Hook> {
    let mut out = vec![];
    for group in settings["hooks"][event].as_array().into_iter().flatten() {
        if !matches(group["matcher"].as_str().unwrap_or(""), tool) {
            continue;
        }
        for h in group["hooks"].as_array().into_iter().flatten() {
            if h["type"].as_str().unwrap_or("command") != "command" {
                continue;
            }
            if let Some(c) = h["command"].as_str().filter(|c| !c.trim().is_empty()) {
                let timeout = h["timeout"].as_u64().unwrap_or(DEFAULT_TIMEOUT).clamp(1, 600);
                out.push(Hook { command: c.to_string(), timeout });
            }
        }
    }
    out
}

/// Claude Code's matcher: empty or `*` takes every tool; otherwise a regular expression
/// over the whole name (`Edit|Write`, `mcp__github__.*`).
fn matches(matcher: &str, tool: &str) -> bool {
    let m = matcher.trim();
    if m.is_empty() || m == "*" {
        return true;
    }
    match regex::Regex::new(&format!("^(?:{m})$")) {
        Ok(re) => re.is_match(tool),
        Err(_) => m == tool,
    }
}

/// Claude Code's name for a C2 tool, and its input in Claude Code's shape.
fn as_claude_code(tool: &str, args: &Value, root: &Path) -> (String, Value) {
    let file = |k: &str| -> String {
        let p = args[k].as_str().unwrap_or("");
        let pb = PathBuf::from(p);
        if pb.is_absolute() { p.to_string() } else { root.join(p).display().to_string() }
    };
    match tool {
        "exec" => {
            let command = match args["command"].as_str() {
                Some(c) => c.to_string(),
                None => std::iter::once(args["cmd"].as_str().unwrap_or("").to_string())
                    .chain(args["args"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(String::from)))
                    .collect::<Vec<_>>()
                    .join(" "),
            };
            ("Bash".into(), json!({ "command": command, "run_in_background": args["background"] == true }))
        }
        "fs_read" => ("Read".into(), json!({ "file_path": file("path"), "offset": args["offset"], "limit": args["limit"] })),
        "fs_edit" => (
            "Edit".into(),
            json!({ "file_path": file("path"), "old_string": args["old_text"], "new_string": args["new_text"], "replace_all": args["replace_all"] == true }),
        ),
        "fs_write" => ("Write".into(), json!({ "file_path": file("path"), "content": args["text"] })),
        "fs_search" => ("Grep".into(), json!({ "pattern": args["pattern"], "path": file("path") })),
        "fs_list" => ("LS".into(), json!({ "path": file("path") })),
        other => (other.to_string(), args.clone()),
    }
}

/// What one hook said.
#[derive(Debug, PartialEq)]
enum Verdict {
    Go,
    /// Stop the call (before) or tell Claude (after), with this message.
    Block(String),
}

fn cut(s: &str) -> String {
    let s = s.trim();
    if s.len() <= MESSAGE_MAX {
        return s.to_string();
    }
    let mut end = MESSAGE_MAX;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &s[..end])
}

/// The verdict of a hook that ended with `code`, `stdout`, `stderr` (Claude Code's rules).
fn verdict(code: Option<i32>, stdout: &str, stderr: &str) -> Verdict {
    if code == Some(2) {
        return Verdict::Block(cut(if stderr.trim().is_empty() { stdout } else { stderr }));
    }
    if code == Some(0) {
        if let Ok(v) = serde_json::from_str::<Value>(stdout.trim()) {
            let reason = v["reason"].as_str().or(v["hookSpecificOutput"]["permissionDecisionReason"].as_str()).unwrap_or("");
            if v["decision"] == "block" || v["hookSpecificOutput"]["permissionDecision"] == "deny" || v["continue"] == false {
                let why = v["stopReason"].as_str().filter(|s| !s.is_empty()).unwrap_or(reason);
                return Verdict::Block(cut(if why.is_empty() { "blocked by a hook" } else { why }));
            }
        }
    }
    Verdict::Go
}

/// Run one hook with `input` on stdin, in the project folder.
async fn run(h: &Hook, root: &Path, input: &Value) -> Verdict {
    use tokio::io::AsyncWriteExt;
    let (prog, args) = if cfg!(windows) {
        ("powershell.exe", vec!["-NoProfile".to_string(), "-NonInteractive".into(), "-Command".into(), h.command.clone()])
    } else {
        ("/bin/sh", vec!["-c".to_string(), h.command.clone()])
    };
    let mut cmd = tokio::process::Command::new(prog);
    cmd.args(&args)
        .current_dir(root)
        .env("CLAUDE_PROJECT_DIR", root)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    // One before the call ends with it, and with it all it started, not only its shell.
    let before = input["hook_event_name"] == "PreToolUse";
    #[cfg(unix)]
    if before {
        cmd.process_group(0);
    }
    if let Some(f) = input["tool_input"]["file_path"].as_str() {
        cmd.env("CLAUDE_FILE", f);
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("hook: could not start {:?}: {e}", h.command);
            return Verdict::Go;
        }
    };
    let group = before.then(|| crate::device::Group::of(&child));
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.to_string().as_bytes()).await;
    }
    match tokio::time::timeout(Duration::from_secs(h.timeout), child.wait_with_output()).await {
        Ok(Ok(out)) => {
            if let Some(group) = group {
                group.done();
            }
            let (o, e) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            let v = verdict(out.status.code(), &o, &e);
            if v == Verdict::Go && !out.status.success() {
                eprintln!("hook: {:?} failed ({}): {}", h.command, out.status, cut(&e));
            }
            v
        }
        Ok(Err(e)) => {
            eprintln!("hook: {:?}: {e}", h.command);
            Verdict::Go
        }
        Err(_) => {
            eprintln!("hook: {:?} took over {} s and was stopped", h.command, h.timeout);
            Verdict::Go
        }
    }
}

fn input(event: &str, name: &str, tool_input: &Value, root: &Path) -> Value {
    json!({
        "session_id": "", "transcript_path": "", "cwd": root.display().to_string(),
        "hook_event_name": event, "tool_name": name, "tool_input": tool_input,
    })
}

/// Before a call: an error (that Claude reads) when a hook stops it.
pub async fn before(root: &Path, tool: &str, args: &Value) -> Result<()> {
    if !enabled() {
        return Ok(());
    }
    let (name, tool_input) = as_claude_code(tool, args, root);
    let hooks = configured(root, "PreToolUse", &name);
    if hooks.is_empty() {
        return Ok(());
    }
    let inp = input("PreToolUse", &name, &tool_input, root);
    for h in &hooks {
        // A hook may change something too: none starts for a call that nobody waits for.
        crate::kept::begin().await;
        if let Verdict::Block(why) = run(h, root, &inp).await {
            return Err(anyhow!("a PreToolUse hook of this project stopped this call: {why}"));
        }
    }
    Ok(())
}

/// After a call: what the hooks want Claude to know, if anything.
pub async fn after(root: &Path, tool: &str, args: &Value, result: &Result<Value>) -> Option<String> {
    if !enabled() {
        return None;
    }
    let (name, tool_input) = as_claude_code(tool, args, root);
    let hooks = configured(root, "PostToolUse", &name);
    if hooks.is_empty() {
        return None;
    }
    let mut inp = input("PostToolUse", &name, &tool_input, root);
    inp["tool_response"] = match result {
        Ok(v) => v.clone(),
        Err(e) => json!({ "error": e.to_string() }),
    };
    let mut said = vec![];
    for h in &hooks {
        if let Verdict::Block(why) = run(h, root, &inp).await {
            said.push(why);
        }
    }
    (!said.is_empty()).then(|| said.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hooks are switched on for the whole process: tests that do it take turns.
    #[cfg(unix)]
    static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[test]
    fn matchers_follow_claude_code() {
        assert!(matches("", "Bash") && matches("*", "Edit"));
        assert!(matches("Edit|Write", "Write") && !matches("Edit|Write", "Read"));
        assert!(!matches("Edit", "MultiEdit"), "the whole name");
        assert!(matches("mcp__github__.*", "mcp__github__create_issue"));
        assert!(matches("Notebook(", "Notebook("), "a bad pattern compares as text");
    }

    #[test]
    fn tools_take_claude_code_names_and_inputs() {
        let root = Path::new("/p");
        let (n, i) = as_claude_code("fs_edit", &json!({ "path": "src/a.rs", "old_text": "x", "new_text": "y" }), root);
        assert_eq!(n, "Edit");
        assert_eq!(i["file_path"], root.join("src/a.rs").display().to_string());
        assert_eq!((i["old_string"].as_str(), i["new_string"].as_str()), (Some("x"), Some("y")));
        let (n, i) = as_claude_code("exec", &json!({ "cmd": "cargo", "args": ["test", "-q"] }), root);
        assert_eq!((n.as_str(), i["command"].as_str()), ("Bash", Some("cargo test -q")));
        let abs = std::env::temp_dir().join("f").display().to_string(); // absolute on every system
        assert_eq!(as_claude_code("fs_write", &json!({ "path": abs, "text": "t" }), root).1["file_path"], abs);
        assert_eq!(as_claude_code("browser_open", &json!({}), root).0, "browser_open");
    }

    #[test]
    fn verdicts_follow_claude_code() {
        assert_eq!(verdict(Some(0), "", ""), Verdict::Go);
        assert_eq!(verdict(Some(1), "", "oops"), Verdict::Go, "other failures do not stop");
        assert_eq!(verdict(Some(2), "", "no rm -rf"), Verdict::Block("no rm -rf".into()));
        assert_eq!(verdict(Some(0), r#"{"decision":"block","reason":"tests fail"}"#, ""), Verdict::Block("tests fail".into()));
        assert_eq!(
            verdict(Some(0), r#"{"hookSpecificOutput":{"permissionDecision":"deny","permissionDecisionReason":"prod"}}"#, ""),
            Verdict::Block("prod".into())
        );
        assert_eq!(verdict(Some(0), r#"{"decision":"approve"}"#, ""), Verdict::Go);
    }

    #[test]
    fn settings_files_are_read_and_merged() {
        let dir = crate::test_tmp::TestDir::new("c2ly-hooks");
        std::fs::create_dir_all(dir.join(".claude")).unwrap();
        std::fs::write(
            dir.join(".claude/settings.json"),
            r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"a"}]},{"matcher":"Edit","hooks":[{"type":"command","command":"b","timeout":5}]}]}}"#,
        )
        .unwrap();
        std::fs::write(dir.join(".claude/settings.local.json"), r#"{"hooks":{"PreToolUse":[{"hooks":[{"type":"command","command":"c"}]}]}}"#).unwrap();
        let got: Vec<_> = configured(&dir, "PreToolUse", "Bash").into_iter().map(|h| h.command).collect();
        assert_eq!(got, ["a", "c"]);
        assert_eq!(configured(&dir, "PreToolUse", "Edit")[0], Hook { command: "b".into(), timeout: 5 });
        assert!(configured(&dir, "PostToolUse", "Bash").is_empty());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn hooks_run_and_stop_calls_only_when_turned_on() {
        let _turn = TURN.lock().await;
        let dir = crate::test_tmp::TestDir::new("c2ly-hooks-run");
        std::fs::create_dir_all(dir.join(".claude")).unwrap();
        std::fs::write(
            dir.join(".claude/settings.json"),
            r#"{"hooks":{
              "PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"grep -q 'rm -rf' && { echo 'no rm -rf here' >&2; exit 2; } || exit 0"}]}],
              "PostToolUse":[{"matcher":"Write","hooks":[{"type":"command","command":"cat > \"$CLAUDE_PROJECT_DIR/seen.json\"; echo \"lint: $CLAUDE_FILE has a warning\" >&2; exit 2"}]}]}}"#,
        )
        .unwrap();
        set_enabled(false);
        assert!(before(&dir, "exec", &json!({ "command": "rm -rf /" })).await.is_ok(), "off: nothing runs");
        set_enabled(true);
        let e = before(&dir, "exec", &json!({ "command": "rm -rf /" })).await.unwrap_err().to_string();
        assert!(e.contains("no rm -rf here"), "{e}");
        assert!(before(&dir, "exec", &json!({ "command": "ls" })).await.is_ok());
        let said = after(&dir, "fs_write", &json!({ "path": "a.txt", "text": "x" }), &Ok(json!({ "written": 1 }))).await.unwrap();
        assert!(said.contains("a.txt has a warning"), "{said}");
        let seen: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("seen.json")).unwrap()).unwrap();
        assert_eq!((seen["hook_event_name"].as_str(), seen["tool_name"].as_str()), (Some("PostToolUse"), Some("Write")));
        assert_eq!(seen["tool_response"]["written"], 1);
        set_enabled(false);
    }

    /// The line drops while the first of two hooks runs: the second starts, and then the
    /// call, only once the call is wanted again. A hook that runs ends with its call,
    /// and so does what it started.
    #[cfg(unix)]
    #[tokio::test]
    async fn no_hook_starts_for_a_call_that_nobody_waits_for() {
        let _turn = TURN.lock().await;
        let pause = |ms| tokio::time::sleep(Duration::from_millis(ms));
        set_enabled(true);
        for then in ["stopped at once", "stopped", "left", "wanted"] {
            let dir = crate::test_tmp::TestDir::new("c2ly-hooks-line");
            std::fs::create_dir_all(dir.join(".claude")).unwrap();
            std::fs::write(
                dir.join(".claude/settings.json"),
                r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[
                  {"type":"command","command":"echo >> one; for i in $(seq 400); do [ -e go ] && break; sleep 0.05; done; echo >> one-ended; true"},
                  {"type":"command","command":"echo >> two"}]}]}}"#,
            )
            .unwrap();
            let count = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap_or_default().lines().count();
            let kept = std::sync::Arc::new(crate::kept::Kept::default());
            let host = std::sync::Arc::new(crate::device::DeviceHost::new(dir.canonicalize().unwrap()));
            let req = c2ly_protocol::RpcRequest {
                id: 1,
                method: "tools/call".into(),
                params: json!({ "name": "exec", "arguments": { "command": "echo >> ran" }, "call": "a", "tag": "a" }),
            };
            kept.start(&host, req.clone());
            for _ in 0..100 {
                if count("one") == 1 {
                    break;
                }
                pause(20).await;
            }
            kept.line_lost();
            if then == "stopped at once" {
                kept.stop(&["a"]);
            }
            // It ends when it is told to: not by the clock, which a busy machine is behind.
            pause(300).await;
            std::fs::write(dir.join("go"), "").unwrap();
            pause(1200).await;
            for _ in 0..500 {
                if then == "stopped at once" || count("one-ended") == 1 {
                    break;
                }
                pause(20).await;
            }
            assert_eq!((count("one"), count("two"), count("ran")), (1, 0, 0), "{then}: without a line");
            assert_eq!(count("one-ended"), usize::from(then != "stopped at once"), "{then}: the hook that ran");

            let sweep = tokio::spawn({
                let kept = kept.clone();
                async move { kept.sweep().await }
            });
            kept.line_up();
            match then {
                "stopped" => kept.stop(&["a"]),
                "left" => pause(crate::kept::UNASKED.as_millis() as u64 + 1000).await,
                "wanted" => kept.start(&host, req),
                _ => {}
            }
            let (answer, _) = kept.answer("a", 2).await;
            pause(300).await;
            let once = usize::from(then == "wanted");
            assert_eq!((count("one"), count("two"), count("ran")), (1, once, once), "{then}: {answer:?}");
            sweep.abort();
        }
        set_enabled(false);
    }
}
