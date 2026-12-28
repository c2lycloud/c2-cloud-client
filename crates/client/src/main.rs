//! Headless client: log in, then serve the server's device-plane RPC against a local
//! sandbox root.
//!
//!   C2LY_URL      (default ws://127.0.0.1:8799) — the server to reach.
//!   C2LY_ALT_URL  (optional) — its second way in (wss://name/link, port 443), tried
//!                 when the first does not answer; the server also tells it.
//!   C2LY_ROOT     (default a fresh temp dir)    — the only dir the agent may touch.
//!   C2LY_INVITE   (optional)                    — invite code, first registration only.
//!   C2LY_KEY_FILE (optional)                    — file backend for the device key
//!                                                 instead of the OS keychain (headless).
//!   C2LY_CONSENT  (default skip)                — skip | exec | all: which calls ask
//!                                                 on this terminal before running.
//!   C2LY_MCP     (optional)                    — this computer's MCP servers for Claude, as JSON:
//!                                                 [{"name":"unity","command":"uvx …"} | {"name":…,"url":"http://127.0.0.1:…"}]
//!   C2LY_FOLDERS (optional)                    — more project folders, comma-separated; a
//!                                                 conversation may name one (`folder`).
//!   C2LY_CHAT=1                                  — talk to Claude from this terminal:
//!                                                 a line is a message to the current
//!                                                 conversation; /new <text>, /stop,
//!                                                 /list, /history, /use <id>; C2 Cloud:
//!                                                 /cloud (the container), /put <file>
//!                                                 (send a file into it), /ls [folder],
//!                                                 /rm <file or folder> (remove it there),
//!                                                 /sh <command> (run it there),
//!                                                 /undo <conversation> <step> (put a
//!                                                 file back as it was before that step),
//!                                                 /get <file> (fetch one into the
//!                                                 current folder), /move <id> (a
//!                                                 finished conversation leaves the
//!                                                 server for the current folder),
//!                                                 /back <id> (it goes back);
//!                                                 /export [work] (all of this account's
//!                                                 data in one file, here; `work` adds
//!                                                 the work files), /import <file>;
//!                                                 terminal mode: /term [conversation]
//!                                                 (Claude Code in the container),
//!                                                 /term <terminal> (attach again),
//!                                                 /tin <text>, /tkey <enter|esc|up|…>,
//!                                                 /tclose, /tlist; what it draws goes
//!                                                 to C2LY_TERM_LOG if set;
//!                                                 /fwd <port> [local port] (a port of
//!                                                 the cloud computer, opened here on
//!                                                 127.0.0.1), /fwd (the open ones),
//!                                                 /unfwd <local port>.
//!
//! Release tooling, run offline by whoever holds the release key:
//!
//!   c2ly-client release keygen <keyfile>            new key; prints the public key to
//!                                                   build clients with (C2LY_RELEASE_PUBKEY)
//!   c2ly-client release sign <keyfile> <manifest>   writes <manifest>.sig
//!   c2ly-client release verify <manifest> <pubkey> [file]
//!                                                   checks the signature, and that file
//!                                                   is this platform's artifact
//!
//! For the M3 demo ("read an image") the client seeds a tiny PNG into the root so the
//! agent has an image to read, unless one is already present.

mod companion;
mod term_filter;
#[cfg(windows)]
mod wincon;

use anyhow::Result;
use base64::Engine;
use std::path::PathBuf;

/// A 2x2 blue/white checker PNG, generated once and embedded — gives the agent a real
/// image file to read and describe without any external asset.
const SEED_PNG_B64: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAE0lEQVR42mPQiDrx//9/BiAGsgA6sAiPIvzgsAAAAABJRU5ErkJggg==";

/// One of this program's settings, by its name (Windows does not tell `c2ly_url` from it).
fn told(name: &str, windows: bool) -> bool {
    if windows { name.to_ascii_uppercase().starts_with("C2LY_") } else { name.starts_with("C2LY_") }
}

fn usage() -> String {
    format!(
        "C2 Cloud in your own terminal. Run it as {}, followed by:\n\n  \
         pair <code>   pair this terminal (the app gives the code: Settings > Account > Add terminal device)\n  \
         term          open Claude Code in your cloud workspace\n  \
         term --list   the terminals that are running\n  \
         term <id>     go back to one of them, or open a conversation\n\n\
         Ctrl-] then d leaves the terminal running and comes back to your shell.",
        companion::me()
    )
}

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("release") => return release(&args[1..]),
        Some("pair") => return companion::cmd_pair(&args[1..]).await,
        Some("term") => return companion::cmd_term(&args[1..]).await,
        Some("-V" | "--version" | "version") => {
            println!("c2ly-client {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("-h" | "--help" | "help") => {
            println!("{}", usage());
            return Ok(());
        }
        Some(other) => anyhow::bail!("unknown command: {other}\n\n{}", usage()),
        // It comes with the app: started by hand with nothing said, it explains itself. As a
        // headless client it is told by the environment what to do.
        None if !std::env::vars_os().any(|(k, _)| told(&k.to_string_lossy(), cfg!(windows))) => {
            println!("{}", usage());
            return Ok(());
        }
        None => {}
    }

    let invite = std::env::var("C2LY_INVITE").ok().filter(|s| !s.is_empty());
    // A whole invite brings the server's address and fingerprint along.
    let from_invite = invite.as_deref().and_then(c2ly_core::invite_parts);
    if let Some(i) = &from_invite {
        c2ly_core::tls::set_pin(i.pin.clone());
    }
    c2ly_core::set_alt(std::env::var("C2LY_ALT_URL").ok().filter(|a| !a.is_empty()).or_else(|| from_invite.as_ref().and_then(|i| i.alt.clone())));
    let url = std::env::var("C2LY_URL")
        .ok()
        .or_else(|| from_invite.as_ref().map(|i| i.url.clone()))
        .unwrap_or_else(|| "ws://127.0.0.1:8799".to_string());

    let root = std::env::var("C2LY_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join(format!("c2ly-{}", std::process::id())));
    std::fs::create_dir_all(&root)?;
    let root = c2ly_core::plain_path(std::fs::canonicalize(&root)?);

    // Seed the demo image if the workspace has none.
    let img = root.join("workspace.png");
    if !img.exists() {
        let bytes = base64::engine::general_purpose::STANDARD.decode(SEED_PNG_B64)?;
        std::fs::write(&img, bytes)?;
        println!("client: seeded demo image at {}", img.display());
    }

    c2ly_core::mcp::configure(c2ly_core::mcp::from_env()).await;
    // Other project folders conversations may work in (comma-separated).
    if let Ok(list) = std::env::var("C2LY_FOLDERS") {
        c2ly_core::folders::set(&list.split(',').map(str::to_string).collect::<Vec<_>>());
    }
    let consent = c2ly_core::consent::Consent::from_env();
    if consent.mode() != c2ly_core::consent::Mode::Skip {
        println!("client: asking before {} (C2LY_CONSENT)", match consent.mode() {
            c2ly_core::consent::Mode::AskExec => "commands",
            _ => "commands and file writes",
        });
        consent.set_asker(terminal_asker());
    }

    // C2LY_PERSIST=1 runs the persistent supervisor (reconnects after each session);
    // otherwise a single session, which keeps the smoke tests simple.
    if std::env::var("C2LY_PERSIST").as_deref() == Ok("1") {
        println!("client: persistent mode (Ctrl-C to quit)");
        let ctl = c2ly_core::supervisor::Control::new();
        if std::env::var("C2LY_CHAT").as_deref() == Ok("1") {
            let current = chat_terminal();
            let log = move |l: String| chat_print(&current, l);
            c2ly_core::supervisor::run_device_loop(&url, invite, root, ctl, consent, &log).await;
        } else {
            c2ly_core::supervisor::run_device_loop(&url, invite, root, ctl, consent, &|l| if !l.starts_with("activity:") { println!("{l}") })
                .await;
        }
    } else {
        let served = c2ly_core::run_m2(&url, invite, root.clone(), consent).await?;
        println!("client ok: served {served} device calls; root = {}", root.display());
    }
    Ok(())
}

type Current = std::sync::Arc<std::sync::Mutex<Option<String>>>;

/// Where a new conversation runs (`C2LY_PLACE=computer`: on this computer; else in the
/// cloud container, C2 Cloud).
fn place() -> Option<String> {
    std::env::var("C2LY_PLACE").ok().filter(|p| !p.is_empty())
}

/// The assistant a new conversation runs with (`C2LY_AGENT=codex`), on this computer or in
/// the cloud container (`C2LY_PLACE`); unset: Claude Code.
fn agent() -> Option<String> {
    std::env::var("C2LY_AGENT").ok().filter(|a| !a.is_empty())
}

/// The model to ask for in chat mode (`C2LY_CHAT_MODEL`), else the account's default.
fn model() -> Option<String> {
    std::env::var("C2LY_CHAT_MODEL").ok().filter(|m| !m.is_empty())
}

/// Read conversation commands from stdin; returns the current conversation's id cell.
fn chat_terminal() -> Current {
    use c2ly_core::chat::send;
    use c2ly_protocol::ClientMsg;
    let current: Current = Default::default();
    let cur = current.clone();
    // For what a command has to wait on (opening a local port).
    let rt = tokio::runtime::Handle::try_current().ok();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            let line = line.trim().to_string();
            let session = cur.lock().unwrap().clone();
            let msg = match line.split_once(' ').unwrap_or((line.as_str(), "")) {
                ("", _) => continue,
                ("/new", text) => ClientMsg::ChatSend { session: None, text: text.to_string(), model: model(), effort: None, images: vec![], folder: None, plan: None, place: place(), ask: None, agent: agent(), id: None },
                ("/stop", _) => {
                    // Here first, whatever the line; then the server, or later when it is reached.
                    let session = session.unwrap_or_default();
                    let (here, told) = c2ly_core::stop_now(&session, false);
                    if !told {
                        eprintln!("{}", if here.is_some() { "[stopped on this computer; the server is told once it is reached]" } else { "[not sent: not connected to the server]" });
                    }
                    continue;
                }
                ("/list", _) => ClientMsg::ChatList,
                ("/history", _) => ClientMsg::ChatHistory { session: session.unwrap_or_default(), before: None, live: true },
                // Any request as the protocol's JSON, for testing: /raw {"t":"settings_get"}
                ("/raw", json) => match serde_json::from_str::<ClientMsg>(json) {
                    Ok(m) => m,
                    Err(e) => {
                        eprintln!("[bad request: {e}]");
                        continue;
                    }
                },
                ("/use", id) => {
                    *cur.lock().unwrap() = Some(id.trim().to_string());
                    continue;
                }
                ("/cloud", _) => ClientMsg::CloudGet,
                // C2 Cloud: all of this account's own data in one file, written to the
                // current folder.
                ("/export", arg) => ClientMsg::ExportMine { work: arg.trim() == "work", id: None },
                // C2 Cloud: an export file brought back into this account, in parts.
                ("/import", path) => {
                    use base64::Engine as _;
                    match std::fs::read(path.trim()) {
                        Ok(bytes) if bytes.is_empty() => eprintln!("[import: the file is empty]"),
                        Ok(bytes) => {
                            let id = request_id("i");
                            let parts: Vec<&[u8]> = bytes.chunks(512 * 1024).collect();
                            let n = parts.len();
                            for (seq, p) in parts.into_iter().enumerate() {
                                let msg = ClientMsg::ImportChunk { id: id.clone(), seq: seq as u32, data: base64::engine::general_purpose::STANDARD.encode(p), last: seq + 1 == n };
                                if let Err(e) = c2ly_core::chat::send(msg) {
                                    eprintln!("[import not sent: {e}]");
                                    break;
                                }
                            }
                        }
                        Err(e) => eprintln!("[import: {e}]"),
                    }
                    continue;
                }
                // Terminal mode: /term [conversation] opens Claude Code, /term <id> attaches
                // again; /tin <text> types it and Enter, /tkey <name> a key, /tclose ends it.
                ("/term", arg) => {
                    let arg = arg.trim();
                    let (term, session) = if arg.len() == 36 || arg.is_empty() { (String::new(), arg.to_string()) } else { (arg.to_string(), String::new()) };
                    ClientMsg::TermOpen { id: request_id("t"), term, session, cols: 120, rows: 40 }
                }
                ("/tlist", _) => ClientMsg::TermList,
                ("/tin", text) => ClientMsg::TermInput { term: current_term(), data: format!("{text}\r") },
                ("/tkey", key) => ClientMsg::TermInput {
                    term: current_term(),
                    data: match key.trim() {
                        "enter" => "\r", "esc" => "\x1b", "up" => "\x1b[A", "down" => "\x1b[B", "tab" => "\t", "ctrl-c" => "\x03", "ctrl-d" => "\x04",
                        other => other,
                    }
                    .to_string(),
                },
                ("/tclose", _) => ClientMsg::TermClose { term: current_term() },
                // A port of the cloud computer on this computer's loopback.
                ("/fwd", arg) => {
                    let mut ports = arg.split_whitespace().map(|p| p.parse::<u16>());
                    match (ports.next(), ports.next()) {
                        (None, _) => println!("[ports: {}]", c2ly_core::forward::list()),
                        (Some(Ok(remote)), local) => match rt.as_ref().ok_or_else(|| anyhow::anyhow!("not available here")).and_then(|rt| rt.block_on(c2ly_core::forward::start(remote, local.and_then(|l| l.ok())))) {
                            Ok(port) => println!("[port {remote} of the cloud computer: http://127.0.0.1:{port}]"),
                            Err(e) => eprintln!("[fwd: {e}]"),
                        },
                        _ => eprintln!("[fwd: /fwd <port> [local port]]"),
                    }
                    continue;
                }
                ("/unfwd", arg) => {
                    match arg.trim().parse::<u16>() {
                        Ok(local) if c2ly_core::forward::stop(local) => println!("[port {local} closed here]"),
                        _ => eprintln!("[unfwd: no such local port]"),
                    }
                    continue;
                }
                ("/ls", path) => {
                    match list_files(path.trim()) {
                        Ok(lines) => lines.iter().for_each(|l| println!("{l}")),
                        Err(e) => eprintln!("[not listed: {e}]"),
                    }
                    continue;
                }
                ("/rm", path) => {
                    let id = request_id("r");
                    match ask_files(ClientMsg::FileRemove { id: id.clone(), path: path.trim().to_string() }, &id, "file_removed", None) {
                        Ok(v) => println!("[removed: {}{}]", v["path"].as_str().unwrap_or(""), if v["dir"] == true { "/" } else { "" }),
                        Err(e) => eprintln!("[not removed: {e}]"),
                    }
                    continue;
                }
                ("/undo", rest) => {
                    let mut it = rest.split_whitespace();
                    let (session, step) = (it.next().unwrap_or("").to_string(), it.next().unwrap_or("").to_string());
                    let id = request_id("u");
                    match ask(ClientMsg::CloudUndo { id: id.clone(), session, step }, &id, "undo_done", None, 1, 30) {
                        Ok(v) => println!("[undone: {} ({})]", v["path"].as_str().unwrap_or(""), v["done"].as_str().unwrap_or("")),
                        Err(e) => eprintln!("[not undone: {e}]"),
                    }
                    continue;
                }
                ("/sh", command) => {
                    let id = request_id("s");
                    match ask(ClientMsg::ShellRun { id: id.clone(), command: command.trim().to_string() }, &id, "shell_done", None, 1, 140) {
                        Ok(v) if v["error"].is_string() => eprintln!("[not run: {}]", v["error"].as_str().unwrap_or("")),
                        Ok(v) => println!("{}[exit {}{}{}]", v["out"].as_str().unwrap_or(""), v["code"], if v["timed_out"] == true { ", ended after the time limit" } else { "" }, if v["cut"] == true { ", output cut" } else { "" }),
                        Err(e) => eprintln!("[not run: {e}]"),
                    }
                    continue;
                }
                ("/move", id) => {
                    match move_conv(id.trim()) {
                        Ok(at) => println!("[moved: {at}]"),
                        Err(e) => eprintln!("[not moved: {e}]"),
                    }
                    continue;
                }
                ("/back", id) => {
                    match back_conv(id.trim()) {
                        Ok(at) => println!("[back: {at}]"),
                        Err(e) => eprintln!("[not back: {e}]"),
                    }
                    continue;
                }
                ("/get", path) => {
                    match get_file(path.trim()) {
                        Ok(at) => println!("[fetched: {at}]"),
                        Err(e) => eprintln!("[not fetched: {e}]"),
                    }
                    continue;
                }
                // One file at a time, like the desktop app: the next line is read when it is over.
                ("/put", path) => {
                    match put_file(path.trim()) {
                        Ok(at) => println!("[sent: {at}]"),
                        Err(e) => eprintln!("[not sent: {e}]"),
                    }
                    continue;
                }
                _ => ClientMsg::ChatSend { session, text: line.clone(), model: model(), effort: None, images: vec![], folder: None, plan: None, place: place(), ask: None, agent: agent(), id: None },
            };
            if let Err(e) = send(msg) {
                eprintln!("[not sent: {e}]");
            }
        }
    });
    current
}

/// Where the server's answers about the file being sent go (`/put`).
static FILE_ANSWERS: std::sync::Mutex<Option<std::sync::mpsc::Sender<(String, serde_json::Value)>>> = std::sync::Mutex::new(None);

/// Send a file of this computer into the owner's cloud container, the way the desktop
/// app does: parts of 512 KB, each with its SHA-256, each answered before the next
/// leaves, and sent again when no answer comes. Returns where the file is, beneath the
/// container's work folder.
fn put_file(path: &str) -> Result<String> {
    use c2ly_protocol::ClientMsg;
    use sha2::Digest;
    use std::io::Read;
    const PART: usize = 512 * 1024;
    let mut file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let id = format!("c{:x}{:x}", now, std::process::id());
    let (tx, rx) = std::sync::mpsc::channel();
    *FILE_ANSWERS.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
    let (mut sent, mut seq) = (0u64, 0u32);
    loop {
        let mut part = vec![0u8; PART];
        let mut n = 0;
        while n < PART {
            match file.read(&mut part[n..])? {
                0 => break,
                k => n += k,
            }
        }
        part.truncate(n);
        let last = sent + n as u64 >= size;
        let msg = ClientMsg::FilePut {
            id: id.clone(),
            seq,
            data: base64::engine::general_purpose::STANDARD.encode(&part),
            sum: sha2::Sha256::digest(&part).iter().map(|b| format!("{b:02x}")).collect(),
            last,
            name: if seq == 0 { name.clone() } else { String::new() },
            size: if seq == 0 { size } else { 0 },
        };
        let mut answer = None;
        for attempt in 0..8 {
            if attempt > 0 {
                std::thread::sleep(std::time::Duration::from_secs(3));
            }
            if c2ly_core::chat::send(msg.clone()).is_err() {
                continue; // not connected just now: the same part again
            }
            let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while let Ok((kind, v)) = rx.recv_timeout(until.saturating_duration_since(std::time::Instant::now())) {
                if v["id"] != id.as_str() || (kind == "file_part" && v["seq"] != seq) {
                    continue; // an answer to something else
                }
                answer = Some((kind, v));
                break;
            }
            if answer.is_some() {
                break;
            }
        }
        let Some((kind, v)) = answer else {
            let _ = c2ly_core::chat::send(ClientMsg::FileCancel { id });
            anyhow::bail!("the server did not answer");
        };
        match kind.as_str() {
            "file_done" => return Ok(format!("{} ({} bytes)", v["path"].as_str().unwrap_or(""), v["size"])),
            "file_error" => anyhow::bail!("{}", v["error"].as_str().unwrap_or("refused")),
            _ if last => anyhow::bail!("the file is not the size it was said to be"),
            _ => {}
        }
        sent += n as u64;
        seq += 1;
    }
}

/// One request about the container's files and its answer of kind `kind`, asked again
/// when none comes (the server keeps nothing between two requests).
fn ask_files(msg: c2ly_protocol::ClientMsg, id: &str, kind: &str, offset: Option<u64>) -> Result<serde_json::Value> {
    ask(msg, id, kind, offset, 8, 30)
}

/// The same, asked `attempts` times and waited for `secs` each time: once only for what
/// must not be done twice (a command).
fn ask(msg: c2ly_protocol::ClientMsg, id: &str, kind: &str, offset: Option<u64>, attempts: u32, secs: u64) -> Result<serde_json::Value> {
    let (tx, rx) = std::sync::mpsc::channel();
    *FILE_ANSWERS.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
    for attempt in 0..attempts {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        if c2ly_core::chat::send(msg.clone()).is_err() {
            continue;
        }
        let until = std::time::Instant::now() + std::time::Duration::from_secs(secs);
        while let Ok((k, v)) = rx.recv_timeout(until.saturating_duration_since(std::time::Instant::now())) {
            if v["id"] != id {
                continue;
            }
            if k == "file_error" || k == "undo_error" {
                anyhow::bail!("{}", v["error"].as_str().unwrap_or("refused"));
            }
            if k == kind && offset.is_none_or(|o| v["offset"] == o) {
                return Ok(v);
            }
        }
    }
    anyhow::bail!("the server did not answer")
}

/// The terminal the /tin, /tkey and /tclose commands go to: the last one opened.
static TERM: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

fn current_term() -> String {
    TERM.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn request_id(prefix: &str) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{prefix}{:x}{:x}", now, std::process::id())
}

/// What is in a folder of the container's work folder, a line per name.
fn list_files(path: &str) -> Result<Vec<String>> {
    let id = request_id("l");
    let v = ask_files(c2ly_protocol::ClientMsg::FileList { id: id.clone(), path: path.to_string() }, &id, "file_list", None)?;
    let mut lines: Vec<String> = v["entries"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| if e["dir"] == true { format!("[dir ] {}/", e["name"].as_str().unwrap_or("")) } else { format!("[file] {} ({} bytes)", e["name"].as_str().unwrap_or(""), e["size"]) })
        .collect();
    if v["more"] == true {
        lines.push("[more names than are shown]".into());
    }
    if lines.is_empty() {
        lines.push("[empty]".into());
    }
    Ok(lines)
}

/// Fetch a file of the container's work folder into the current folder, part by part,
/// each checked against its SHA-256; nothing that is there is overwritten.
fn get_file(path: &str) -> Result<String> {
    use base64::Engine;
    use sha2::Digest;
    use std::io::Write;
    let name = path.rsplit('/').next().unwrap_or("").trim_start_matches('.');
    if name.is_empty() || name.contains(['\\', ':']) {
        anyhow::bail!("name the file to fetch");
    }
    let id = request_id("d");
    let mut out: Option<std::fs::File> = None;
    let (mut offset, mut seen) = (0u64, None);
    let done = loop {
        let v = match ask_files(c2ly_protocol::ClientMsg::FileGet { id: id.clone(), path: path.to_string(), offset }, &id, "file_data", Some(offset)) {
            Ok(v) => v,
            Err(e) => break Err(e),
        };
        let part = base64::engine::general_purpose::STANDARD.decode(v["data"].as_str().unwrap_or(""))?;
        let sum: String = sha2::Sha256::digest(&part).iter().map(|b| format!("{b:02x}")).collect();
        let now = (v["size"].clone(), v["at"].clone());
        if v["sum"] != sum.as_str() {
            break Err(anyhow::anyhow!("a part arrived damaged"));
        }
        if seen.as_ref().is_some_and(|s| *s != now) {
            break Err(anyhow::anyhow!("the file changed while it was being read"));
        }
        seen = Some(now);
        if out.is_none() {
            out = Some(std::fs::OpenOptions::new().write(true).create_new(true).open(name)?);
        }
        if let Some(f) = out.as_mut() {
            f.write_all(&part)?;
        }
        offset += part.len() as u64;
        if v["last"] == true {
            break Ok(format!("{name} ({offset} bytes)"));
        }
        if part.is_empty() {
            break Err(anyhow::anyhow!("the file changed while it was being read"));
        }
    };
    if done.is_err() && out.is_some() {
        let _ = std::fs::remove_file(name);
    }
    done
}

/// One request about a conversation that moves, and its answer of kind `kind` (or the
/// kinds in `also`), asked again when none comes.
fn ask_conv(msg: c2ly_protocol::ClientMsg, session: &str, kinds: &[&str], offset: Option<u64>) -> Result<(String, serde_json::Value)> {
    let (tx, rx) = std::sync::mpsc::channel();
    *FILE_ANSWERS.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
    for attempt in 0..8 {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_secs(3));
        }
        if c2ly_core::chat::send(msg.clone()).is_err() {
            continue;
        }
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while let Ok((k, v)) = rx.recv_timeout(until.saturating_duration_since(std::time::Instant::now())) {
            if v["session"] != session {
                continue;
            }
            if k == "conv_error" {
                anyhow::bail!("{}", v["error"].as_str().unwrap_or("refused"));
            }
            if kinds.contains(&k.as_str()) && offset.is_none_or(|o| k != "conv_data" || v["offset"] == o) {
                return Ok((k, v));
            }
        }
    }
    anyhow::bail!("the server did not answer")
}

fn sha_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn conv_file(session: &str) -> Result<String> {
    if session.len() != 36 || !session.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        anyhow::bail!("name the conversation by its id");
    }
    Ok(format!("{session}.c2conv"))
}

/// A finished conversation leaves the server for a file in the current folder: the
/// package is pulled part by part, written and synced, read again from disk, and only
/// the SHA-256 of what the disk holds is told to the server, which then removes it.
fn move_conv(session: &str) -> Result<String> {
    use base64::Engine;
    use c2ly_protocol::ClientMsg;
    use std::io::Write;
    let name = conv_file(session)?;
    let s = session.to_string();
    let (_, made) = ask_conv(ClientMsg::ConvMove { session: s.clone() }, session, &["conv_ready"], None)?;
    let part = format!("{name}.part");
    let pulled = (|| -> Result<()> {
        let mut out = std::fs::File::create(&part)?;
        let mut offset = 0u64;
        loop {
            let (_, v) = ask_conv(ClientMsg::ConvGet { session: s.clone(), offset }, session, &["conv_data"], Some(offset))?;
            let bytes = base64::engine::general_purpose::STANDARD.decode(v["data"].as_str().unwrap_or(""))?;
            if v["sum"] != sha_hex(&bytes).as_str() {
                anyhow::bail!("a part arrived damaged");
            }
            out.write_all(&bytes)?;
            offset += bytes.len() as u64;
            if v["last"] == true {
                break;
            }
            if bytes.is_empty() {
                anyhow::bail!("the package ended early");
            }
        }
        out.sync_all()?;
        Ok(())
    })();
    if let Err(e) = pulled {
        let _ = std::fs::remove_file(&part);
        let _ = c2ly_core::chat::send(ClientMsg::ConvCancel { session: s });
        return Err(e);
    }
    std::fs::rename(&part, &name)?;
    // What the disk holds now, not what passed through memory.
    let held = std::fs::read(&name)?;
    let digest = sha_hex(&held);
    if made["digest"] != digest.as_str() || made["size"] != held.len() as u64 {
        let _ = std::fs::remove_file(&name);
        let _ = c2ly_core::chat::send(ClientMsg::ConvCancel { session: s });
        anyhow::bail!("what was written is not what the server sent; nothing was removed from the server");
    }
    ask_conv(ClientMsg::ConvStored { session: s, digest }, session, &["conv_cleared"], None)?;
    Ok(format!("{name} ({} bytes); it is no longer on the server", held.len()))
}

/// The conversation goes back to the server from its file in the current folder; the
/// file is removed once the server has it again.
fn back_conv(session: &str) -> Result<String> {
    use base64::Engine;
    use c2ly_protocol::ClientMsg;
    const PART: usize = 512 * 1024;
    let name = conv_file(session)?;
    let held = std::fs::read(&name)?;
    let mut offset = 0usize;
    loop {
        let end = (offset + PART).min(held.len());
        let bytes = &held[offset..end];
        let msg = ClientMsg::ConvPut {
            session: session.to_string(),
            offset: offset as u64,
            data: base64::engine::general_purpose::STANDARD.encode(bytes),
            sum: sha_hex(bytes),
            last: end == held.len(),
        };
        let (kind, v) = ask_conv(msg, session, &["conv_part", "conv_back"], None)?;
        if kind == "conv_back" {
            break;
        }
        // Where the server wants the next part: after this one, or earlier if one was lost.
        offset = v["next"].as_u64().unwrap_or(end as u64).min(held.len() as u64) as usize;
    }
    std::fs::remove_file(&name)?;
    Ok(format!("{session} is on the server again"))
}

/// Print a log line; conversation lines as a readable transcript.
fn chat_print(current: &Current, line: String) {
    use std::io::Write;
    if line.starts_with("activity:") || line.starts_with("endpoint:") {
        return; // the app's side panel; the transcript already shows each call
    }
    let Some(json) = line.strip_prefix("chat:") else {
        println!("{line}");
        return;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return };
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let cut = |t: String| if t.chars().count() > 160 { t.chars().take(160).collect::<String>() + "…" } else { t };
    match (s("t").as_str(), s("kind").as_str()) {
        ("event", "delta") => print!("{}", s("text")),
        ("event", "text") => println!(),
        ("event", "created") => {
            *current.lock().unwrap() = Some(s("session"));
            println!("[conversation {}: {}]", s("session"), s("text"));
        }
        ("event", "user") => println!("> {}", s("text")),
        ("event", "status") => println!("[{}]", s("text")),
        ("event", "tool_call") => println!("  -> {}", cut(s("text"))),
        ("event", "tool_result") => println!("     ok: {}", cut(s("text"))),
        ("event", "tool_error") => println!("     failed: {}", cut(s("text"))),
        ("event", kind @ ("file_part" | "file_done" | "file_error" | "file_list" | "skill_list" | "file_data" | "file_removed" | "shell_done" | "undo_done" | "undo_error" | "conv_ready" | "conv_data" | "conv_cleared" | "conv_cancelled" | "conv_part" | "conv_back" | "conv_error")) => {
            let answer = serde_json::from_str(&s("text")).unwrap_or_default();
            if let Some(tx) = FILE_ANSWERS.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                let _ = tx.send((kind.to_string(), answer));
            }
        }
        ("event", "term_out") => {
            // What the terminal draws, as it is; with C2LY_TERM_LOG, into that file instead.
            let body: serde_json::Value = serde_json::from_str(&s("text")).unwrap_or_default();
            let data = base64::engine::general_purpose::STANDARD.decode(body["data"].as_str().unwrap_or("")).unwrap_or_default();
            match std::env::var("C2LY_TERM_LOG") {
                Ok(path) if !path.is_empty() => {
                    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                        let _ = f.write_all(&data);
                    }
                }
                _ => {
                    let _ = std::io::stdout().write_all(&data);
                }
            }
        }
        ("event", kind @ ("term_opened" | "term_exit" | "term_error" | "term_list" | "term_moved")) => {
            let body: serde_json::Value = serde_json::from_str(&s("text")).unwrap_or_default();
            if kind == "term_opened" {
                *TERM.lock().unwrap_or_else(|e| e.into_inner()) = body["term"].as_str().unwrap_or("").to_string();
            }
            println!("[{kind}] {body}");
        }
        ("event", "export_chunk") => {
            // The parts of an export, appended to the file of that name here.
            let c: serde_json::Value = serde_json::from_str(&s("text")).unwrap_or_default();
            let name = c["name"].as_str().unwrap_or("");
            let data = base64::engine::general_purpose::STANDARD.decode(c["data"].as_str().unwrap_or("")).unwrap_or_default();
            if name.is_empty() || name.contains('/') || name.contains('\\') || name.starts_with('.') {
                println!("[export_error] the server named no proper file");
            } else {
                let first = c["seq"] == 0;
                let f = std::fs::OpenOptions::new().create(true).write(true).append(!first).truncate(first).open(name);
                match f.and_then(|mut f| f.write_all(&data)) {
                    Ok(()) if c["last"] == true => println!("[exported] {name} ({} bytes)", c["size"]),
                    Ok(()) => {}
                    Err(e) => println!("[export_error] {name}: {e}"),
                }
            }
        }
        // Between the app and the server: a message's number.
        ("event", "accepted" | "refused") => {}
        ("event", kind) => println!("[{kind}] {}", s("text")),
        ("sessions", _) => {
            for c in v["sessions"].as_array().into_iter().flatten() {
                let run = if c["running"] == true { " (running)" } else { "" };
                println!("[session {} {}{run}]", c["id"].as_str().unwrap_or(""), c["title"].as_str().unwrap_or(""));
            }
        }
        (t @ ("settings" | "instructions" | "account" | "cloud" | "plugins" | "memory" | "agents"), _) => println!("[{t}] {}", json),
        ("history", _) => {
            for e in v["events"].as_array().into_iter().flatten() {
                println!("[history {}] {}", e["kind"].as_str().unwrap_or(""), cut(e["text"].as_str().unwrap_or("").to_string()));
            }
        }
        _ => {}
    }
    let _ = std::io::stdout().flush();
}

/// Answer consent questions on this terminal: one `y` allows the call, anything else
/// (or a closed stdin) refuses it.
fn terminal_asker() -> tokio::sync::mpsc::UnboundedSender<c2ly_core::consent::Ask> {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<c2ly_core::consent::Ask>();
    tokio::spawn(async move {
        while let Some(ask) = rx.recv().await {
            let prompt = format!("allow {}: {} ? [y/N] ", ask.tool, ask.summary);
            let yes = tokio::task::spawn_blocking(move || {
                use std::io::Write;
                eprint!("{prompt}");
                let _ = std::io::stderr().flush();
                let mut line = String::new();
                std::io::stdin().read_line(&mut line).map(|_| line.trim().eq_ignore_ascii_case("y"))
            })
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or(false);
            let _ = ask.reply.send(yes);
        }
    });
    tx
}

fn release(args: &[String]) -> Result<()> {
    use c2ly_core::update;
    let arg = |i: usize| args.get(i).map(String::as_str);
    match (arg(0), arg(1), arg(2)) {
        (Some("keygen"), Some(keyfile), None) => {
            if std::path::Path::new(keyfile).exists() {
                anyhow::bail!("{keyfile} exists; refusing to overwrite a release key");
            }
            let (seed, public) = update::keygen();
            write_private(keyfile, &seed)?;
            println!("release key written to {keyfile} (keep it offline)");
            println!("public key — build clients with C2LY_RELEASE_PUBKEY={public}");
        }
        (Some("sign"), Some(keyfile), Some(manifest)) => {
            let text = std::fs::read_to_string(manifest)?;
            let m = update::verify_shape(&text)?;
            let sig = update::sign(&std::fs::read_to_string(keyfile)?, text.as_bytes())?;
            std::fs::write(format!("{manifest}.sig"), format!("{sig}\n"))?;
            println!("signed {} for {} platform(s) -> {manifest}.sig", m.version, m.artifacts.len());
        }
        (Some("verify"), Some(manifest), Some(public)) => {
            let text = std::fs::read_to_string(manifest)?;
            let sig = std::fs::read_to_string(format!("{manifest}.sig"))?;
            let m = update::verify(&text, &sig, public)?;
            println!("signature ok: release {} (protocol {})", m.version, m.protocol);
            if let Some(file) = arg(3) {
                let art = m
                    .for_this_platform()
                    .ok_or_else(|| anyhow::anyhow!("no artifact for {}", update::platform()))?;
                let got = update::sha256_file(std::path::Path::new(file))?;
                anyhow::ensure!(got.eq_ignore_ascii_case(&art.sha256), "SHA-256 mismatch: {got}");
                println!("{file} matches the {} artifact", art.platform);
            }
        }
        _ => anyhow::bail!(
            "usage: release keygen <keyfile> | release sign <keyfile> <manifest> | \
             release verify <manifest> <pubkey> [file]"
        ),
    }
    Ok(())
}

/// Write a secret readable only by its owner where the OS supports it.
fn write_private(path: &str, contents: &str) -> Result<()> {
    std::fs::write(path, contents)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_setting_of_this_program_is_known_by_its_name() {
        assert!(super::told("C2LY_URL", false) && super::told("c2ly_url", true));
        assert!(!super::told("c2ly_url", false) && !super::told("PATH", true));
    }
}
