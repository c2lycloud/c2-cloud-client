//! What the agent changed and ran on this computer, for the app's side panel. The
//! server's conversation events carry only a short preview of each call; the device
//! runs the call itself, so it can show the whole of it: an edit's old and new text, a
//! file as it was before a rewrite, a command's full output. Records stay on this
//! computer (the app keeps them in memory); nothing here goes to the server.

use c2ly_protocol::{RpcRequest, RpcResponse};
use serde_json::{json, Value};
use std::path::PathBuf;

/// Largest text kept per field of a record.
const FIELD_MAX: usize = 100 * 1024;
/// A file larger than this is not read before a rewrite (the panel shows it as new).
const BEFORE_MAX: u64 = 512 * 1024;

/// What has to be read before the call runs: the file a `fs_write` is about to replace.
pub struct Before {
    old: Option<String>,
    /// The file was there but too large (or unreadable) to keep: no undo for this one,
    /// else undoing would take it for a new file and remove it.
    unkept: bool,
    /// The folder the call works in. The record keeps it: the device's own root may be another
    /// by the time the change is opened or put back.
    root: PathBuf,
}

/// The tool a request calls, if it is one the panel shows.
fn shown_tool(req: &RpcRequest) -> Option<&str> {
    if req.method != "tools/call" {
        return None;
    }
    req.params["name"].as_str().filter(|n| matches!(*n, "fs_edit" | "fs_write" | "exec" | "job_output"))
}

/// The folder a call works in, as the server named it ("" for the device's own root).
fn root_of(req: &RpcRequest) -> &str {
    req.params["root"].as_str().unwrap_or("")
}

/// Call before running `req`.
pub fn before(req: &RpcRequest, default_root: &std::path::Path) -> Before {
    let mut old = None;
    let mut unkept = false;
    let root = match root_of(req) {
        "" => default_root.to_path_buf(),
        r => PathBuf::from(r),
    };
    if shown_tool(req) == Some("fs_write") {
        if let Some(rel) = req.params["arguments"]["path"].as_str() {
            let path = root.join(rel); // an absolute path replaces the root
            if let Ok(m) = std::fs::metadata(&path) {
                if m.is_file() && m.len() <= BEFORE_MAX {
                    old = std::fs::read(&path).ok().and_then(|b| crate::textfile::decode(&b).ok()).map(|d| d.0);
                }
                unkept = old.is_none();
            }
        }
    }
    Before { old, unkept, root }
}

/// Cut a text to the field limit on a character boundary.
fn cap(s: &str) -> Value {
    if s.len() <= FIELD_MAX {
        return json!(s);
    }
    let mut end = FIELD_MAX;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    json!(format!("{}\n…", &s[..end]))
}

/// Call after running `req`: the record for the panel, or None for a call it does not
/// show.
pub fn after(req: &RpcRequest, before: Before, resp: &RpcResponse) -> Option<Value> {
    let tool = shown_tool(req)?;
    let args = &req.params["arguments"];
    let r = resp.result.as_ref().unwrap_or(&Value::Null);
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let mut v = json!({
        "id": req.id, "at": at, "root": before.root.to_string_lossy(), "tool": tool,
        "ok": resp.error.is_none(),
    });
    // Whose it is, for a record that comes while the window shows another conversation.
    if let Some(of) = req.params["of"].as_str().filter(|of| !of.is_empty()) {
        v["of"] = json!(of);
    }
    if let Some(e) = &resp.error {
        v["error"] = cap(&e.message);
    }
    let s = |k: &str| args[k].as_str().unwrap_or("");
    // A cut field cannot be put back: the panel offers no undo for such a record.
    let cut = match tool {
        "fs_edit" => s("old_text").len() > FIELD_MAX || s("new_text").len() > FIELD_MAX,
        "fs_write" => s("text").len() > FIELD_MAX || before.unkept || before.old.as_ref().is_some_and(|o| o.len() > FIELD_MAX),
        _ => false,
    };
    if cut {
        v["cut"] = json!(true);
    }
    match tool {
        "fs_edit" => {
            v["path"] = json!(s("path"));
            v["old"] = cap(s("old_text"));
            v["new"] = cap(s("new_text"));
            v["replaced"] = r["replaced"].clone();
            if args["replace_all"] == true {
                v["all"] = json!(true);
            }
        }
        "fs_write" => {
            v["path"] = json!(s("path"));
            v["old"] = before.old.as_deref().map(cap).unwrap_or(Value::Null);
            v["new"] = cap(s("text"));
        }
        "exec" => {
            v["command"] = json!(if args["command"].is_string() {
                s("command").to_string()
            } else {
                std::iter::once(s("cmd").to_string())
                    .chain(args["args"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(String::from)))
                    .collect::<Vec<_>>()
                    .join(" ")
            });
            for k in ["code", "job", "timed_out", "truncated"] {
                if !r[k].is_null() {
                    v[k] = r[k].clone();
                }
            }
            for k in ["stdout", "stderr"] {
                v[k] = cap(r[k].as_str().unwrap_or(""));
            }
        }
        _ => {
            // job_output
            v["job"] = args["job"].clone();
            v["command"] = r["command"].clone();
            v["running"] = r["running"].clone();
            v["code"] = r["code"].clone();
            if !r["seconds"].is_null() {
                v["seconds"] = r["seconds"].clone();
            }
            v["stdout"] = cap(r["output"].as_str().unwrap_or(""));
        }
    }
    Some(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use c2ly_protocol::RpcError;

    fn call(name: &str, args: Value) -> RpcRequest {
        RpcRequest { id: 7, method: "tools/call".into(), params: json!({ "name": name, "arguments": args }) }
    }
    fn ok(result: Value) -> RpcResponse {
        RpcResponse { id: 7, result: Some(result), error: None }
    }

    #[test]
    fn a_rewrite_keeps_the_file_as_it_was() {
        let dir = crate::test_tmp::TestDir::new("c2ly-activity");
        std::fs::write(dir.join("a.txt"), "one\ntwo\n").unwrap();
        let req = call("fs_write", json!({ "path": "a.txt", "text": "one\nthree\n" }));
        let b = before(&req, &dir);
        let v = after(&req, b, &ok(json!({ "written": 10 }))).unwrap();
        assert_eq!(v["old"], "one\ntwo\n");
        assert_eq!(v["new"], "one\nthree\n");
        assert_eq!(v["root"], dir.to_string_lossy().as_ref(), "where it was written, by its name");
        let mut named = call("exec", json!({ "command": "ls" }));
        named.params["root"] = json!("/work/its-own");
        let b = before(&named, &dir);
        assert_eq!(after(&named, b, &ok(json!({}))).unwrap()["root"], "/work/its-own");
    }

    #[test]
    fn a_rewrite_of_a_file_too_large_to_keep_cannot_be_undone() {
        let dir = crate::test_tmp::TestDir::new("c2ly-activity-big");
        std::fs::write(dir.join("big.bin"), vec![b'x'; BEFORE_MAX as usize + 1]).unwrap();
        let req = call("fs_write", json!({ "path": "big.bin", "text": "small" }));
        let v = after(&req, before(&req, &dir), &ok(json!({ "written": 5 }))).unwrap();
        assert_eq!(v["cut"], true, "no undo: it would delete the file");
        // A new file stays undoable (undo removes it).
        let req = call("fs_write", json!({ "path": "new.txt", "text": "hi" }));
        let v = after(&req, before(&req, &dir), &ok(json!({ "written": 2 }))).unwrap();
        assert!(v["cut"].is_null() && v["old"].is_null());
    }

    #[test]
    fn commands_keep_their_output_and_failures_their_reason() {
        let req = call("exec", json!({ "command": "cargo test" }));
        let v = after(&req, before(&req, std::path::Path::new(".")), &ok(json!({ "code": 0, "stdout": "ok\n", "stderr": "" }))).unwrap();
        assert_eq!((v["command"].as_str(), v["code"].as_i64(), v["stdout"].as_str()), (Some("cargo test"), Some(0), Some("ok\n")));
        let err = RpcResponse { id: 7, result: None, error: Some(RpcError { code: -1, message: "declined".into() }) };
        let v = after(&req, before(&req, std::path::Path::new(".")), &err).unwrap();
        assert_eq!((v["ok"].as_bool(), v["error"].as_str()), (Some(false), Some("declined")));
    }

    #[test]
    fn reads_are_not_recorded_and_long_text_is_cut() {
        let req = call("fs_read", json!({ "path": "a" }));
        assert!(after(&req, before(&req, std::path::Path::new(".")), &ok(json!({}))).is_none());
        let long = "é".repeat(FIELD_MAX);
        let s = cap(&long);
        assert!(s.as_str().unwrap().len() <= FIELD_MAX + 4);
    }
}
