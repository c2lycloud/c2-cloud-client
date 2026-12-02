//! A local bridge for other front ends on this computer, such as the VS Code extension:
//! a WebSocket server on 127.0.0.1 whose port and token are in `bridge.json` beside the
//! app's settings (readable by this user only). A client sends the same `invoke` calls
//! the window makes; the window runs them (ui/bridge.js), with its own identity,
//! connection and settings, and the answers go back. Every event the window gets is
//! sent to the clients too, and a new client first gets the latest state events.

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

static CLIENTS: Mutex<Vec<(u64, mpsc::UnboundedSender<String>)>> = Mutex::new(Vec::new());
static LAST: Mutex<Vec<(String, Value)>> = Mutex::new(Vec::new());
static TOKEN: Mutex<String> = Mutex::new(String::new());
/// Events whose latest payload a new client needs to show the state as it is.
const STATE_EVENTS: [&str; 5] = ["c2ly-status", "c2ly-member", "c2ly-endpoint", "c2ly-policy", "c2ly-usage"];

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
    CLIENTS.lock().unwrap_or_else(|e| e.into_inner()).retain(|(_, tx)| tx.send(msg.clone()).is_ok());
}

/// The window's answer to a client's call.
pub fn reply(client: u64, id: u64, ok: bool, value: Value) {
    let clients = CLIENTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, tx)) = clients.iter().find(|(c, _)| *c == client) {
        let _ = tx.send(json!({ "t": "reply", "id": id, "ok": ok, "value": value }).to_string());
    }
}

/// 256 random bits, from the OS-seeded keys of the standard hasher.
fn token() -> String {
    use std::hash::{BuildHasher, Hasher};
    (0..4u64)
        .map(|i| {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u64(i);
            format!("{:016x}", h.finish())
        })
        .collect()
}

/// Listen on a free loopback port and write bridge.json.
pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let Ok(listener) = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await else { return };
        let Ok(addr) = listener.local_addr() else { return };
        let tok = token();
        *TOKEN.lock().unwrap_or_else(|e| e.into_inner()) = tok.clone();
        if let Ok(dir) = app.path().app_config_dir() {
            let _ = std::fs::create_dir_all(&dir);
            let path = dir.join("bridge.json");
            let body = json!({ "port": addr.port(), "token": tok, "pid": std::process::id(), "version": env!("CARGO_PKG_VERSION") });
            let _ = std::fs::write(&path, body.to_string());
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
            }
        }
        let mut next = 0u64;
        while let Ok((stream, _)) = listener.accept().await {
            next += 1;
            tauri::async_runtime::spawn(serve(app.clone(), next, stream));
        }
    });
}

async fn serve(app: AppHandle, id: u64, stream: tokio::net::TcpStream) {
    let Ok(ws) = tokio_tungstenite::accept_async(stream).await else { return };
    let (mut out, mut inp) = ws.split();
    // The token first, or nothing.
    let hello = match inp.next().await {
        Some(Ok(Message::Text(t))) => t,
        _ => return,
    };
    let v: Value = serde_json::from_str(&hello).unwrap_or(Value::Null);
    let expected = TOKEN.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if v["t"] != "hello" || expected.is_empty() || v["token"].as_str() != Some(expected.as_str()) {
        let _ = out.send(Message::Close(None)).await;
        return;
    }
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    CLIENTS.lock().unwrap_or_else(|e| e.into_inner()).push((id, tx.clone()));
    let state: Vec<Value> = LAST
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|(n, p)| json!({ "name": n, "payload": p }))
        .collect();
    let _ = tx.send(json!({ "t": "hello", "version": env!("CARGO_PKG_VERSION"), "state": state }).to_string());
    let writer = tauri::async_runtime::spawn(async move {
        while let Some(m) = rx.recv().await {
            if out.send(Message::Text(m)).await.is_err() {
                break;
            }
        }
    });
    while let Some(Ok(m)) = inp.next().await {
        let Message::Text(t) = m else { continue };
        let Ok(v) = serde_json::from_str::<Value>(&t) else { continue };
        if v["t"] != "invoke" {
            continue;
        }
        let call = json!({ "client": id, "id": v["id"], "cmd": v["cmd"], "args": v["args"] });
        match app.get_webview_window("main") {
            Some(w) => {
                let lit = serde_json::to_string(&call.to_string()).unwrap_or_default();
                let _ = w.eval(format!("window.__bridgeInvoke && window.__bridgeInvoke(JSON.parse({lit}))"));
            }
            None => reply(id, v["id"].as_u64().unwrap_or(0), false, json!("the C2 window is not open")),
        }
    }
    CLIENTS.lock().unwrap_or_else(|e| e.into_inner()).retain(|(c, _)| *c != id);
    writer.abort();
}
