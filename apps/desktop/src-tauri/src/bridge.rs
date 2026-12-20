//! A local bridge for other front ends on this computer, such as the VS Code extension:
//! a WebSocket server on 127.0.0.1 whose port and pairing token are in `bridge.json`
//! beside the app's settings (readable by this user only).
//!
//! The token in bridge.json only lets a program ask to be paired: the window asks the
//! owner ("<name> wants to connect"), and on a yes the program gets a key of its own,
//! kept here as a SHA-256 only (`bridge-clients.json`), with the scope it asked for.
//! Afterwards it signs in with that key. The owner sees the paired programs in the
//! settings and can remove any one, which also ends its connection.
//!
//! What a paired program may do is checked here, before the window runs anything:
//! - `normal` (any program by default): conversations, cloud files, reading state;
//!   deleting, exporting, changing Claude's settings and the like wait for the owner's
//!   yes in the window, each time; everything else is refused.
//! - `full` (the VS Code extension, which shows the whole interface): what the window
//!   does, but for what only the window may do: the server address and fingerprint,
//!   the safety switches, answering an action Claude asks the owner to allow, moving
//!   the account, Claude's sign-in, installing updates, and the bridge itself.
//!
//! Calls that pass run in the window (ui/bridge.js), with its identity, connection and
//! settings, and the answers go back. Every event the window gets is sent to the
//! clients too, and a new client first gets the latest state events.

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::{mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;

/// A connected program: its connection number, the paired program it signed in as, and
/// where its messages go.
struct Client {
    conn: u64,
    program: String,
    tx: mpsc::UnboundedSender<String>,
}

static CLIENTS: Mutex<Vec<Client>> = Mutex::new(Vec::new());
static LAST: Mutex<Vec<(String, Value)>> = Mutex::new(Vec::new());
static TOKEN: Mutex<String> = Mutex::new(String::new());
static DIR: Mutex<Option<PathBuf>> = Mutex::new(None);
/// Questions waiting for the owner in the window (pairing, a sensitive call).
static ASKS: Mutex<Option<HashMap<u64, oneshot::Sender<bool>>>> = Mutex::new(None);
static NEXT_ASK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
/// Events whose latest payload a new client needs to show the state as it is.
const STATE_EVENTS: [&str; 5] = ["c2ly-status", "c2ly-member", "c2ly-endpoint", "c2ly-policy", "c2ly-usage"];
/// How long the owner has to answer a question in the window.
const ASK_SECS: u64 = 120;
/// Paired programs kept at most.
const PROGRAMS_MAX: usize = 32;
/// Internal wire `request_id` prefix for company quota requests so concurrent window
/// and bridge callers cannot collide on the shared server connection.
const CQ_WIRE_PREFIX: &str = "c2q-wire-";
/// Maximum number of wire-to-caller mappings retained for reply routing (including
/// duplicate-reply isolation) before evicting the oldest entries.
const CQ_ENTRIES_MAX: usize = 512;
/// Retention window for wire-to-caller mappings.
const CQ_ENTRIES_TTL: Duration = Duration::from_secs(300);

/// Origin of a `control` request sharing the single server connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CqSource {
    Window,
    Bridge(u64),
}

#[derive(Clone, Debug)]
struct CqEntry {
    source: CqSource,
    orig_request_id: Option<String>,
    created_at: Instant,
}

#[derive(Debug, PartialEq, Eq)]
enum CqRoute {
    Broadcast,
    Direct { source: CqSource, payload: String },
    Drop,
}

#[derive(Default)]
struct CqBroker {
    seq: u64,
    entries: HashMap<String, CqEntry>,
    order: VecDeque<String>,
}

impl CqBroker {
    fn prune(&mut self) {
        while let Some(front) = self.order.front() {
            let stale = match self.entries.get(front) {
                Some(entry) => self.entries.len() > CQ_ENTRIES_MAX || entry.created_at.elapsed() > CQ_ENTRIES_TTL,
                None => true,
            };
            if !stale {
                break;
            }
            if let Some(id) = self.order.pop_front() {
                self.entries.remove(&id);
            }
        }
    }

    /// Assign a unique wire `request_id` for quota reads, settings and decisions and
    /// remember the caller's source + original `request_id` (if any).
    fn rewrite_outbound(&mut self, source: CqSource, msg: &mut c2ly_protocol::ClientMsg) -> Option<String> {
        let slot = match msg {
            c2ly_protocol::ClientMsg::CompanyQuotaGet { request_id } => request_id,
            c2ly_protocol::ClientMsg::CompanyQuotaSet { request_id, .. }
            | c2ly_protocol::ClientMsg::CompanyQuotaAccept { request_id, .. }
            | c2ly_protocol::ClientMsg::CompanyQuotaDecline { request_id, .. } => request_id,
            _ => return None,
        };
        self.prune();
        self.seq = self.seq.wrapping_add(1);
        let wire_id = format!("{CQ_WIRE_PREFIX}{}", self.seq);
        let orig = slot.take().filter(|s| !s.is_empty());
        *slot = Some(wire_id.clone());
        self.entries.insert(
            wire_id.clone(),
            CqEntry { source, orig_request_id: orig, created_at: Instant::now() },
        );
        self.order.push_back(wire_id.clone());
        self.prune();
        Some(wire_id)
    }

    fn rollback(&mut self, wire_id: &str) {
        self.entries.remove(wire_id);
    }

    /// Route an incoming `c2ly-chat` JSON payload: if it is a `company_quota` or
    /// `company_quota_error` event with a wire `request_id` we issued, restore the
    /// caller's original `request_id` (or omit it if none was given) and direct the
    /// event exclusively to that source.
    fn route_chat_event(&mut self, payload: &str) -> CqRoute {
        let Ok(mut v) = serde_json::from_str::<Value>(payload) else {
            return CqRoute::Broadcast;
        };
        if v["t"].as_str() != Some("event") {
            return CqRoute::Broadcast;
        }
        if !v["session"].as_str().unwrap_or("").is_empty() {
            return CqRoute::Broadcast;
        }
        if !matches!(
            v["kind"].as_str(),
            Some(c2ly_protocol::COMPANY_QUOTA_EVENT | c2ly_protocol::COMPANY_QUOTA_ERROR_EVENT)
        ) {
            return CqRoute::Broadcast;
        }
        let Some(text) = v["text"].as_str() else {
            return CqRoute::Broadcast;
        };
        let Ok(Value::Object(mut inner)) = serde_json::from_str::<Value>(text) else {
            return CqRoute::Broadcast;
        };
        let wire_rid = inner
            .get("request_id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let Some(wire_rid) = wire_rid else {
            // No request_id (e.g. legacy server reply): broadcast so unnegotiated GET detects it.
            return CqRoute::Broadcast;
        };
        if let Some(entry) = self.entries.get(&wire_rid).cloned() {
            match entry.orig_request_id {
                Some(orig) => {
                    inner.insert("request_id".into(), Value::String(orig));
                }
                None => {
                    inner.remove("request_id");
                }
            }
            v["text"] = Value::String(Value::Object(inner).to_string());
            return CqRoute::Direct { source: entry.source, payload: v.to_string() };
        }
        if wire_rid.starts_with(CQ_WIRE_PREFIX) {
            return CqRoute::Drop;
        }
        CqRoute::Broadcast
    }
}

static CQ_BROKER: Mutex<Option<CqBroker>> = Mutex::new(None);

/// Shared send layer for `control` requests from both the window and bridge clients.
pub fn send_control(source: CqSource, msg: Value) -> Result<(), String> {
    let mut msg: c2ly_protocol::ClientMsg =
        serde_json::from_value(msg).map_err(|e| format!("bad request: {e}"))?;
    let wire_id = CQ_BROKER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(CqBroker::default)
        .rewrite_outbound(source, &mut msg);
    if let Err(e) = c2ly_core::chat::send(msg) {
        if let Some(id) = wire_id {
            if let Some(b) = CQ_BROKER.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                b.rollback(&id);
            }
        }
        return Err(e.to_string());
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Normal,
    Full,
}

impl Scope {
    fn parse(s: &str) -> Option<Self> {
        match s {
            "normal" => Some(Self::Normal),
            "full" => Some(Self::Full),
            _ => None,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Full => "full",
        }
    }
}

/// What happens to a call.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    /// The owner is asked in the window first; the text names the request.
    Ask(String),
    Deny,
}

/// Commands of the window no bridge client may call: they change where the app
/// connects, its safety switches, its updates, or the bridge itself.
const WINDOW_ONLY_CMDS: &[&str] = &[
    "start", "set_consent", "set_consent_deny", "set_desktop", "set_writes_in_folder", "set_network", "set_hooks", "set_folders",
    "set_mcp", "import_mcp", "set_keep_running", "set_member_name", "consent_reply", "apply_update", "installer_code",
    "quit_app", "vscode_install", "bridge_reply", "bridge_answer", "bridge_programs", "bridge_forget",
];
/// Requests to the server only the window may send: moving the account, a new sign-in code, Claude's
/// sign-in, pairing a phone, per-step quota decisions, and the link's own.
const WINDOW_ONLY_MSGS: &[&str] = &[
    "company_quota_accept", "company_quota_decline",
    "transfer_start", "login_code_new", "account_login", "account_code", "account_logout", "account_token", "account_token_login",
    "mobile_pair", "companion_pair_start", "companion_list", "companion_revoke",
    "hello", "proof", "node_hello", "node_response", "node_stats", "echo",
];
/// A `normal` program's own commands (beside `control`).
const NORMAL_CMDS: &[&str] = &["chat_send", "chat_stop", "chat_list", "chat_history", "is_running", "__version", "__prefs"];
/// Requests a `normal` program sends freely.
const NORMAL_MSGS: &[&str] = &[
    "chat_list", "chat_send", "chat_stop", "chat_answer", "chat_rewind", "chat_history", "chat_export", "chat_transcript",
    "chat_search", "chat_rename", "chat_archive", "chat_refine", "file_put", "file_cancel", "file_list", "file_get",
    "cloud_undo", "sub_get", "account_get", "settings_get", "instructions_get", "memory_get", "plugins_get", "cloud_get",
    "limit_resets", "company_quota_get", "ticket_list", "ticket_get", "shop_get", "term_open", "term_input", "term_resize", "term_close",
    "term_list", "report", "account_ask",
];
/// Requests a `normal` program sends only after the owner's yes, each time.
const ASK_MSGS: &[&str] = &[
    "chat_delete", "chat_share", "file_remove", "export_mine", "shell_run", "settings_set", "instructions_set",
    "memory_set", "plugin_install", "plugin_remove", "sub_renew", "invoice_open", "limit_reset_use", "company_quota_set",
    "ticket_new", "ticket_reply", "ticket_close", "redeem_card", "redeem_month", "shop_order",
];

/// Whether a program of `scope` may make the call `cmd` with `args`.
pub fn verdict(scope: Scope, cmd: &str, args: &Value) -> Verdict {
    if WINDOW_ONLY_CMDS.contains(&cmd) || matches!(cmd, "company_quota_accept" | "company_quota_decline") {
        return Verdict::Deny;
    }
    let msg = (cmd == "control").then(|| args["msg"]["t"].as_str().unwrap_or(""));
    if let Some(t) = msg {
        if WINDOW_ONLY_MSGS.contains(&t) || t.is_empty() {
            return Verdict::Deny;
        }
    }
    match scope {
        Scope::Full => Verdict::Allow,
        Scope::Normal => match msg {
            Some(t) if NORMAL_MSGS.contains(&t) => Verdict::Allow,
            Some("company_quota_set") => match args["msg"].get("allowed").and_then(Value::as_bool) {
                Some(_) => Verdict::Ask(describe("company_quota_set", &args["msg"])),
                None => Verdict::Deny,
            },
            Some(t) if ASK_MSGS.contains(&t) => Verdict::Ask(describe(t, &args["msg"])),
            Some(_) => Verdict::Deny,
            None if NORMAL_CMDS.contains(&cmd) => Verdict::Allow,
            None => Verdict::Deny,
        },
    }
}

/// The request as the owner is asked about it: its type, and what it names.
fn describe(t: &str, msg: &Value) -> String {
    if t == "company_quota_set" {
        return match msg.get("allowed").and_then(Value::as_bool) {
            Some(true) => "开启公司额度（可能产生公司付费） (company_quota_set allowed=true)".to_string(),
            Some(false) => "关闭公司额度 (company_quota_set allowed=false)".to_string(),
            None => "company_quota_set".to_string(),
        };
    }
    let detail = ["session", "path", "id", "command", "ticket", "plan"]
        .iter()
        .find_map(|k| match &msg[*k] {
            Value::String(s) if !s.is_empty() => Some(s.chars().take(120).collect::<String>()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        });
    match detail {
        Some(d) => format!("{t} {d}"),
        None => t.to_string(),
    }
}

/// Emit an event to the window, and to every bridge client.
pub fn emit<P: serde::Serialize + Clone>(app: &AppHandle, name: &str, payload: P) {
    let _ = app.emit(name, payload.clone());
    let v = serde_json::to_value(payload).unwrap_or(Value::Null);
    if STATE_EVENTS.contains(&name) {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        last.retain(|(n, _)| n != name);
        last.push((name.to_string(), v.clone()));
    }
    let msg = json!({ "t": "event", "name": name, "payload": v }).to_string();
    CLIENTS.lock().unwrap_or_else(|e| e.into_inner()).retain(|c| c.tx.send(msg.clone()).is_ok());
}

/// Emit a `c2ly-chat` event, routing correlated `company_quota` / `company_quota_error`
/// replies back to their originating source with their original `request_id`.
pub fn emit_chat(app: &AppHandle, payload: String) {
    let route = CQ_BROKER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(CqBroker::default)
        .route_chat_event(&payload);
    match route {
        CqRoute::Broadcast => emit(app, "c2ly-chat", payload),
        CqRoute::Drop => {}
        CqRoute::Direct { source: CqSource::Window, payload } => {
            let _ = app.emit("c2ly-chat", payload);
        }
        CqRoute::Direct { source: CqSource::Bridge(conn), payload } => {
            let msg = json!({ "t": "event", "name": "c2ly-chat", "payload": payload }).to_string();
            let mut clients = CLIENTS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(pos) = clients.iter().position(|c| c.conn == conn) {
                if clients[pos].tx.send(msg).is_err() {
                    clients.remove(pos);
                }
            }
        }
    }
}

/// Send the latest state events to the window again: a reloaded page starts from its
/// defaults ("offline") while the device loop it reconnects to is still online.
pub fn replay(app: &AppHandle) {
    let last = LAST.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for (name, v) in last {
        let _ = app.emit(&name, v);
    }
}

/// The window's answer to a client's call.
pub fn reply(conn: u64, id: u64, ok: bool, value: Value) {
    let clients = CLIENTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(c) = clients.iter().find(|c| c.conn == conn) {
        let _ = c.tx.send(json!({ "t": "reply", "id": id, "ok": ok, "value": value }).to_string());
    }
}

/// The owner's answer to a question the bridge asked in the window.
pub fn answer(ask: u64, allow: bool) {
    if let Some(tx) = ASKS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).remove(&ask) {
        let _ = tx.send(allow);
    }
}

/// 256 random bits from the OS, as 64 hex characters.
fn random_hex() -> String {
    use base64::Engine;
    let raw = base64::engine::general_purpose::STANDARD.decode(c2ly_protocol::crypto::random_nonce()).unwrap_or_default();
    hex(&raw)
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn key_hash(key: &str) -> String {
    hex(&Sha256::digest(key.as_bytes()))
}

// ---- paired programs (bridge-clients.json) ---------------------------------------------

fn programs_path() -> Option<PathBuf> {
    DIR.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|d| d.join("bridge-clients.json"))
}

fn load_programs() -> Vec<Value> {
    programs_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str::<Vec<Value>>(&s).ok())
        .unwrap_or_default()
}

fn save_programs(list: &[Value]) {
    let Some(path) = programs_path() else { return };
    write_private(&path, &Value::Array(list.to_vec()).to_string());
}

/// Write a file only this user can read (on Unix; on Windows the user's own AppData).
fn write_private(path: &std::path::Path, body: &str) {
    let tmp = path.with_extension("tmp");
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let _ = std::fs::remove_file(&tmp);
        let Ok(mut f) = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp) else { return };
        if f.write_all(body.as_bytes()).is_err() {
            return;
        }
    }
    #[cfg(not(unix))]
    if std::fs::write(&tmp, body).is_err() {
        return;
    }
    let _ = std::fs::rename(&tmp, path);
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// The paired program a key belongs to: (its id, name, scope); its last use is noted.
fn program_of(key: &str) -> Option<(String, String, Scope)> {
    let h = key_hash(key);
    let mut list = load_programs();
    let p = list.iter_mut().find(|p| p["key"].as_str() == Some(h.as_str()))?;
    p["last"] = json!(now());
    let found = (
        p["id"].as_str()?.to_string(),
        p["name"].as_str().unwrap_or("").to_string(),
        Scope::parse(p["scope"].as_str().unwrap_or(""))?,
    );
    save_programs(&list);
    Some(found)
}

/// Keep a new paired program; its key is kept as a hash only. Returns its id.
fn add_program(name: &str, scope: Scope, key: &str) -> String {
    let id = random_hex()[..12].to_string();
    let mut list = load_programs();
    while list.len() >= PROGRAMS_MAX {
        // The one unused the longest makes room.
        let oldest = list.iter().enumerate().min_by_key(|(_, p)| p["last"].as_i64().unwrap_or(0)).map(|(i, _)| i).unwrap_or(0);
        list.remove(oldest);
    }
    list.push(json!({ "id": id, "name": name, "scope": scope.name(), "key": key_hash(key), "added": now(), "last": now() }));
    save_programs(&list);
    id
}

/// The paired programs, for the settings (no keys), and whether each is connected.
pub fn programs() -> Value {
    let online: Vec<String> = CLIENTS.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|c| c.program.clone()).collect();
    Value::Array(
        load_programs()
            .into_iter()
            .map(|p| {
                let id = p["id"].as_str().unwrap_or("").to_string();
                json!({ "id": id, "name": p["name"], "scope": p["scope"], "added": p["added"], "last": p["last"], "online": online.contains(&id) })
            })
            .collect(),
    )
}

/// Remove a paired program: its key stops working and its connections end.
pub fn forget(id: &str) {
    let mut list = load_programs();
    list.retain(|p| p["id"].as_str() != Some(id));
    save_programs(&list);
    // Dropping the sender ends the connection's writer, and so the connection.
    CLIENTS.lock().unwrap_or_else(|e| e.into_inner()).retain(|c| c.program != id);
}

// ---- asking the owner -----------------------------------------------------------------

/// Ask the owner in the window; no window, no answer in time or a no is a no.
async fn ask_owner(app: &AppHandle, what: Value) -> bool {
    let Some(w) = app.get_webview_window("main") else { return false };
    let id = NEXT_ASK.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let (tx, rx) = oneshot::channel();
    ASKS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(id, tx);
    let mut q = what;
    q["ask"] = json!(id);
    q["secs"] = json!(ASK_SECS);
    let lit = serde_json::to_string(&q.to_string()).unwrap_or_default();
    let _ = w.show();
    let _ = w.set_focus();
    let _ = w.eval(format!("window.__bridgeAsk && window.__bridgeAsk(JSON.parse({lit}))"));
    let got = tokio::time::timeout(Duration::from_secs(ASK_SECS + 5), rx).await;
    ASKS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).remove(&id);
    matches!(got, Ok(Ok(true)))
}

// ---- the server -----------------------------------------------------------------------

/// Listen on a free loopback port and write bridge.json.
pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let Ok(listener) = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await else { return };
        let Ok(addr) = listener.local_addr() else { return };
        let tok = random_hex();
        *TOKEN.lock().unwrap_or_else(|e| e.into_inner()) = tok.clone();
        if let Ok(dir) = app.path().app_config_dir() {
            let _ = std::fs::create_dir_all(&dir);
            *DIR.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.clone());
            // `bridge: 2`: the token only pairs; calls need the program's own key.
            let body = json!({ "port": addr.port(), "token": tok, "pid": std::process::id(), "version": env!("CARGO_PKG_VERSION"), "bridge": 2 });
            write_private(&dir.join("bridge.json"), &body.to_string());
        }
        let mut next = 0u64;
        while let Ok((stream, _)) = listener.accept().await {
            next += 1;
            tauri::async_runtime::spawn(serve(app.clone(), next, stream));
        }
    });
}

fn text(v: Value) -> Message {
    Message::Text(v.to_string())
}

/// The first message: a known program's key (`hello`), or a pairing request with the
/// token of bridge.json (`pair`). Returns (program id, scope), having answered it.
async fn sign_in<S, R>(app: &AppHandle, out: &mut S, inp: &mut R, first: &Value) -> Option<(String, Scope)>
where
    S: futures_util::Sink<Message> + Unpin,
    R: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    match first["t"].as_str() {
        Some("hello") => {
            let Some((id, _name, scope)) = first["key"].as_str().filter(|k| !k.is_empty()).and_then(program_of) else {
                let why = if first["token"].is_string() { "pair first: this app needs a key of its own (see bridge.json `bridge: 2`)" } else { "unknown key: pair again" };
                let _ = out.send(text(json!({ "t": "error", "error": why }))).await;
                return None;
            };
            Some((id, scope))
        }
        Some("pair") => {
            let expected = TOKEN.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if expected.is_empty() || first["token"].as_str() != Some(expected.as_str()) {
                let _ = out.send(text(json!({ "t": "error", "error": "wrong token" }))).await;
                return None;
            }
            let name: String = first["name"].as_str().unwrap_or("").trim().chars().filter(|c| !c.is_control()).take(60).collect();
            let scope = Scope::parse(first["scope"].as_str().unwrap_or("normal"));
            let (Some(scope), false) = (scope, name.is_empty()) else {
                let _ = out.send(text(json!({ "t": "error", "error": "pair needs a name and a scope (normal or full)" }))).await;
                return None;
            };
            // While the owner decides, the link is read on (its pings answered), and a
            // program that goes away ends the wait.
            let asked = ask_owner(app, json!({ "kind": "pair", "name": name, "scope": scope.name() }));
            let gone = async { while let Some(Ok(_)) = inp.next().await {} };
            let allowed = tokio::select! {
                yes = asked => yes,
                _ = gone => return None,
            };
            if !allowed {
                let _ = out.send(text(json!({ "t": "error", "error": "the owner did not allow this app" }))).await;
                return None;
            }
            let key = random_hex();
            let id = add_program(&name, scope, &key);
            let _ = out.send(text(json!({ "t": "paired", "key": key, "scope": scope.name() }))).await;
            Some((id, scope))
        }
        _ => None,
    }
}

async fn serve(app: AppHandle, conn: u64, stream: tokio::net::TcpStream) {
    let Ok(ws) = tokio_tungstenite::accept_async(stream).await else { return };
    let (mut out, mut inp) = ws.split();
    let first = match tokio::time::timeout(Duration::from_secs(10), inp.next()).await {
        Ok(Some(Ok(Message::Text(t)))) => serde_json::from_str::<Value>(&t).unwrap_or(Value::Null),
        _ => return,
    };
    let Some((program, scope)) = sign_in(&app, &mut out, &mut inp, &first).await else {
        let _ = out.send(Message::Close(None)).await;
        return;
    };
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    CLIENTS.lock().unwrap_or_else(|e| e.into_inner()).push(Client { conn, program: program.clone(), tx: tx.clone() });
    let state: Vec<Value> = LAST
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|(n, p)| json!({ "name": n, "payload": p }))
        .collect();
    let _ = tx.send(json!({ "t": "hello", "version": env!("CARGO_PKG_VERSION"), "scope": scope.name(), "state": state }).to_string());
    drop(tx);
    let writer = tauri::async_runtime::spawn(async move {
        while let Some(m) = rx.recv().await {
            if out.send(Message::Text(m)).await.is_err() {
                break;
            }
        }
        let _ = out.send(Message::Close(None)).await;
    });
    let name = load_programs().into_iter().find(|p| p["id"].as_str() == Some(program.as_str())).and_then(|p| p["name"].as_str().map(str::to_string)).unwrap_or_default();
    loop {
        let m = tokio::select! {
            m = inp.next() => m,
            _ = closed(conn) => break,
        };
        let Some(Ok(m)) = m else { break };
        let Message::Text(t) = m else { continue };
        let Ok(v) = serde_json::from_str::<Value>(&t) else { continue };
        if v["t"] != "invoke" {
            continue;
        }
        let id = v["id"].as_u64().unwrap_or(0);
        let cmd = v["cmd"].as_str().unwrap_or("").to_string();
        let args = if v["args"].is_object() { v["args"].clone() } else { json!({}) };
        match verdict(scope, &cmd, &args) {
            Verdict::Allow => run(&app, conn, id, &cmd, args),
            Verdict::Deny => {
                reply(conn, id, false, json!(format!("not allowed over the bridge: {cmd}; do this in the C2 Cloud window")));
            }
            Verdict::Ask(what) => {
                // Asked in a task of its own, so the program's other calls go on meanwhile.
                let (app2, cmd2) = (app.clone(), cmd.clone());
                let mut q = json!({ "kind": "call", "name": name, "what": what });
                if cmd == "control" && args["msg"]["t"].as_str() == Some("company_quota_set") {
                    if let Some(allowed) = args["msg"].get("allowed").and_then(Value::as_bool) {
                        q["i18n"] = json!(if allowed { "bridge.cqAllowOn" } else { "bridge.cqAllowOff" });
                        q["danger"] = json!(allowed);
                    }
                }
                tauri::async_runtime::spawn(async move {
                    if ask_owner(&app2, q).await {
                        run(&app2, conn, id, &cmd2, args);
                    } else {
                        reply(conn, id, false, json!("the owner did not allow this"));
                    }
                });
            }
        }
    }
    CLIENTS.lock().unwrap_or_else(|e| e.into_inner()).retain(|c| c.conn != conn);
    writer.abort();
}

/// Resolves once the connection was removed (its program forgotten).
async fn closed(conn: u64) {
    loop {
        if !CLIENTS.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|c| c.conn == conn) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// Hand a call that passed to the window (or directly to the shared `control` send layer).
fn run(app: &AppHandle, conn: u64, id: u64, cmd: &str, args: Value) {
    let Some(w) = app.get_webview_window("main") else {
        reply(conn, id, false, json!("the C2 window is not open"));
        return;
    };
    if cmd == "control" {
        let Some(msg) = args.get("msg").cloned() else {
            reply(conn, id, false, json!("bad request: missing msg"));
            return;
        };
        match send_control(CqSource::Bridge(conn), msg) {
            Ok(()) => reply(conn, id, true, Value::Null),
            Err(e) => reply(conn, id, false, json!(e)),
        }
        return;
    }
    let call = json!({ "client": conn, "id": id, "cmd": cmd, "args": args });
    let lit = serde_json::to_string(&call.to_string()).unwrap_or_default();
    let _ = w.eval(format!("window.__bridgeInvoke && window.__bridgeInvoke(JSON.parse({lit}))"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctl(t: &str) -> Value {
        json!({ "msg": { "t": t, "session": "s1" } })
    }

    #[test]
    fn a_normal_program_chats_but_asks_or_is_refused_for_the_rest() {
        assert_eq!(verdict(Scope::Normal, "chat_send", &json!({ "text": "hi" })), Verdict::Allow);
        assert_eq!(verdict(Scope::Normal, "control", &ctl("chat_list")), Verdict::Allow);
        assert_eq!(verdict(Scope::Normal, "control", &ctl("file_get")), Verdict::Allow);
        assert_eq!(verdict(Scope::Normal, "control", &ctl("company_quota_get")), Verdict::Allow);
        assert_eq!(
            verdict(Scope::Normal, "control", &json!({ "msg": { "t": "company_quota_get", "request_id": "cq-1" } })),
            Verdict::Allow
        );
        assert_eq!(verdict(Scope::Normal, "control", &ctl("chat_delete")), Verdict::Ask("chat_delete s1".into()));
        assert!(matches!(verdict(Scope::Normal, "control", &ctl("settings_set")), Verdict::Ask(_)));
        // Missing or non-boolean `allowed` on company_quota_set is denied for normal programs.
        assert_eq!(verdict(Scope::Normal, "control", &ctl("company_quota_set")), Verdict::Deny);
        assert_eq!(
            verdict(Scope::Normal, "control", &json!({ "msg": { "t": "company_quota_set", "allowed": "true" } })),
            Verdict::Deny
        );
        assert!(matches!(
            verdict(Scope::Normal, "control", &json!({ "msg": { "t": "company_quota_set", "allowed": false, "request_id": "cq-2" } })),
            Verdict::Ask(_)
        ));
        assert!(matches!(
            verdict(Scope::Normal, "control", &json!({ "msg": { "t": "company_quota_set", "allowed": true, "request_id": "cq-3" } })),
            Verdict::Ask(_)
        ));
        for t in ["chat_delete_all", "transfer_start", "login_code_new", "account_logout", "conv_stored", "mobile_pair", "companion_pair_start", "companion_list", "companion_revoke", "import_chunk", "made_up"] {
            assert_eq!(verdict(Scope::Normal, "control", &ctl(t)), Verdict::Deny, "{t}");
        }
        for c in ["run_shell", "file_read", "read_text", "consent_reply", "start", "set_consent", "list_dir", "__recent", "bridge_forget"] {
            assert_eq!(verdict(Scope::Normal, c, &json!({})), Verdict::Deny, "{c}");
        }
    }

    #[test]
    fn a_full_program_does_what_the_window_does_but_the_window_only_part() {
        for c in ["run_shell", "list_dir", "file_read", "conv_begin", "__recent", "pause"] {
            assert_eq!(verdict(Scope::Full, c, &json!({})), Verdict::Allow, "{c}");
        }
        assert_eq!(verdict(Scope::Full, "control", &ctl("chat_delete_all")), Verdict::Allow);
        assert_eq!(verdict(Scope::Full, "control", &ctl("company_quota_get")), Verdict::Allow);
        assert_eq!(verdict(Scope::Full, "control", &ctl("company_quota_set")), Verdict::Allow);
        for c in ["start", "consent_reply", "set_consent", "set_desktop", "set_network", "set_folders", "set_mcp", "apply_update", "bridge_reply", "bridge_forget", "vscode_install"] {
            assert_eq!(verdict(Scope::Full, c, &json!({})), Verdict::Deny, "{c}");
        }
        for t in ["transfer_start", "account_login", "account_token", "mobile_pair", "companion_pair_start", "companion_list", "companion_revoke", "hello", ""] {
            assert_eq!(verdict(Scope::Full, "control", &ctl(t)), Verdict::Deny, "{t:?}");
        }
        // A control call with no message type is refused, whatever the scope.
        assert_eq!(verdict(Scope::Full, "control", &json!({})), Verdict::Deny);
    }

    #[test]
    fn the_asked_request_names_what_it_touches() {
        assert_eq!(describe("file_remove", &json!({ "t": "file_remove", "id": "", "path": "a/b.txt" })), "file_remove a/b.txt");
        assert_eq!(describe("ticket_close", &json!({ "ticket": 7 })), "ticket_close 7");
        assert_eq!(describe("export_mine", &json!({ "work": true })), "export_mine");
    }

    #[test]
    fn keys_are_kept_as_hashes_and_found_again() {
        let dir = std::env::temp_dir().join(format!("c2-bridge-test-{}", random_hex()));
        std::fs::create_dir_all(&dir).unwrap();
        *DIR.lock().unwrap() = Some(dir.clone());
        let key = random_hex();
        let id = add_program("Test app", Scope::Normal, &key);
        let stored = std::fs::read_to_string(dir.join("bridge-clients.json")).unwrap();
        assert!(!stored.contains(&key), "the key itself is not kept");
        assert_eq!(program_of(&key).map(|p| (p.0, p.2)), Some((id.clone(), Scope::Normal)));
        assert!(program_of(&random_hex()).is_none());
        forget(&id);
        assert!(program_of(&key).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn company_quota_decisions_are_window_only_and_correlated() {
        for t in ["company_quota_accept", "company_quota_decline"] {
            let args = json!({"msg": {"t": t, "offer_id": "abc", "request_id": "orig"}});
            for scope in [Scope::Normal, Scope::Full] {
                assert_eq!(verdict(scope, "control", &args), Verdict::Deny);
                assert_eq!(verdict(scope, t, &args), Verdict::Deny);
            }
            let mut broker = CqBroker::default();
            let mut msg = serde_json::from_value(args["msg"].clone()).unwrap();
            let wire = broker.rewrite_outbound(CqSource::Window, &mut msg).unwrap();
            assert_ne!(wire, "orig");
            assert_eq!(serde_json::to_value(msg).unwrap()["request_id"], wire);
        }
    }

    #[test]
    fn company_quota_control_accepts_optional_request_id() {
        use c2ly_protocol::ClientMsg;
        for (raw, expected) in [
            (json!({ "t": "company_quota_get" }), None),
            (json!({ "t": "company_quota_get", "request_id": "" }), None),
            (json!({ "t": "company_quota_get", "request_id": null }), None),
            (json!({ "t": "company_quota_get", "request_id": "cq-1" }), Some("cq-1")),
        ] {
            assert_eq!(verdict(Scope::Normal, "control", &json!({ "msg": raw })), Verdict::Allow);
            match serde_json::from_value::<ClientMsg>(raw).unwrap() {
                ClientMsg::CompanyQuotaGet { request_id } => assert_eq!(request_id.as_deref(), expected),
                other => panic!("expected CompanyQuotaGet, got {other:?}"),
            }
        }
        for (raw, expected) in [
            (json!({ "t": "company_quota_set", "allowed": false }), None),
            (json!({ "t": "company_quota_set", "allowed": false, "request_id": "" }), None),
            (json!({ "t": "company_quota_set", "allowed": false, "request_id": null }), None),
            (json!({ "t": "company_quota_set", "allowed": false, "request_id": "cq-2" }), Some("cq-2")),
        ] {
            assert!(matches!(verdict(Scope::Normal, "control", &json!({ "msg": raw })), Verdict::Ask(_)));
            match serde_json::from_value::<ClientMsg>(raw).unwrap() {
                ClientMsg::CompanyQuotaSet { allowed, request_id } => {
                    assert!(!allowed);
                    assert_eq!(request_id.as_deref(), expected);
                }
                other => panic!("expected CompanyQuotaSet, got {other:?}"),
            }
        }
    }

    #[test]
    fn company_quota_replies_parse_proto2_closed_and_legacy_shapes() {
        use c2ly_protocol::{CompanyQuotaError, CompanyQuotaReply, COMPANY_QUOTA_PROTO};

        // Closed reply when company quota is disabled: switch off, no balance fields.
        let closed: CompanyQuotaReply = serde_json::from_value(json!({
            "proto": COMPANY_QUOTA_PROTO,
            "request_id": "cq-off",
            "allowed": false,
            "closed": true,
            "company_quota_unavailable": true
        })).unwrap();
        assert_eq!(closed.proto, Some(2));
        assert_eq!(closed.request_id.as_deref(), Some("cq-off"));
        assert_eq!(closed.allowed, Some(false));
        assert_eq!(closed.closed, Some(true));
        assert_eq!(closed.company_quota_unavailable, Some(true));
        assert_eq!(closed.balance_micro, None);
        assert_eq!(closed.available_micro, None);

        // Legacy reply without proto still parses so the client can detect proto < 2.
        let legacy: CompanyQuotaReply = serde_json::from_value(json!({
            "allowed": true,
            "balance_micro": 0
        })).unwrap();
        assert_eq!(legacy.proto, None);
        assert_eq!(legacy.allowed, Some(true));

        // Proto 2 and legacy company_quota_error replies both parse.
        let err_v2: CompanyQuotaError = serde_json::from_value(json!({
            "proto": 2,
            "request_id": "cq-err",
            "message": "company quota is currently disabled or unavailable"
        })).unwrap();
        assert_eq!(err_v2.proto, Some(2));
        assert_eq!(err_v2.request_id.as_deref(), Some("cq-err"));

        let err_legacy: CompanyQuotaError = serde_json::from_value(json!({
            "message": "disabled"
        })).unwrap();
        assert_eq!(err_legacy.proto, None);
        assert_eq!(err_legacy.request_id, None);
    }

    #[test]
    fn company_quota_set_confirmation_distinguishes_enable_vs_disable() {
        use c2ly_protocol::ClientMsg;

        let enable_raw = json!({ "t": "company_quota_set", "allowed": true, "request_id": "cq-on" });
        let disable_raw = json!({ "t": "company_quota_set", "allowed": false, "request_id": "cq-off" });

        let Verdict::Ask(enable_text) = verdict(Scope::Normal, "control", &json!({ "msg": enable_raw })) else {
            panic!("expected Verdict::Ask for allowed=true");
        };
        let Verdict::Ask(disable_text) = verdict(Scope::Normal, "control", &json!({ "msg": disable_raw })) else {
            panic!("expected Verdict::Ask for allowed=false");
        };

        assert_ne!(enable_text, disable_text);
        assert!(enable_text.contains("开启公司额度（可能产生公司付费）"), "got: {enable_text}");
        assert!(enable_text.contains("allowed=true"), "got: {enable_text}");
        assert!(!enable_text.contains("关闭公司额度"), "got: {enable_text}");

        assert!(disable_text.contains("关闭公司额度"), "got: {disable_text}");
        assert!(disable_text.contains("allowed=false"), "got: {disable_text}");
        assert!(!disable_text.contains("开启公司额度"), "got: {disable_text}");
        assert!(!disable_text.contains("可能产生公司付费"), "got: {disable_text}");

        // Verify the submitted ClientMsg booleans match the confirmation direction.
        match serde_json::from_value::<ClientMsg>(enable_raw).unwrap() {
            ClientMsg::CompanyQuotaSet { allowed, .. } => assert!(allowed),
            other => panic!("expected CompanyQuotaSet, got {other:?}"),
        }
        match serde_json::from_value::<ClientMsg>(disable_raw).unwrap() {
            ClientMsg::CompanyQuotaSet { allowed, .. } => assert!(!allowed),
            other => panic!("expected CompanyQuotaSet, got {other:?}"),
        }

        // Missing or non-boolean allowed must be denied rather than showing an ambiguous prompt.
        for bad in [
            json!({ "t": "company_quota_set" }),
            json!({ "t": "company_quota_set", "allowed": null }),
            json!({ "t": "company_quota_set", "allowed": "false" }),
            json!({ "t": "company_quota_set", "allowed": 1 }),
        ] {
            assert_eq!(verdict(Scope::Normal, "control", &json!({ "msg": bad })), Verdict::Deny, "{bad}");
        }
    }

    #[test]
    fn cq_broker_isolates_colliding_request_ids_across_window_and_bridge() {
        use c2ly_protocol::{ClientMsg, COMPANY_QUOTA_ERROR_EVENT, COMPANY_QUOTA_EVENT};

        let mut broker = CqBroker::default();

        // Window sends SET allowed=false with caller ID "same-id".
        let mut win_msg = ClientMsg::CompanyQuotaSet { allowed: false, request_id: Some("same-id".into()) };
        let win_wire = broker.rewrite_outbound(CqSource::Window, &mut win_msg).expect("window wire id");
        // Bridge client 7 sends GET with the EXACT SAME caller ID "same-id".
        let mut br_msg = ClientMsg::CompanyQuotaGet { request_id: Some("same-id".into()) };
        let br_wire = broker.rewrite_outbound(CqSource::Bridge(7), &mut br_msg).expect("bridge wire id");
        // Bridge client 8 sends GET with NO caller ID.
        let mut br_noid_msg = ClientMsg::CompanyQuotaGet { request_id: None };
        let br_noid_wire = broker.rewrite_outbound(CqSource::Bridge(8), &mut br_noid_msg).expect("bridge no-id wire id");

        assert_ne!(win_wire, br_wire);
        assert_ne!(win_wire, br_noid_wire);
        assert_ne!(br_wire, br_noid_wire);
        match &win_msg {
            ClientMsg::CompanyQuotaSet { allowed, request_id } => {
                assert!(!allowed);
                assert_eq!(request_id.as_deref(), Some(win_wire.as_str()));
            }
            other => panic!("unexpected {other:?}"),
        }
        match &br_msg {
            ClientMsg::CompanyQuotaGet { request_id } => assert_eq!(request_id.as_deref(), Some(br_wire.as_str())),
            other => panic!("unexpected {other:?}"),
        }
        match &br_noid_msg {
            ClientMsg::CompanyQuotaGet { request_id } => assert_eq!(request_id.as_deref(), Some(br_noid_wire.as_str())),
            other => panic!("unexpected {other:?}"),
        }

        // Bridge client 7's GET reply (allowed=true) arrives FIRST: routed ONLY to Bridge(7) with "same-id".
        let br_reply = json!({
            "t": "event", "session": "", "kind": COMPANY_QUOTA_EVENT,
            "text": json!({ "proto": 2, "request_id": br_wire, "allowed": true }).to_string(),
        }).to_string();
        match broker.route_chat_event(&br_reply) {
            CqRoute::Direct { source, payload } => {
                assert_eq!(source, CqSource::Bridge(7));
                let ev: Value = serde_json::from_str(&payload).unwrap();
                let inner: Value = serde_json::from_str(ev["text"].as_str().unwrap()).unwrap();
                assert_eq!(inner["request_id"].as_str(), Some("same-id"));
                assert_eq!(inner["allowed"].as_bool(), Some(true));
            }
            other => panic!("expected Direct to Bridge(7), got {other:?}"),
        }

        // Window's SET reply (allowed=false) arrives NEXT: routed ONLY to Window with "same-id".
        let win_reply = json!({
            "t": "event", "session": "", "kind": COMPANY_QUOTA_EVENT,
            "text": json!({ "proto": 2, "request_id": win_wire, "allowed": false }).to_string(),
        }).to_string();
        match broker.route_chat_event(&win_reply) {
            CqRoute::Direct { source, payload } => {
                assert_eq!(source, CqSource::Window);
                let ev: Value = serde_json::from_str(&payload).unwrap();
                let inner: Value = serde_json::from_str(ev["text"].as_str().unwrap()).unwrap();
                assert_eq!(inner["request_id"].as_str(), Some("same-id"));
                assert_eq!(inner["allowed"].as_bool(), Some(false));
            }
            other => panic!("expected Direct to Window, got {other:?}"),
        }

        // Duplicate reply for Bridge(7) still goes ONLY to Bridge(7), never leaks to Window.
        assert!(matches!(
            broker.route_chat_event(&br_reply),
            CqRoute::Direct { source: CqSource::Bridge(7), .. }
        ));

        // Bridge client 8 (which omitted request_id) receives its reply with request_id stripped.
        let br_noid_err = json!({
            "t": "event", "session": "", "kind": COMPANY_QUOTA_ERROR_EVENT,
            "text": json!({ "proto": 2, "request_id": br_noid_wire, "message": "unavailable" }).to_string(),
        }).to_string();
        match broker.route_chat_event(&br_noid_err) {
            CqRoute::Direct { source, payload } => {
                assert_eq!(source, CqSource::Bridge(8));
                let ev: Value = serde_json::from_str(&payload).unwrap();
                let inner: Value = serde_json::from_str(ev["text"].as_str().unwrap()).unwrap();
                assert!(inner.get("request_id").is_none());
                assert_eq!(inner["message"].as_str(), Some("unavailable"));
            }
            other => panic!("expected Direct to Bridge(8), got {other:?}"),
        }

        // Rolled-back wire ID is dropped rather than broadcast to other callers.
        let mut failed_msg = ClientMsg::CompanyQuotaGet { request_id: Some("x".into()) };
        let failed_wire = broker.rewrite_outbound(CqSource::Bridge(9), &mut failed_msg).unwrap();
        broker.rollback(&failed_wire);
        let stale_reply = json!({
            "t": "event", "session": "", "kind": COMPANY_QUOTA_EVENT,
            "text": json!({ "proto": 2, "request_id": failed_wire, "allowed": true }).to_string(),
        }).to_string();
        assert_eq!(broker.route_chat_event(&stale_reply), CqRoute::Drop);

        // Legacy reply with no request_id broadcasts so initial old-server detection works.
        let legacy = json!({
            "t": "event", "session": "", "kind": COMPANY_QUOTA_EVENT,
            "text": json!({ "allowed": true, "balance_micro": 0 }).to_string(),
        }).to_string();
        assert_eq!(broker.route_chat_event(&legacy), CqRoute::Broadcast);

        // Non-company-quota chat events continue to broadcast normally.
        let other_ev = json!({ "t": "event", "session": "s1", "kind": "text", "text": "hi" }).to_string();
        assert_eq!(broker.route_chat_event(&other_ev), CqRoute::Broadcast);
    }
}
