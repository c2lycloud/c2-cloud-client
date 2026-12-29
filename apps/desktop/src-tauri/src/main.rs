//! C2LY Desk — Tauri v2 device client (M5 + M7.4).
//!
//! A "pure device" end: the user logs in once, and the app stays online — reconnecting
//! on its own after each session — so the cloud can drive this machine when needed. The
//! user can pause it (holds no connection while paused) or stop it. All logic is in
//! `c2ly-core`; this binary bridges the UI to the supervisor loop and streams its log /
//! status lines to the window.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod bridge;
mod terminal;
mod vscode;

use c2ly_core::consent::{Ask, Consent, Mode};
use c2ly_core::supervisor::{run_device_loop, Control};
use c2ly_protocol::ClientMsg;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, State};
use tokio::sync::{mpsc, oneshot};

struct AppState {
    ctl: Mutex<Option<Arc<Control>>>,
    // Which calls ask the user first; the window can change it at any time.
    consent: Arc<Consent>,
    // Questions shown in the window and waiting for Allow/Deny, by id.
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<bool>>>>,
    keep_running: std::sync::atomic::AtomicBool,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            ctl: Mutex::new(None),
            consent: Consent::new(Mode::Skip),
            pending: Arc::new(Mutex::new(HashMap::new())),
            keep_running: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

/// Where a conversation without a project folder keeps its files. A folder that stays and
/// that the customer can find: the temporary folder is emptied by the system, and with it
/// what was put there for Claude. Named after the app ("C2 Cloud", or a test build's own name).
fn own_folder(app: &AppHandle) -> PathBuf {
    let name = app.package_info().name.clone();
    app.path().home_dir().map(|h| h.join(name)).unwrap_or_else(|_| std::env::temp_dir().join("c2ly-cloud"))
}

/// The same for the window: it shows and opens what was written there.
#[tauri::command]
fn default_folder(app: AppHandle) -> String {
    own_folder(&app).to_string_lossy().to_string()
}

/// Start (or restart) the persistent device loop.
#[tauri::command]
#[allow(clippy::too_many_arguments)] // the window's arguments, as Tauri passes them
fn start(
    app: AppHandle,
    state: State<'_, AppState>,
    url: String,
    invite: String,
    root: String,
    pin: String,
    wait: Option<u64>,
    profile: Option<String>,
    alt: Option<String>,
    proxy: Option<String>,
) -> Result<String, String> {
    c2ly_core::set_proxy(proxy);
    c2ly_core::tls::set_pin(Some(pin.trim().to_string()));
    c2ly_core::set_alt(alt.filter(|a| !a.trim().is_empty()));
    c2ly_core::identity::set_profile(profile.as_deref().unwrap_or(""));
    if let Some(secs) = wait {
        c2ly_core::set_connect_timeout(secs);
    }
    {
        let slot = state.ctl.lock().unwrap();
        if let Some(c) = slot.as_ref() {
            if !c.is_stopped() {
                return Err("already running — stop first".into());
            }
        }
    }

    let invite = {
        let t = invite.trim();
        if t.is_empty() { None } else { Some(t.to_string()) }
    };
    let root = if root.trim().is_empty() {
        own_folder(&app)
    } else {
        PathBuf::from(root.trim())
    };
    std::fs::create_dir_all(&root).map_err(|e| format!("create root: {e}"))?;
    let root = std::fs::canonicalize(&root).map_err(|e| format!("canonicalize root: {e}"))?;
    let root = c2ly_core::plain_path(root);
    // Where what it writes without a project folder is, until the next start: for the window.
    let at = root.to_string_lossy().to_string();

    let ctl = Control::new();
    *state.ctl.lock().unwrap() = Some(ctl.clone());

    let link = bridge::begin();

    let app2 = app.clone();
    let mine = ctl.clone();
    let logger = move |line: String| {
        // Of the connection: told only while it is the one in use. What one that a newer one
        // replaced (disconnect, then connect again, or another account) still says, its late
        // "stopped", its employee's name, figures or conversations, must not land on the account
        // that took over; and one that was told to stop has only to say that it did.
        const OF_THE_LINK: [(&str, &str); 7] = [
            ("status:", "c2ly-status"),
            ("usage:", "c2ly-usage"),
            ("chat:", "c2ly-chat"),
            ("member:", "c2ly-member"),
            ("endpoint:", "c2ly-endpoint"),
            ("policy:", "c2ly-policy"),
            // The proxy the link about to be told of goes through: for the window alone.
            ("proxy:", "c2ly-proxy"),
        ];
        if let Some((rest, name)) = OF_THE_LINK.iter().find_map(|(p, name)| Some((line.strip_prefix(p)?, *name))) {
            if line == "status:stopped" || !mine.is_stopped() {
                bridge::emit_of(&app2, link, name, rest, bridge::for_the_window(name, rest));
            }
        } else if let Some(rest) = line.strip_prefix("activity:") {
            bridge::emit(&app2, "c2ly-activity", rest.to_string());
        } else if let Some(rest) = line.strip_prefix("update:{") {
            bridge::emit(&app2, "c2ly-update", format!("{{{rest}"));
        } else {
            bridge::emit(&app2, "c2ly-log", line);
        }
    };

    let consent = state.consent.clone();
    tauri::async_runtime::spawn(async move {
        run_device_loop(&url, invite, root, ctl, consent, &logger).await;
    });
    Ok(at)
}

/// Choose which calls ask first: "skip" (none), "exec" (commands) or "all" (commands
/// and file writes).
#[tauri::command]
fn set_consent(state: State<'_, AppState>, mode: String) -> Result<(), String> {
    let m = Mode::parse(&mode).ok_or_else(|| format!("unknown permission mode {mode:?}"))?;
    state.consent.set_mode(m);
    Ok(())
}

/// Unattended: calls that would ask are refused at once (see c2ly_core::consent).
#[tauri::command]
fn set_consent_deny(state: State<'_, AppState>, on: bool) {
    state.consent.set_deny(on);
}

/// The owner's switch: Claude may use the mouse and keyboard (each action still asks).
/// Switching it off also ends an "allowed for a while".
#[tauri::command]
fn set_desktop(state: State<'_, AppState>, on: bool) {
    c2ly_core::desktop::set_enabled(on);
    if !on {
        state.consent.trust_desktop(std::time::Duration::ZERO);
    }
}

/// The owner's switch: Claude writes only inside the working folder, whatever the
/// administrator allows.
#[tauri::command]
fn set_writes_in_folder(on: bool) {
    c2ly_core::device::set_writes_in_folder(on);
}

/// A new Git worktree of the repository holding `root`, for a conversation of its own.
#[tauri::command]
async fn new_worktree(root: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || c2ly_core::folders::new_worktree(&root))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// The invite or seat card the Windows installer was downloaded with (its file name,
/// written by the installer beside the app's settings), once: the file goes once read.
#[tauri::command]
fn installer_code(app: AppHandle) -> Option<String> {
    let path = app.path().app_config_dir().ok()?.join("installer-name.txt");
    let name = std::fs::read_to_string(&path).ok()?;
    let _ = std::fs::remove_file(&path);
    c2ly_core::join_code_in_name(name.trim())
}

/// Whether the project's own Claude Code hooks (.claude/settings.json) run on this computer.
#[tauri::command]
fn set_hooks(on: bool) {
    c2ly_core::hooks::set_enabled(on);
}

/// The device owner's own switch: whether the agent's commands may go online. Both this
/// and the administrator's switch must allow it.
#[tauri::command]
fn set_network(allowed: bool) {
    c2ly_core::sandbox::set_local_network(allowed);
}

/// Any request of the window to the server (conversations, Claude Code settings,
/// instructions, sign-in), as the protocol's JSON.
#[tauri::command]
fn control(msg: serde_json::Value) -> Result<(), String> {
    let msg: ClientMsg = serde_json::from_value(msg).map_err(|e| format!("bad request: {e}"))?;
    c2ly_core::chat::send(msg).map_err(|e| e.to_string())
}

/// C2 Cloud: a port of the cloud computer opened on this computer's loopback
/// (c2ly_core::forward). The local port it listens on.
#[tauri::command]
async fn port_forward(port: u16, local: Option<u16>) -> Result<u16, String> {
    c2ly_core::forward::start(port, local).await.map_err(|e| e.to_string())
}

#[tauri::command]
fn port_stop(local: u16) -> bool {
    c2ly_core::forward::stop(local)
}

/// The ports open here: `[{local, remote, connections, error}]`.
#[tauri::command]
fn port_list() -> serde_json::Value {
    c2ly_core::forward::list()
}

/// This computer's MCP servers, offered to Claude (see c2ly_core::mcp).
#[tauri::command]
async fn set_mcp(servers: Vec<c2ly_core::mcp::ServerConfig>) {
    c2ly_core::mcp::configure(servers).await;
}

/// Start the configured MCP servers now and report their tools, or why one failed.
#[tauri::command]
async fn test_mcp() -> serde_json::Value {
    c2ly_core::mcp::list().await
}

/// The window's answer to a call made over the local bridge (see `bridge`).
#[tauri::command]
fn bridge_reply(client: u64, id: u64, ok: bool, value: serde_json::Value) {
    bridge::reply(client, id, ok, value);
}

/// The owner's answer, in the window, to a question of the bridge (pairing a program,
/// or a call of one that needs a yes).
#[tauri::command]
fn bridge_answer(ask: u64, allow: bool) {
    bridge::answer(ask, allow);
}

/// The programs paired with the bridge, for the settings.
#[tauri::command]
fn bridge_programs() -> serde_json::Value {
    bridge::programs()
}

/// Remove a paired program: its key stops working and it is disconnected.
#[tauri::command]
fn bridge_forget(id: String) {
    bridge::forget(&id);
}

/// Each MCP server's state (starting, up with its tools, or failed and why).
#[tauri::command]
fn mcp_status() -> serde_json::Value {
    c2ly_core::mcp::status()
}

/// Start one MCP server again now.
#[tauri::command]
async fn mcp_reconnect(name: String) -> serde_json::Value {
    c2ly_core::mcp::reconnect(&name).await
}

/// The MCP servers already set up in Claude Desktop and Claude Code on this computer.
#[tauri::command]
fn import_mcp() -> serde_json::Value {
    c2ly_core::mcp::import_official()
}

/// Download the verified update, put it in place and restart into it.
#[tauri::command]
async fn apply_update(app: AppHandle) -> Result<(), String> {
    let path = c2ly_core::update::download_verified().await.map_err(|e| e.to_string())?;
    c2ly_core::update::install_and_restart(&path).map_err(|e| e.to_string())?;
    app.exit(0);
    Ok(())
}

/// Quit now (the privacy notice was declined).
#[tauri::command]
fn quit_app(app: AppHandle) {
    app.exit(0);
}

/// The project folders the owner has added: conversations may work in these.
#[tauri::command]
fn set_folders(folders: Vec<String>) {
    c2ly_core::folders::set(&folders);
}

/// One directory of a project folder, for the side panel's file tree.
#[tauri::command]
async fn list_dir(root: String, rel: String) -> Result<Vec<(String, bool)>, String> {
    tauri::async_runtime::spawn_blocking(move || c2ly_core::folders::list(&root, &rel))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// Where a path an answer named is in a project folder (see `folders::find`).
#[tauri::command]
async fn find_file(root: String, rel: String, exact: Option<bool>) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || c2ly_core::folders::find(&root, &rel, exact.unwrap_or(false)))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// A text file of a project folder, for the side panel.
#[tauri::command]
async fn read_text(root: String, rel: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || c2ly_core::folders::read(&root, &rel))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// A command the owner typed after `!` in the composer, run in the project folder by
/// their own shell, as in Claude Code's bash mode: `{code, out}` (stdout and stderr
/// together, the end kept when long). Two minutes at most; the folder must be one of
/// theirs.
#[tauri::command]
async fn run_shell(root: String, command: String) -> Result<serde_json::Value, String> {
    const MAX: usize = 30_000;
    let dir = tauri::async_runtime::spawn_blocking(move || c2ly_core::folders::allowed(&root)).await.map_err(|e| e.to_string())?.map_err(|e| e.to_string())?;
    #[cfg(windows)]
    let mut cmd = {
        let mut c = tokio::process::Command::new("cmd");
        c.args(["/C", &command]).creation_flags(c2ly_core::CREATE_NO_WINDOW);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        // A login shell: an app started from the Dock has a bare PATH otherwise.
        let shell = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into());
        let mut c = tokio::process::Command::new(shell);
        c.args(["-lc", &command]);
        c
    };
    cmd.current_dir(&dir).stdin(std::process::Stdio::null()).kill_on_drop(true);
    let out = tokio::time::timeout(std::time::Duration::from_secs(120), cmd.output())
        .await
        .map_err(|_| "stopped after 2 minutes".to_string())?
        .map_err(|e| e.to_string())?;
    let mut text = String::from_utf8_lossy(&out.stdout).to_string();
    let err = String::from_utf8_lossy(&out.stderr);
    if !err.trim().is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&err);
    }
    if text.len() > MAX {
        let mut cut = text.len() - MAX;
        while !text.is_char_boundary(cut) {
            cut += 1;
        }
        text = format!("…\n{}", &text[cut..]);
    }
    Ok(serde_json::json!({ "code": out.status.code(), "out": text }))
}

/// An image dropped on the window, as an attachment `{media_type, data}` (base64).
#[tauri::command]
async fn read_attachment(path: String) -> Result<serde_json::Value, String> {
    let media = match std::path::Path::new(&path).extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        _ => return Err("not an image".into()),
    };
    let bytes = tokio::fs::read(&path).await.map_err(|e| e.to_string())?;
    if bytes.len() > 5 * 1024 * 1024 {
        return Err("larger than 5 MB".into());
    }
    use base64::Engine;
    Ok(serde_json::json!({ "media_type": media, "data": base64::engine::general_purpose::STANDARD.encode(&bytes) }))
}

/// The name a new employee joining with a seat card goes by, for the next sign-in.
#[tauri::command]
fn set_member_name(name: String) {
    let n = name.trim().chars().take(40).collect::<String>();
    *c2ly_core::MEMBER_NAME.lock().unwrap_or_else(|e| e.into_inner()) = (!n.is_empty()).then_some(n);
}

/// How many seats the company's server has free (its public seats.json), if it says.
#[tauri::command]
async fn seats(url: String) -> Option<serde_json::Value> {
    c2ly_core::fetch_json(&url).await
}

/// Undo one of the agent's file changes shown in the panel.
#[tauri::command]
async fn undo_change(root: String, rel: String, old: Option<String>, new: String, edit: bool, all: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || c2ly_core::folders::undo(&root, &rel, old.as_deref(), &new, edit, all))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// Save `text` to a file the owner picks (suggesting `name`); where it went, or none if
/// cancelled.
#[tauri::command]
async fn save_text(app: AppHandle, name: String, text: String) -> Result<Option<String>, String> {
    use tauri_plugin_dialog::DialogExt;
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let (kind, ext) = if name.ends_with(".html") { ("HTML", "html") } else { ("Markdown", "md") };
        app.dialog().file().set_file_name(&name).add_filter(kind, &[ext]).blocking_save_file()
    })
    .await
    .map_err(|e| e.to_string())?;
    let Some(path) = picked.and_then(|p| p.into_path().ok()) else { return Ok(None) };
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(Some(path.display().to_string()))
}

// ---- the computer's own backups of the employee's conversations ----------------------
// The window chooses the folder and how many to keep; these only ever touch files named
// like a backup (c2-backup-YYYYMMDD-HHMMSS.tgz) directly in that folder.

fn backup_name_ok(name: &str) -> bool {
    let b = name.as_bytes();
    // c2-backup-YYYYMMDD-HHMMSS.tgz: 29 characters.
    name.len() == 29 && name.starts_with("c2-backup-") && name.ends_with(".tgz") && b[18] == b'-'
        && b[10..18].iter().chain(&b[19..25]).all(u8::is_ascii_digit)
}

fn backup_path(dir: &str, name: &str, part: bool) -> Result<std::path::PathBuf, String> {
    let d = std::path::Path::new(dir);
    if !backup_name_ok(name) || !d.is_absolute() || !d.is_dir() {
        return Err("not a backup in the backup folder".into());
    }
    Ok(d.join(if part { format!("{name}.part") } else { name.to_string() }))
}

/// Whether `dir` is a folder itself (made when missing; a link to elsewhere is not one) that can
/// be written to. Tried with a new file under a name of its own: nothing that is there is ever
/// written to, and two that try at once do not meet.
fn can_keep_in(dir: &std::path::Path) -> bool {
    use std::sync::atomic::{AtomicU64, Ordering};
    static TRIES: AtomicU64 = AtomicU64::new(0);
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut make = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700); // (conversations: for nobody else on this computer)
    if let Err(e) = make.create(dir) {
        if e.kind() != std::io::ErrorKind::AlreadyExists {
            return false;
        }
    }
    if !std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()) {
        return false;
    }
    let probe = dir.join(format!(".c2-write-test-{}-{}", std::process::id(), TRIES.fetch_add(1, Ordering::Relaxed)));
    let wrote = std::fs::OpenOptions::new().write(true).create_new(true).open(&probe).and_then(|mut f| std::io::Write::write_all(&mut f, b"x"));
    if wrote.as_ref().is_err_and(|e| e.kind() == std::io::ErrorKind::AlreadyExists) {
        return false; // (not ours: left alone)
    }
    let gone = std::fs::remove_file(&probe);
    wrote.is_ok() && gone.is_ok()
}

/// The folder an account's backups go to: one of the account's own in the folder its owner
/// chose, while that is there and can be written to (a disk may be unplugged, or read-only),
/// else `own`. Never the chosen folder itself: another account's copies may go there too, and
/// tidying the one's would take the other's.
fn backup_folder_of(own: PathBuf, chosen: Option<String>) -> Result<BackupFolder, String> {
    let account = own.file_name().ok_or("no account to keep backups for")?;
    let shown = |p: &std::path::Path| p.display().to_string();
    let away = chosen.is_some();
    if let Some(d) = chosen.map(PathBuf::from).filter(|d| d.is_absolute() && d.is_dir()) {
        let theirs = d.join(account);
        if can_keep_in(&theirs) {
            return Ok(BackupFolder { dir: shown(&theirs), own: shown(&own), away: false });
        }
    }
    if let Some(up) = own.parent() {
        std::fs::create_dir_all(up).map_err(|e| e.to_string())?;
    }
    if !can_keep_in(&own) {
        return Err(format!("backups cannot be written to {}", own.display()));
    }
    Ok(BackupFolder { dir: shown(&own), own: shown(&own), away })
}

/// Where an account's backups go now (`dir`), the app's own folder for them (`own`), and whether
/// one was chosen that they cannot go to (`away`).
#[derive(Debug, serde::Serialize)]
struct BackupFolder {
    dir: String,
    own: String,
    away: bool,
}

/// A plain file that is there, open for adding to: the file itself, never what a link put in its
/// place leads to (the system refuses or opens the link, so nothing can be changed in between).
fn open_itself(p: &std::path::Path) -> std::io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut o, libc::O_NOFOLLOW | libc::O_NONBLOCK); // (a pipe would be waited for)
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::custom_flags(&mut o, 0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
    let f = o.open(p)?;
    if !f.metadata()?.is_file() {
        return Err(std::io::Error::other("not a plain file"));
    }
    Ok(f)
}

/// The folder a backup is written to is one itself, not a link put there since it was chosen.
fn backup_dir_itself(dir: &str) -> Result<(), String> {
    std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()).then_some(()).ok_or_else(|| "the backup folder is not there any more".into())
}

/// Write one part of a backup arriving from the server (the first part starts the file).
fn backup_append(dir: String, name: String, data: String, first: bool) -> Result<(), String> {
    use base64::Engine as _;
    use std::io::Write;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())?;
    let p = backup_path(&dir, &name, true)?;
    backup_dir_itself(&dir)?;
    if first {
        // A new file of its own, never one written through a link left under that name.
        match std::fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
    }
    let mut new = std::fs::OpenOptions::new();
    new.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut new, 0o600);
    let mut f = if first { new.open(&p) } else { open_itself(&p) }.map_err(|e| e.to_string())?;
    f.write_all(&bytes).map_err(|e| e.to_string())
}

/// The backup has arrived whole: it takes its name; its size.
fn backup_finish(dir: String, name: String) -> Result<u64, String> {
    let (part, file) = (backup_path(&dir, &name, true)?, backup_path(&dir, &name, false)?);
    backup_dir_itself(&dir)?;
    std::fs::rename(&part, &file).map_err(|e| e.to_string())?;
    std::fs::metadata(&file).map(|m| m.len()).map_err(|e| e.to_string())
}

/// The backups in the folder, newest first: {name, size, at}.
fn backup_list(dir: String) -> Vec<serde_json::Value> {
    let mut v: Vec<serde_json::Value> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_string();
            let m = e.metadata().ok().filter(|m| m.is_file())?;
            backup_name_ok(&name).then(|| serde_json::json!({ "name": name, "size": m.len() }))
        })
        .collect();
    v.sort_by(|a, b| b["name"].as_str().cmp(&a["name"].as_str()));
    v
}

/// Remove one backup (the window keeps as many as the owner chose), or a part left over.
fn backup_remove(dir: String, name: String, part: bool) -> Result<(), String> {
    let p = backup_path(&dir, &name, part)?;
    backup_dir_itself(&dir)?;
    std::fs::remove_file(p).map_err(|e| e.to_string())
}

/// A piece of a backup, to send it back to the server: base64 of up to `len` bytes from
/// `offset`, and whether that was the end.
fn backup_read(dir: String, name: String, offset: u64, len: u64) -> Result<(String, bool), String> {
    use base64::Engine as _;
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(backup_path(&dir, &name, false)?).map_err(|e| e.to_string())?;
    let size = f.metadata().map_err(|e| e.to_string())?.len();
    f.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    f.take(len.min(4 << 20)).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    Ok((base64::engine::general_purpose::STANDARD.encode(&buf), offset + buf.len() as u64 >= size))
}

/// Files the user themself offered for their cloud container: dropped on the window or
/// chosen in the system's picker. The page may read only these, and only to send them,
/// so nothing shown in the window can make the app read another file of this computer.
fn offered() -> &'static Mutex<std::collections::HashSet<PathBuf>> {
    static O: std::sync::OnceLock<Mutex<std::collections::HashSet<PathBuf>>> = std::sync::OnceLock::new();
    O.get_or_init(Default::default)
}

fn offer(paths: &[PathBuf]) {
    let mut o = offered().lock().unwrap_or_else(|e| e.into_inner());
    if o.len() + paths.len() > 2000 {
        o.clear();
    }
    o.extend(paths.iter().cloned());
}

fn offered_file(path: &str) -> Result<std::fs::File, String> {
    if !offered().lock().unwrap_or_else(|e| e.into_inner()).contains(std::path::Path::new(path)) {
        return Err("this file was not dropped or chosen here".into());
    }
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if !f.metadata().map_err(|e| e.to_string())?.is_file() {
        return Err("a folder cannot be sent; compress it first".into());
    }
    Ok(f)
}

/// The system's file picker, for files to send to the cloud container: their paths.
#[tauri::command]
async fn pick_files(app: AppHandle) -> Vec<String> {
    use tauri_plugin_dialog::DialogExt;
    let paths: Vec<PathBuf> = tauri::async_runtime::spawn_blocking(move || app.dialog().file().blocking_pick_files())
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| p.into_path().ok())
        .collect();
    offer(&paths);
    paths.iter().map(|p| p.display().to_string()).collect()
}

/// The name and size of an offered file.
fn file_stat(path: String) -> Result<serde_json::Value, String> {
    let size = offered_file(&path)?.metadata().map_err(|e| e.to_string())?.len();
    let name = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    Ok(serde_json::json!({ "name": name, "size": size }))
}

/// A part of an offered file (base64), at most 1 MB, from `offset`.
fn file_read(path: String, offset: u64, len: u64) -> Result<String, String> {
    use base64::Engine as _;
    use std::io::{Read, Seek, SeekFrom};
    let mut f = offered_file(&path)?;
    f.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    f.take(len.min(1 << 20)).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    Ok(base64::engine::general_purpose::STANDARD.encode(&buf))
}

/// A file coming from the cloud container: written part by part to a name of its own
/// in the Downloads folder, under a temporary name until it is whole.
struct Download {
    file: std::fs::File,
    part: PathBuf,
    dir: PathBuf,
    name: String,
}

fn downloads() -> &'static Mutex<std::collections::HashMap<String, Download>> {
    static D: std::sync::OnceLock<Mutex<std::collections::HashMap<String, Download>>> = std::sync::OnceLock::new();
    D.get_or_init(Default::default)
}

/// The files this app finished downloading: the only ones it shows in their folder.
fn downloaded() -> &'static Mutex<std::collections::HashSet<PathBuf>> {
    static D: std::sync::OnceLock<Mutex<std::collections::HashSet<PathBuf>>> = std::sync::OnceLock::new();
    D.get_or_init(Default::default)
}

/// The name a file from the container gets on this computer: its last component, with
/// nothing a file system or a shell reads as more than a name, never hidden, never
/// empty, never one of Windows' device names.
fn download_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let mut clean: String = last.chars().map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c }).collect();
    clean = clean.trim().trim_start_matches('.').trim_end_matches(['.', ' ']).to_string();
    let stem = clean.split('.').next().unwrap_or("").to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()));
    if clean.is_empty() || device {
        clean = format!("file{}{}", if clean.is_empty() { "" } else { "-" }, clean);
    }
    if clean.chars().count() > 150 {
        let ext: String = clean.rsplit_once('.').map(|(_, e)| format!(".{e}")).filter(|e| e.chars().count() <= 12).unwrap_or_default();
        clean = clean.chars().take(150 - ext.chars().count()).collect::<String>() + &ext;
    }
    clean
}

/// `report.xlsx`, then `report (1).xlsx`, `report (2).xlsx`…
fn numbered_name(name: &str, n: u32) -> String {
    if n == 0 {
        return name.to_string();
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.chars().count() <= 12 => format!("{stem} ({n}).{ext}"),
        _ => format!("{name} ({n})"),
    }
}

/// The commands that touch folders of the customer's. macOS may ask them first (Downloads,
/// Documents, another disk) and holds the call until they have answered: on the window's own
/// thread everything would stand still meanwhile. The page waits for each before the next.
mod apart {
    use super::AppHandle;
    async fn off<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
        tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
    }
    #[tauri::command]
    pub async fn backup_folder(app: AppHandle, account: String, chosen: Option<String>) -> Result<super::BackupFolder, String> {
        off(move || super::backup_folder_of(super::account_dir(&app, "backups", &account)?, chosen)).await
    }
    #[tauri::command]
    pub async fn backup_append(dir: String, name: String, data: String, first: bool) -> Result<(), String> {
        off(move || super::backup_append(dir, name, data, first)).await
    }
    #[tauri::command]
    pub async fn backup_finish(dir: String, name: String) -> Result<u64, String> {
        off(move || super::backup_finish(dir, name)).await
    }
    #[tauri::command]
    pub async fn backup_list(dir: String) -> Result<Vec<serde_json::Value>, String> {
        off(move || Ok(super::backup_list(dir))).await
    }
    #[tauri::command]
    pub async fn backup_remove(dir: String, name: String, part: bool) -> Result<(), String> {
        off(move || super::backup_remove(dir, name, part)).await
    }
    #[tauri::command]
    pub async fn backup_read(dir: String, name: String, offset: u64, len: u64) -> Result<(String, bool), String> {
        off(move || super::backup_read(dir, name, offset, len)).await
    }
    #[tauri::command]
    pub async fn file_stat(path: String) -> Result<serde_json::Value, String> {
        off(move || super::file_stat(path)).await
    }
    #[tauri::command]
    pub async fn file_read(path: String, offset: u64, len: u64) -> Result<String, String> {
        off(move || super::file_read(path, offset, len)).await
    }
    #[tauri::command]
    pub async fn download_begin(app: AppHandle, id: String, name: String) -> Result<(), String> {
        off(move || super::download_begin(app, id, name)).await
    }
    #[tauri::command]
    pub async fn download_write(id: String, data: String) -> Result<u64, String> {
        off(move || super::download_write(id, data)).await
    }
    #[tauri::command]
    pub async fn download_end(id: String, ok: bool) -> Result<String, String> {
        off(move || super::download_end(id, ok)).await
    }
    #[tauri::command]
    pub async fn verify_download(path: String) -> Result<String, String> {
        off(move || super::verify_download(path)).await
    }
}

/// Start a download: a temporary file in the Downloads folder. The page names the file,
/// never the folder, so nothing shown in the window can write anywhere else.
fn download_begin(app: AppHandle, id: String, name: String) -> Result<(), String> {
    let dir = app.path().download_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name = download_name(&name);
    let mut all = downloads().lock().unwrap_or_else(|e| e.into_inner());
    if all.len() >= 8 {
        return Err("too many downloads at once".into());
    }
    let mut made = None;
    for n in 0..1000u32 {
        let part = dir.join(format!(".{}.c2part", numbered_name(&name, n)));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&part) {
            Ok(file) => {
                made = Some((file, part));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    let (file, part) = made.ok_or("no free name in the Downloads folder")?;
    all.insert(id, Download { file, part, dir, name });
    Ok(())
}

/// The next part of a download (base64, at most 1 MB): the bytes written so far.
fn download_write(id: String, data: String) -> Result<u64, String> {
    use base64::Engine as _;
    use std::io::Write;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data.as_bytes()).map_err(|e| e.to_string())?;
    if bytes.len() > 1 << 20 {
        return Err("a part is at most 1 MB".into());
    }
    let mut all = downloads().lock().unwrap_or_else(|e| e.into_inner());
    let d = all.get_mut(&id).ok_or("this download is not known here")?;
    d.file.write_all(&bytes).map_err(|e| e.to_string())?;
    d.file.metadata().map(|m| m.len()).map_err(|e| e.to_string())
}

/// End a download. Whole (`ok`): it takes a free name in the Downloads folder, which is
/// returned; nothing there is overwritten. Otherwise what was written is removed.
fn download_end(id: String, ok: bool) -> Result<String, String> {
    let Some(d) = downloads().lock().unwrap_or_else(|e| e.into_inner()).remove(&id) else { return Err("this download is not known here".into()) };
    if !ok {
        let _ = std::fs::remove_file(&d.part);
        return Ok(String::new());
    }
    d.file.sync_all().map_err(|e| e.to_string())?;
    for n in 0..1000u32 {
        let to = d.dir.join(numbered_name(&d.name, n));
        // A hard link fails when the name is taken, where a rename would replace it.
        match std::fs::hard_link(&d.part, &to) {
            Ok(()) => {
                let _ = std::fs::remove_file(&d.part);
                downloaded().lock().unwrap_or_else(|e| e.into_inner()).insert(to.clone());
                return Ok(to.display().to_string());
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                let _ = std::fs::remove_file(&d.part);
                return Err(e.to_string());
            }
        }
    }
    let _ = std::fs::remove_file(&d.part);
    Err("no free name in the Downloads folder".into())
}

/// Show a file this app downloaded in its folder (Finder, Explorer, the file manager).
#[tauri::command]
fn download_show(path: String) -> Result<(), String> {
    let p = PathBuf::from(&path);
    if !downloaded().lock().unwrap_or_else(|e| e.into_inner()).contains(&p) {
        return Err("this file was not downloaded here".into());
    }
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg("-R").arg(&p).spawn();
    #[cfg(windows)]
    let r = std::process::Command::new("explorer").arg(format!("/select,{}", p.display())).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let r = std::process::Command::new("xdg-open").arg(p.parent().unwrap_or(&p)).spawn();
    r.map(|_| ()).map_err(|e| e.to_string())
}

/// Conversations that moved to this computer (C2 Cloud): one file each, the package the
/// server made, in a folder of the app's own, one folder per account. The page names
/// an account and a conversation, both of a fixed shape, never a path. For a moved
/// conversation this file is the only copy, so it is written under another name,
/// synced, and only then given its name; nothing here removes one unless asked for
/// that very conversation.
fn conv_dir(app: &AppHandle, account: &str) -> Result<PathBuf, String> {
    account_dir(app, "conversations", account)
}

/// A folder of the app's own for one account, beneath `kind`.
fn account_dir(app: &AppHandle, kind: &str, account: &str) -> Result<PathBuf, String> {
    let plain = |s: &str| !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !plain(account) {
        return Err("no account to keep conversations for".into());
    }
    Ok(app.path().app_data_dir().map_err(|e| e.to_string())?.join(kind).join(account))
}

fn conv_id_ok(id: &str) -> bool {
    id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

fn conv_path(app: &AppHandle, account: &str, id: &str, part: bool) -> Result<PathBuf, String> {
    if !conv_id_ok(id) {
        return Err("not a conversation".into());
    }
    Ok(conv_dir(app, account)?.join(format!("{id}.{}", if part { "part" } else { "c2conv" })))
}

/// The SHA-256 and the size of what a file holds on disk now.
fn disk_digest(path: &std::path::Path) -> Result<(String, u64), String> {
    use sha2::Digest;
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut sha = sha2::Sha256::new();
    let n = std::io::copy(&mut f, &mut sha).map_err(|e| e.to_string())?;
    Ok((sha.finalize().iter().map(|b| format!("{b:02x}")).collect(), n))
}

/// The account was brought to another server and has a new id there: the conversations
/// kept under its former id (`from`) are put under the new one (`account`). Only whole
/// packages move, by renaming in the same folder tree; a name already taken under the
/// new id is left where it was. How many moved.
#[tauri::command]
fn conv_adopt(app: AppHandle, account: String, from: String) -> Result<u64, String> {
    let id_like = |s: &str| s.len() == 14 && s.starts_with("m-") && s[2..].chars().all(|c| c.is_ascii_hexdigit());
    if !id_like(&from) || from == account {
        return Err("not a former account".into());
    }
    let (old, new) = (conv_dir(&app, &from)?, conv_dir(&app, &account)?);
    let Ok(list) = std::fs::read_dir(&old) else { return Ok(0) };
    std::fs::create_dir_all(&new).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o700));
    }
    let mut n = 0;
    for e in list.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(id) = name.strip_suffix(".c2conv") else { continue };
        if !conv_id_ok(id) || !e.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let to = new.join(&name);
        if std::fs::symlink_metadata(&to).is_ok() {
            continue;
        }
        if std::fs::rename(e.path(), &to).is_ok() {
            n += 1;
        }
    }
    let _ = std::fs::remove_dir(&old); // only when nothing is left in it
    Ok(n)
}

/// Start receiving a conversation's package.
#[tauri::command]
fn conv_begin(app: AppHandle, account: String, id: String) -> Result<(), String> {
    let dir = conv_dir(&app, &account)?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    }
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(conv_path(&app, &account, &id, true)?).map(|_| ()).map_err(|e| e.to_string())
}

/// The next part of the package (base64, at most 1 MB): the bytes written so far.
#[tauri::command]
fn conv_write(app: AppHandle, account: String, id: String, data: String) -> Result<u64, String> {
    use base64::Engine as _;
    use std::io::Write;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data.as_bytes()).map_err(|e| e.to_string())?;
    if bytes.len() > 1 << 20 {
        return Err("a part is at most 1 MB".into());
    }
    let mut f = std::fs::OpenOptions::new().append(true).open(conv_path(&app, &account, &id, true)?).map_err(|e| e.to_string())?;
    f.write_all(&bytes).map_err(|e| e.to_string())?;
    f.metadata().map(|m| m.len()).map_err(|e| e.to_string())
}

/// The package is whole (`ok`): it is synced to disk, takes its name, and what the disk
/// then holds is hashed: that SHA-256, not what passed through memory, is what the
/// server is told. Otherwise what was written is removed.
#[tauri::command]
fn conv_end(app: AppHandle, account: String, id: String, ok: bool) -> Result<serde_json::Value, String> {
    let (part, to) = (conv_path(&app, &account, &id, true)?, conv_path(&app, &account, &id, false)?);
    if !ok {
        let _ = std::fs::remove_file(&part);
        return Ok(serde_json::Value::Null);
    }
    std::fs::File::open(&part).and_then(|f| f.sync_all()).map_err(|e| e.to_string())?;
    std::fs::rename(&part, &to).map_err(|e| e.to_string())?;
    if let Some(dir) = to.parent() {
        let _ = std::fs::File::open(dir).and_then(|d| d.sync_all()); // the new name itself, on disk
    }
    let (digest, size) = disk_digest(&to)?;
    Ok(serde_json::json!({ "digest": digest, "size": size }))
}

/// The SHA-256 and size of a conversation kept on this computer, read from disk.
#[tauri::command]
fn conv_digest(app: AppHandle, account: String, id: String) -> Result<serde_json::Value, String> {
    let (digest, size) = disk_digest(&conv_path(&app, &account, &id, false)?)?;
    Ok(serde_json::json!({ "digest": digest, "size": size }))
}

/// The head of a package (its second line: what the list shows of the conversation).
fn conv_head(r: &mut impl std::io::BufRead) -> Option<serde_json::Value> {
    use std::io::{BufRead, Read};
    let mut line = String::new();
    r.take(64).read_line(&mut line).ok()?;
    if line.trim_end() != "C2CONV1" {
        return None;
    }
    line.clear();
    r.take(1 << 20).read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

/// The conversations kept on this computer for an account: each with its id, its size
/// and its head. A file that is not a whole package is not one of them.
#[tauri::command]
fn conv_list(app: AppHandle, account: String) -> Vec<serde_json::Value> {
    let Ok(dir) = conv_dir(&app, &account) else { return Vec::new() };
    let mut all = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(id) = name.strip_suffix(".c2conv").filter(|id| conv_id_ok(id)) else { continue };
        let Ok(f) = std::fs::File::open(e.path()) else { continue };
        let size = f.metadata().map(|m| m.len()).unwrap_or(0);
        let Some(head) = conv_head(&mut std::io::BufReader::new(f)) else { continue };
        if head["id"] == id {
            all.push(serde_json::json!({ "id": id, "size": size, "head": head }));
        }
    }
    all
}

/// The timeline of a conversation kept on this computer: its events `[at, kind, text]`
/// in order, as the window draws them.
#[tauri::command]
fn conv_events(app: AppHandle, account: String, id: String) -> Result<Vec<serde_json::Value>, String> {
    use std::io::BufRead;
    let mut r = std::io::BufReader::new(std::fs::File::open(conv_path(&app, &account, &id, false)?).map_err(|e| e.to_string())?);
    let head = conv_head(&mut r).ok_or("this file is not a conversation")?;
    let n = head["events"].as_u64().unwrap_or(0);
    let (mut events, mut line) = (Vec::new(), String::new());
    for _ in 0..n {
        line.clear();
        if r.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            return Err("this conversation's file is cut short".into());
        }
        events.push(serde_json::from_str(&line).map_err(|e| e.to_string())?);
    }
    Ok(events)
}

/// The conversations kept on this computer whose messages (the owner's or Claude's)
/// contain `q`, ignoring case: `{id, snippet}`, at most 50. The server's search does not
/// see them any more, and this works offline. Each file is read line by line; a line is
/// parsed only when its raw text could hold `q`. Off the main thread: it reads every file.
#[tauri::command]
async fn conv_search(app: AppHandle, account: String, q: String) -> Vec<serde_json::Value> {
    let lq = q.trim().to_lowercase();
    if lq.chars().count() < 2 {
        return Vec::new();
    }
    tauri::async_runtime::spawn_blocking(move || conv_search_in(&app, &account, &lq)).await.unwrap_or_default()
}
fn conv_search_in(app: &AppHandle, account: &str, lq: &str) -> Vec<serde_json::Value> {
    use std::io::BufRead;
    // JSON escapes these, so the raw line cannot be used to rule a line out.
    let plain = !lq.chars().any(|c| c == '"' || c == '\\' || c.is_control());
    let Ok(dir) = conv_dir(app, account) else { return Vec::new() };
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if out.len() >= 50 {
            break;
        }
        let name = e.file_name().to_string_lossy().to_string();
        let Some(id) = name.strip_suffix(".c2conv").filter(|id| conv_id_ok(id)) else { continue };
        let Ok(f) = std::fs::File::open(e.path()) else { continue };
        let mut r = std::io::BufReader::new(f);
        let Some(head) = conv_head(&mut r) else { continue };
        let (n, mut line, mut found) = (head["events"].as_u64().unwrap_or(0), String::new(), None);
        for _ in 0..n {
            line.clear();
            if !matches!(r.read_line(&mut line), Ok(k) if k > 0) {
                break;
            }
            if plain && !line.to_lowercase().contains(lq) {
                continue;
            }
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
            let (Some(kind), Some(text)) = (v[1].as_str(), v[2].as_str()) else { continue };
            if (kind == "user" || kind == "text") && text.to_lowercase().contains(lq) {
                found = Some(conv_snippet(text, lq)); // the latest match is the one kept
            }
        }
        if let Some(snippet) = found {
            out.push(serde_json::json!({ "id": id, "snippet": snippet }));
        }
    }
    out
}

/// About 120 characters of `text` on one line around the first place it holds `lq`.
fn conv_snippet(text: &str, lq: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = flat.chars().collect();
    // Lowercasing can change a character's length: where each character starts in the
    // lowercased text maps the match back to a character.
    let (mut lower, mut at) = (String::new(), Vec::with_capacity(chars.len()));
    for c in &chars {
        at.push(lower.len());
        lower.extend(c.to_lowercase());
    }
    let hit = lower.find(lq).map(|b| at.partition_point(|&x| x <= b).saturating_sub(1)).unwrap_or(0);
    let start = hit.saturating_sub(45);
    let end = (start + 120).min(chars.len());
    let mut s: String = chars[start..end].iter().collect();
    if start > 0 {
        s.insert(0, '…');
    }
    if end < chars.len() {
        s.push('…');
    }
    s
}

/// A part of a conversation's package (base64, at most 1 MB), to send it back.
#[tauri::command]
fn conv_read(app: AppHandle, account: String, id: String, offset: u64, len: u64) -> Result<String, String> {
    use base64::Engine as _;
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(conv_path(&app, &account, &id, false)?).map_err(|e| e.to_string())?;
    f.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    f.take(len.min(1 << 20)).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    Ok(base64::engine::general_purpose::STANDARD.encode(&buf))
}

/// Remove one conversation from this computer (it is on the server again, or the
/// customer deleted it).
#[tauri::command]
fn conv_remove(app: AppHandle, account: String, id: String) -> Result<(), String> {
    let _ = std::fs::remove_file(conv_path(&app, &account, &id, true)?);
    match std::fs::remove_file(conv_path(&app, &account, &id, false)?) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// The system's folder picker; the chosen folder, or none if cancelled.
#[tauri::command]
async fn pick_folder(app: AppHandle) -> Option<String> {
    use tauri_plugin_dialog::DialogExt;
    tauri::async_runtime::spawn_blocking(move || app.dialog().file().blocking_pick_folder())
        .await
        .ok()
        .flatten()
        .and_then(|p| p.into_path().ok())
        .map(|p| p.display().to_string())
}

/// A system notification (the window decides when one is wanted).
#[tauri::command]
fn notify(title: String, body: String, sound: bool) {
    let clip = |s: &str| s.chars().filter(|c| !c.is_control()).take(200).collect::<String>();
    let (title, body) = (clip(&title), clip(&body));
    #[cfg(target_os = "macos")]
    {
        let q = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let script = format!(
            "display notification \"{}\" with title \"{}\"{}",
            q(&body),
            q(&title),
            if sound { " sound name \"Glass\"" } else { "" }
        );
        let _ = std::process::Command::new("osascript").args(["-e", &script]).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let x = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\'', "&apos;");
        let audio = if sound { "" } else { "<audio silent='true'/>" };
        let ps = format!(
            "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] > $null; \
             $x = New-Object Windows.Data.Xml.Dom.XmlDocument; \
             $x.LoadXml('<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual>{}</toast>'); \
             [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('C2LY Desk').Show([Windows.UI.Notifications.ToastNotification]::new($x))",
            x(&title), x(&body), audio
        );
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
            .creation_flags(c2ly_core::CREATE_NO_WINDOW) // no window flashing up per notification
            .spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("notify-send").args([&title, &body]).spawn();
        let _ = sound;
    }
}

/// Whether `s` has the shape of the code Claude's sign-in page gives ("Copy code"): two
/// runs of letters, digits, `_` and `-`, joined by one `#`.
fn sign_in_code_shape(s: &str) -> bool {
    let Some((a, b)) = s.split_once('#') else { return false };
    let part = |p: &str| (20..=256).contains(&p.len()) && p.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-');
    part(a) && part(b)
}

/// The sign-in code on the clipboard, if the clipboard holds one and nothing else: the
/// window never sees anything else that was copied.
#[tauri::command]
fn clipboard_code() -> Option<String> {
    let text = clipboard()?;
    let text = text.trim();
    (text.len() <= 600 && sign_in_code_shape(text)).then(|| text.to_string())
}

/// Empty the clipboard if it holds this and nothing else. False: what it holds is not known.
fn unclip(ours: &str) -> bool {
    match clipboard() {
        Some(now) if now.trim() == ours.trim() => {}
        Some(_) => return true, // something else by now: not ours to touch
        None => return false,
    }
    #[cfg(target_os = "macos")]
    let mut c = std::process::Command::new("pbcopy");
    #[cfg(windows)]
    let mut c = {
        use std::os::windows::process::CommandExt;
        let mut c = std::process::Command::new("powershell");
        c.args(["-NoProfile", "-Command", "Set-Clipboard -Value $null"]).creation_flags(c2ly_core::CREATE_NO_WINDOW);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut c = {
        let mut c = std::process::Command::new("sh");
        c.args(["-c", "wl-copy -c 2>/dev/null || xclip -selection clipboard </dev/null 2>/dev/null"]);
        c
    };
    c.stdin(std::process::Stdio::null()).status().is_ok_and(|s| s.success()) && clipboard().is_some_and(|now| now.trim() != ours.trim())
}

fn clipboard() -> Option<String> {
    #[cfg(target_os = "macos")]
    let out = std::process::Command::new("pbpaste").output();
    #[cfg(windows)]
    let out = {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("powershell").args(["-NoProfile", "-Command", "Get-Clipboard"]).creation_flags(c2ly_core::CREATE_NO_WINDOW).output()
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let out = std::process::Command::new("sh").args(["-c", "wl-paste -n 2>/dev/null || xclip -o -selection clipboard 2>/dev/null"]).output();
    let out = out.ok().filter(|o| o.status.success())?;
    String::from_utf8(out.stdout).ok()
}

/// Open a link (the sign-in page) in the system browser. Only https links.
#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    // A port of the cloud computer opened here (`port_forward`): this computer's own
    // loopback, by number, and nothing else over plain http.
    let forwarded = url.strip_prefix("http://127.0.0.1:").is_some_and(|rest| {
        let port = rest.split('/').next().unwrap_or_default();
        !port.is_empty() && port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit())
    });
    if !forwarded && !url.starts_with("https://") {
        return Err("only https links open".into());
    }
    open_any(&url)
}

/// Hand a URL or a file to whatever the OS opens it with.
fn open_any(target: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let r = std::process::Command::new("open").arg(target).spawn();
    #[cfg(target_os = "windows")]
    let r = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", target]).spawn();
    #[cfg(target_os = "linux")]
    let r = std::process::Command::new("xdg-open").arg(target).spawn();
    r.map(|_| ()).map_err(|e| e.to_string())
}

/// Open a file of a project folder in the owner's editor, at a line: VS Code, Cursor
/// and Windsurf through their URL schemes (they work without the command-line tools),
/// a JetBrains IDE through its launcher (whichever is installed), "system" with
/// whatever the OS opens the file with.
#[tauri::command]
fn open_in_editor(editor: String, root: String, rel: String, line: Option<u32>, exact: Option<bool>) -> Result<(), String> {
    // A bare name or a partial path the answer used: the one file it names in the tree.
    let rel = match c2ly_core::folders::find(&root, &rel, exact.unwrap_or(false)).map_err(|e| e.to_string())?.as_slice() {
        [one] => one.clone(),
        [] if exact == Some(true) => return Err(format!("no file {rel} in {root}")),
        [] => return Err(format!("no file {rel} in {root} (not in any subfolder either)")),
        many => return Err(format!("{rel} is in several places: {}", many.join(", "))),
    };
    // A link in it that leads out of the folder is not followed.
    let path = c2ly_core::folders::inside(&root, &rel).map_err(|e| e.to_string())?;
    let abs = path.to_string_lossy().replace('\\', "/");
    match editor.as_str() {
        "vscode" | "cursor" | "windsurf" => {
            let p: String = abs
                .trim_start_matches('/')
                .chars()
                .map(|c| match c {
                    ' ' => "%20".to_string(),
                    '#' => "%23".to_string(),
                    '?' => "%3F".to_string(),
                    '%' => "%25".to_string(),
                    c => c.to_string(),
                })
                .collect();
            let at = line.map(|l| format!(":{l}")).unwrap_or_default();
            open_any(&format!("{editor}://file/{p}{at}"))
        }
        "jetbrains" => {
            let l = line.unwrap_or(1).to_string();
            for cli in ["rider", "idea", "webstorm", "pycharm", "clion", "goland", "phpstorm", "rustrover"] {
                if c2ly_core::no_console(&mut std::process::Command::new(cli)).args(["--line", &l]).arg(&path).spawn().is_ok() {
                    return Ok(());
                }
            }
            #[cfg(target_os = "macos")]
            for app in ["Rider", "IntelliJ IDEA", "WebStorm", "PyCharm", "CLion", "GoLand", "PhpStorm", "RustRover"] {
                if std::process::Command::new("open").args(["-a", app]).arg(&path).status().is_ok_and(|s| s.success()) {
                    return Ok(());
                }
            }
            Err("no JetBrains IDE found; install its command-line launcher (Tools > Create Command-line Launcher)".into())
        }
        _ => open_any(&abs),
    }
}

/// Whether closing the window keeps the app running in the background (the device
/// stays online); reopen it from the Dock or the taskbar.
#[tauri::command]
fn set_keep_running(state: State<'_, AppState>, on: bool) {
    state.keep_running.store(on, std::sync::atomic::Ordering::SeqCst);
}

/// Zooms the whole view, as a browser does. The page asks with what is kept of the last time.
#[tauri::command]
fn zoom_page(window: tauri::WebviewWindow, factor: f64) -> Result<(), String> {
    window.set_zoom(zoom_within(factor)).map_err(|e| e.to_string())
}

fn zoom_within(factor: f64) -> f64 {
    if factor.is_finite() { factor.clamp(0.6, 2.0) } else { 1.0 }
}

/// Conversations: what the user types goes to the server over the live connection.
#[tauri::command]
fn chat_send(session: Option<String>, text: String, model: Option<String>, effort: Option<String>) -> Result<(), String> {
    c2ly_core::chat::send(ClientMsg::ChatSend { session, text, model, effort, images: Vec::new(), folder: None, plan: None, place: None, ask: None, agent: None, id: None }).map_err(|e| e.to_string())
}

#[tauri::command]
fn chat_stop(session: String) -> Result<(), String> {
    let (_, told) = c2ly_core::stop_now(&session, false);
    told.then_some(()).ok_or_else(|| "not connected to the server".to_string())
}

/// Stop a conversation: its calls at this computer end now, whatever the line, and the server is
/// told over the line there is (c2ly_core::stop_now; `all`: with the tasks it handed out).
/// {told: it was, known: it is told what was stopped here once it is reached again}.
#[tauri::command]
fn stop_here(session: String, all: Option<bool>) -> serde_json::Value {
    let (what, told) = c2ly_core::stop_now(&session, all.unwrap_or(false));
    serde_json::json!({ "told": told, "known": what.is_some() })
}

/// Takes out the questions nobody waits for any more (their call was stopped or is over).
fn given_up(pending: &mut HashMap<u64, oneshot::Sender<bool>>) -> Vec<u64> {
    let gone: Vec<u64> = pending.iter().filter(|(_, reply)| reply.is_closed()).map(|(id, _)| *id).collect();
    gone.iter().for_each(|id| drop(pending.remove(id)));
    gone
}

/// The customer's own key (c2ly_core::ownkey): `what` is done for the account `member`. It
/// answers with the recovery code (`new`), with the versions kept here (`have`), or nothing.
/// The keychain may ask the person first, so never on the window's own thread.
#[tauri::command]
async fn own_key(window: tauri::WebviewWindow, what: String, member: String, id: Option<String>, version: Option<u32>, code: Option<String>, ring: Option<String>, kept: Option<String>, older: Option<String>, auto: Option<i64>) -> Result<serde_json::Value, String> {
    use c2ly_core::ownkey as k;
    // The app's own window and nothing else; programs on this computer are refused in bridge.rs.
    if window.label() != "main" {
        return Err("not from here".into());
    }
    let code = code.map(zeroize::Zeroizing::new);
    let run = move || -> anyhow::Result<serde_json::Value> {
        let id = id.unwrap_or_default();
        let (m, v, c) = (member.as_str(), version.unwrap_or(0), code.as_ref().map(|c| c.as_str()));
        let typed = || c.ok_or_else(|| anyhow::anyhow!("no code"));
        let send = |ask| k::send(&id, ask).inspect_err(|_| k::reject(&id));
        match what.as_str() {
            "have" => return Ok(serde_json::json!(k::have(m)?)),
            "new" => return Ok(serde_json::json!(k::new(m)?)),
            "typed" => k::typed(m, typed()?)?,
            "drop" => k::drop_new(m),
            "check" => k::check(m, v, typed()?)?,
            // Not sent at all: nothing was begun.
            "encrypt" => send(k::encrypt(m)?).inspect_err(|_| drop(k::encrypt_failed(m)))?,
            "encrypt_failed" => k::encrypt_failed(m)?,
            "unlock" => send(k::by_itself(k::from_backup(k::with(m, &id, v, c, k::For::Unlock)?, older.as_deref().unwrap_or_default()), auto))?,
            "prove" => send(k::with(m, &id, v, c, k::For::Prove)?)?,
            "off" => send(k::with(m, &id, v, Some(typed()?), k::For::Off)?)?,
            "keep" => k::keep(m, v)?,
            "accept" => k::accept(m, &id)?,
            "reject" => k::reject(&id),
            "next" => k::next(m, v)?,
            "forget_with" => k::forget_with(m, typed()?)?,
            // The recovery code goes from the clipboard, if it is still what is there.
            "unclip" => return Ok(serde_json::json!(unclip(typed()?))),
            "change" => send(k::change(m, v, ring.as_deref())?)?,
            "change_kept" => send(k::change_is_kept(m, v, ring.as_deref(), kept.as_deref().unwrap_or_default())?)?,
            "forget" => k::forget(m)?,
            _ => anyhow::bail!("unknown"),
        }
        Ok(serde_json::Value::Null)
    };
    tauri::async_runtime::spawn_blocking(run).await.map_err(|e| e.to_string())?.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
fn chat_list() -> Result<(), String> {
    c2ly_core::chat::send(ClientMsg::ChatList).map_err(|e| e.to_string())
}

#[tauri::command]
fn chat_history(session: String) -> Result<(), String> {
    c2ly_core::chat::send(ClientMsg::ChatHistory { session, before: None, live: true }).map_err(|e| e.to_string())
}

/// The user's answer to question `id`.
#[tauri::command]
fn consent_reply(state: State<'_, AppState>, id: u64, allow: bool, minutes: Option<u64>) {
    let reply = state.pending.lock().unwrap().remove(&id);
    answer_consent(&state.consent, reply, allow, minutes);
}

/// An answer to a question that nobody waits for any more changes nothing: not even
/// "allow for 10 minutes" (offered on the mouse-and-keyboard questions only).
fn answer_consent(consent: &c2ly_core::consent::Consent, reply: Option<oneshot::Sender<bool>>, allow: bool, minutes: Option<u64>) {
    let heard = reply.is_some_and(|reply| reply.send(allow).is_ok());
    if let (true, true, Some(m)) = (heard, allow, minutes.filter(|m| (1..=60).contains(m))) {
        consent.trust_desktop(std::time::Duration::from_secs(m * 60));
    }
}

/// Check a downloaded update file against the last signed notice. Installs nothing.
fn verify_download(path: String) -> Result<String, String> {
    let m = c2ly_core::update::check_download(std::path::Path::new(path.trim()))
        .map_err(|e| e.to_string())?;
    Ok(format!("OK — this file is the signed {} build for this computer. Install it yourself.", m.version))
}

/// Whether the device loop is running (the window asks after it is reloaded).
#[tauri::command]
fn is_running(state: State<'_, AppState>) -> bool {
    state.ctl.lock().unwrap().as_ref().is_some_and(|c| !c.is_stopped())
}

/// The latest connection state, sent again for a page that was reloaded.
#[tauri::command]
fn replay_state(app: AppHandle) {
    bridge::replay(&app);
}

#[tauri::command]
fn pause(state: State<'_, AppState>) {
    if let Some(c) = state.ctl.lock().unwrap().as_ref() {
        c.pause();
    }
}

#[tauri::command]
fn resume(state: State<'_, AppState>) {
    if let Some(c) = state.ctl.lock().unwrap().as_ref() {
        c.resume();
    }
}

/// The window saw the network come back (or the computer wake): the tunnel checks its
/// link at once, or reconnects without waiting out its backoff.
#[tauri::command]
fn network_back(state: State<'_, AppState>) {
    if let Some(c) = state.ctl.lock().unwrap().as_ref() {
        c.nudge();
    }
}

/// A message was not answered at once: check the link now, without starting over from
/// the first way to the server (the network has not changed).
#[tauri::command]
fn probe_link(state: State<'_, AppState>) {
    if let Some(c) = state.ctl.lock().unwrap().as_ref() {
        c.probe();
    }
}

#[tauri::command]
fn stop(state: State<'_, AppState>) {
    if let Some(c) = state.ctl.lock().unwrap().take() {
        c.stop();
    }
}

fn main() {
    tauri::Builder::default()
        // One C2 per computer: opening it again (say from the Start menu while it sits
        // in the tray) brings back the running window instead of a second app whose
        // device would fight the first for its one session.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState::default())
        .setup(|app| {
            // Consent questions become `c2ly-consent` events; the window answers them
            // through `consent_reply`.
            let state = app.state::<AppState>();
            let (tx, mut rx) = mpsc::unbounded_channel::<Ask>();
            state.consent.set_asker(tx);
            let pending = state.pending.clone();
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let mut next = 0u64;
                let mut look = tokio::time::interval(std::time::Duration::from_millis(500));
                loop {
                    let ask = tokio::select! {
                        ask = rx.recv() => ask,
                        // A card whose call is over goes: a yes to it would do nothing.
                        _ = look.tick() => {
                            let gone = given_up(&mut pending.lock().unwrap());
                            for id in gone {
                                bridge::emit(&handle, "c2ly-consent-gone", serde_json::json!({ "id": id }));
                            }
                            continue;
                        }
                    };
                    let Some(ask) = ask else { break };
                    next += 1;
                    pending.lock().unwrap().insert(next, ask.reply);
                    bridge::emit(&handle, "c2ly-consent", serde_json::json!({ "id": next, "tool": ask.tool, "summary": ask.summary }));
                }
            });
            // Each use of the mouse and keyboard: the window shows that Claude is at the controls.
            let seen = app.handle().clone();
            c2ly_core::desktop::set_watcher(Box::new(move |tool, what| {
                bridge::emit(&seen, "c2ly-desktop", serde_json::json!({ "tool": tool, "what": what }));
            }));
            // Other front ends on this computer (the VS Code extension) work through the window.
            bridge::start(app.handle().clone());
            // An editor with an older copy of the extension gets the one this version carries.
            vscode::refresh();
            terminal::refresh(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            // What is dropped on the window may be sent to the cloud container (see `offered`).
            if let tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = event {
                offer(paths);
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let keep = window.state::<AppState>().keep_running.load(std::sync::atomic::Ordering::SeqCst);
                if keep {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![quit_app, zoom_page, start, pause, resume, stop, network_back,
            probe_link, apart::verify_download, set_consent, set_consent_deny, set_desktop, set_writes_in_folder, set_network, consent_reply,
            own_key, chat_send, chat_stop, stop_here, chat_list, chat_history, control, notify, open_url, set_keep_running, set_mcp, test_mcp, mcp_status, mcp_reconnect, import_mcp, open_in_editor, bridge_reply, bridge_answer, bridge_programs, bridge_forget, set_folders, default_folder, pick_folder, apply_update, list_dir, read_text,
            find_file, is_running, replay_state, save_text, set_hooks, new_worktree, installer_code, undo_change, read_attachment, pick_files, apart::file_stat, apart::file_read, apart::download_begin, apart::download_write, apart::download_end, download_show, clipboard_code, conv_begin, conv_write, conv_end, conv_digest, conv_list, conv_events, conv_search, conv_read, conv_remove, conv_adopt, set_member_name, seats, run_shell,
            apart::backup_folder, apart::backup_append, apart::backup_finish, apart::backup_list, apart::backup_remove, apart::backup_read, port_forward, port_stop, port_list, vscode::vscode_editors, vscode::vscode_install, terminal::client_command])
        .build(tauri::generate_context!())
        .expect("error while building the C2LY Desk application")
        .run(|app, event| {
            // The browser C2 started goes with it: left running, it would hold C2's profile
            // and the next start could only open windows in it, not drive it.
            if let tauri::RunEvent::Exit = event {
                c2ly_core::browser::shutdown();
            }
            // A hidden window comes back when the app is reopened from the Dock.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.show();
                    let _ = w.set_focus();
                }
            }
            let _ = (app, event);
        });
}

#[cfg(test)]
mod given_up_tests {
    use super::*;

    #[test]
    fn only_questions_nobody_waits_for_are_taken_out() {
        let ((a, a_waits), (b, b_waits)) = (oneshot::channel(), oneshot::channel());
        let mut pending = HashMap::from([(1, a), (2, b)]);
        drop(a_waits);
        assert_eq!(given_up(&mut pending), [1]);
        assert!(given_up(&mut pending).is_empty(), "said once");
        pending.remove(&2).unwrap().send(true).unwrap();
        assert!(b_waits.blocking_recv().unwrap());
    }

    #[test]
    fn a_late_yes_allows_nothing() {
        let consent = c2ly_core::consent::Consent::new(c2ly_core::consent::Mode::Skip);
        let asks = || consent.needs("desktop_click");
        assert!(asks());
        answer_consent(&consent, None, true, Some(10));
        assert!(asks(), "its card was gone");
        let (reply, waits) = oneshot::channel();
        drop(waits);
        answer_consent(&consent, Some(reply), true, Some(10));
        assert!(asks(), "nobody waited for it");
        let (reply, waits) = oneshot::channel();
        answer_consent(&consent, Some(reply), false, Some(10));
        assert!(asks() && !waits.blocking_recv().unwrap());
        let (reply, waits) = oneshot::channel();
        answer_consent(&consent, Some(reply), true, Some(10));
        assert!(!asks() && waits.blocking_recv().unwrap());
    }
}

#[cfg(test)]
mod backup_name_tests {
    #[test]
    fn only_backup_names_are_touched() {
        assert!(super::backup_name_ok("c2-backup-20261111-180000.tgz"));
        for bad in ["c2-backup-20261111-180000.tgz.part", "../c2-backup-20261111-180000.tgz", "c2-backup-2026111x-180000.tgz", "notes.txt", "c2-backup-20261111_180000.tgz"] {
            assert!(!super::backup_name_ok(bad), "{bad}");
        }
        assert!(super::backup_path("relative", "c2-backup-20261111-180000.tgz", false).is_err());
    }

    #[test]
    fn backups_have_a_folder_without_anyone_choosing_one() {
        let d = std::env::temp_dir().join(format!("c2-lbf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (own, theirs) = (d.join("backups/m-1"), d.join("chosen"));
        let at = |own, chosen| super::backup_folder_of(own, chosen).map(|f| f.dir);
        let (o, t) = (own.display().to_string(), theirs.display().to_string());
        assert_eq!(at(own.clone(), None).unwrap(), o);
        assert!(own.is_dir(), "made");
        assert_eq!(at(own.clone(), Some(t.clone())).unwrap(), o, "the chosen one is not there");
        let away = |c: Option<&String>| super::backup_folder_of(own.clone(), c.cloned()).unwrap().away;
        assert!(away(Some(&t)) && !away(None), "and that is said");
        assert!(!theirs.exists(), "and is not made up");
        std::fs::create_dir_all(&theirs).unwrap();
        let in_theirs = theirs.join("m-1").display().to_string();
        assert_eq!(at(own.clone(), Some(t.clone())).unwrap(), in_theirs, "a folder of the account's own in it");
        assert_eq!(std::fs::read_dir(&in_theirs).unwrap().count(), 0, "nothing left of the trial");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |m| std::fs::set_permissions(&in_theirs, std::fs::Permissions::from_mode(m)).unwrap();
            mode(0o500);
            assert_eq!(at(own.clone(), Some(t.clone())).unwrap(), o, "there, but it cannot be written to");
            mode(0o700);
            // Links left there lead nowhere: neither the account's folder, nor a part's name.
            let (else_, part) = (d.join("elsewhere"), "c2-backup-20261111-180000.tgz.part");
            std::fs::create_dir_all(&else_).unwrap();
            std::fs::write(else_.join("mine.txt"), "mine").unwrap();
            std::os::unix::fs::symlink(else_.join("mine.txt"), std::path::Path::new(&in_theirs).join(part)).unwrap();
            super::backup_append(in_theirs.clone(), "c2-backup-20261111-180000.tgz".into(), "eA==".into(), true).unwrap();
            assert_eq!(std::fs::read_to_string(else_.join("mine.txt")).unwrap(), "mine");
            // Put there between two parts, too.
            let there = std::path::Path::new(&in_theirs).join(part);
            std::fs::remove_file(&there).unwrap();
            std::os::unix::fs::symlink(else_.join("mine.txt"), &there).unwrap();
            assert!(super::backup_append(in_theirs.clone(), "c2-backup-20261111-180000.tgz".into(), "eA==".into(), false).is_err());
            assert_eq!(std::fs::read_to_string(else_.join("mine.txt")).unwrap(), "mine");
            std::fs::remove_dir_all(&in_theirs).unwrap();
            std::os::unix::fs::symlink(&else_, &in_theirs).unwrap();
            assert_eq!(at(own.clone(), Some(t.clone())).unwrap(), o, "a link to elsewhere");
            assert_eq!(std::fs::read_dir(&else_).unwrap().count(), 1);
            assert!(super::backup_append(in_theirs.clone(), "c2-backup-20261111-180000.tgz".into(), "eA==".into(), true).is_err(), "linked since");
            std::fs::write(else_.join("c2-backup-20261111-180000.tgz"), "theirs").unwrap();
            assert!(super::backup_remove(in_theirs.clone(), "c2-backup-20261111-180000.tgz".into(), false).is_err() && else_.join("c2-backup-20261111-180000.tgz").exists());
            std::fs::remove_file(&in_theirs).unwrap();
            // A pipe in a part's place is refused at once, not waited for.
            assert_eq!(at(own.clone(), Some(t.clone())).unwrap(), in_theirs);
            assert_eq!(std::fs::metadata(&in_theirs).unwrap().permissions().mode() & 0o777, 0o700);
            let pipe = std::path::Path::new(&in_theirs).join(part);
            assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
            assert!(super::backup_append(in_theirs.clone(), "c2-backup-20261111-180000.tgz".into(), "eA==".into(), false).is_err());
            std::fs::remove_file(&pipe).unwrap();
        }
        // Asked for many times at once: always the same answer.
        let all: Vec<_> = (0..16).map(|_| { let (own, t) = (own.clone(), t.clone()); std::thread::spawn(move || super::backup_folder_of(own, Some(t)).unwrap().dir) }).collect();
        assert!(all.into_iter().all(|h| h.join().unwrap() == in_theirs));
        assert_eq!(at(own, Some("relative".into())).unwrap(), o);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_backup_arrives_in_parts_is_listed_read_back_and_removed() {
        use base64::Engine as _;
        let d = std::env::temp_dir().join(format!("c2-lb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("notes.txt"), "not a backup").unwrap();
        let dir = d.display().to_string();
        let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
        let name = "c2-backup-20261111-180000.tgz".to_string();
        super::backup_append(dir.clone(), name.clone(), b64(b"hello "), true).unwrap();
        super::backup_append(dir.clone(), name.clone(), b64(b"world"), false).unwrap();
        assert!(super::backup_list(dir.clone()).is_empty(), "a part is no backup yet");
        assert_eq!(super::backup_finish(dir.clone(), name.clone()).unwrap(), 11);
        let list = super::backup_list(dir.clone());
        assert_eq!((list.len(), list[0]["name"].as_str()), (1, Some(name.as_str())));
        let (first, end1) = super::backup_read(dir.clone(), name.clone(), 0, 6).unwrap();
        let (rest, end2) = super::backup_read(dir.clone(), name.clone(), 6, 100).unwrap();
        assert_eq!((first, end1, rest, end2), (b64(b"hello "), false, b64(b"world"), true));
        assert!(super::backup_append(dir.clone(), "notes.txt".into(), b64(b"x"), true).is_err());
        assert!(super::backup_remove(dir.clone(), "notes.txt".into(), false).is_err());
        super::backup_remove(dir.clone(), name, false).unwrap();
        assert!(super::backup_list(dir).is_empty() && d.join("notes.txt").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_name_from_the_container_becomes_a_plain_name_of_this_computer() {
        use crate::{download_name, numbered_name};
        assert_eq!(download_name("report.xlsx"), "report.xlsx");
        assert_eq!(download_name("out/2026/报表 终版.csv"), "报表 终版.csv");
        assert_eq!(download_name("../../.ssh/authorized_keys"), "authorized_keys");
        assert_eq!(download_name("C:\\Users\\x\\a.txt"), "a.txt");
        assert_eq!(download_name(".bashrc"), "bashrc", "never hidden");
        assert_eq!(download_name("a<b>:c|d?.txt"), "a_b__c_d_.txt");
        assert_eq!(download_name("line\nbreak.txt"), "line_break.txt");
        assert_eq!(download_name("trailing. . "), "trailing");
        assert_eq!(download_name(""), "file");
        assert_eq!(download_name("..."), "file");
        assert_eq!(download_name("con.txt"), "file-con.txt", "a device name of Windows");
        assert_eq!(download_name("LPT1"), "file-LPT1");
        assert_eq!(download_name("console.txt"), "console.txt");
        let long = download_name(&format!("{}.tar.gz", "名".repeat(400)));
        assert!(long.chars().count() <= 150 && long.ends_with(".gz"), "{long}");
        assert_eq!(numbered_name("report.xlsx", 0), "report.xlsx");
        assert_eq!(numbered_name("report.xlsx", 2), "report (2).xlsx");
        assert_eq!(numbered_name("Makefile", 1), "Makefile (1)");
    }


    #[test]
    fn only_a_sign_in_code_is_taken_from_the_clipboard() {
        use crate::sign_in_code_shape as ok;
        let a = "Ab12Cd34Ef56Gh78Ij90Kl12Mn34Op56Qr78St90Uv12Wx34";
        let b = "zz-Yy98Xx76_Ww54Vv32Uu10Tt98Ss76Rr54Qq32";
        assert!(ok(&format!("{a}#{b}")));
        for bad in [a.to_string(), format!("{a}#"), format!("{a}#{b}#x"), format!("{a} #{b}"), format!("https://x/{a}#{b}"), "short#code".into(), "my password is hunter2".into()] {
            assert!(!ok(&bad), "{bad}");
        }
    }

}

#[cfg(test)]
mod zoom_tests {
    #[test]
    fn a_zoom_that_makes_no_sense_is_not_taken() {
        let asked = [1.2, 0.0, -3.0, 9.0, f64::NAN, f64::INFINITY];
        assert_eq!(asked.map(super::zoom_within), [1.2, 0.6, 0.6, 2.0, 1.0, 1.0]);
    }
}
