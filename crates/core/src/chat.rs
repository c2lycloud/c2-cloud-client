//! Conversations from the device's side (M8.1), and the owner's requests about their
//! Claude Code on the server (settings, instructions, sign-in; M8.3): what the owner types goes up the
//! control plane; what Claude does comes back as `chat:<json>` log lines, which the
//! desktop window renders and the CLI prints.
//!
//! The outbox is process-wide because the window and the connection loop live apart:
//! [`send`] works whenever a connection is up, and fails (rather than queueing) when
//! none is, so the owner knows the message did not leave.

use anyhow::{anyhow, Result};
use c2ly_protocol::{ClientMsg, ServerMsg};
use std::sync::Mutex;
use tokio::sync::mpsc;

static OUTBOX: Mutex<Option<mpsc::UnboundedSender<ClientMsg>>> = Mutex::new(None);

/// Called by the connection loop once logged in: messages sent from now on go to it.
pub(crate) fn connect() -> mpsc::UnboundedReceiver<ClientMsg> {
    let (tx, rx) = mpsc::unbounded_channel();
    crate::forward::reset();
    *OUTBOX.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
    rx
}

/// Clear the process-wide outbox immediately when stopping or tearing down a connection,
/// so no late control request can be delivered to a retiring loop.
pub fn disconnect() {
    *OUTBOX.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Send a conversation message to the server.
pub fn send(msg: ClientMsg) -> Result<()> {
    let outbox = OUTBOX.lock().unwrap_or_else(|e| e.into_inner());
    match outbox.as_ref() {
        Some(tx) if tx.send(msg).is_ok() => Ok(()),
        _ => Err(anyhow!("not connected to the server")),
    }
}

/// The log line for a conversation frame from the server, if `buf` is one.
pub(crate) fn line(buf: &[u8]) -> Option<String> {
    let v = match c2ly_protocol::decode::<ServerMsg>(buf).ok()? {
        ServerMsg::ChatEvent { session, kind, text } => {
            serde_json::json!({ "t": "event", "session": session, "kind": kind, "text": text })
        }
        ServerMsg::ChatSessions { sessions } => serde_json::json!({ "t": "sessions", "sessions": sessions }),
        ServerMsg::ChatHistory { session, events, more, before } => {
            serde_json::json!({ "t": "history", "session": session, "events": events, "more": more, "before": before })
        }
        ServerMsg::ChatTranscript { session, text, done } => {
            serde_json::json!({ "t": "transcript", "session": session, "text": text, "done": done })
        }
        ServerMsg::Settings { values } => serde_json::json!({ "t": "settings", "values": values }),
        ServerMsg::Instructions { text } => serde_json::json!({ "t": "instructions", "text": text }),
        ServerMsg::Account { state } => serde_json::json!({ "t": "account", "state": state }),
        ServerMsg::Cloud { state } => serde_json::json!({ "t": "cloud", "state": state }),
        ServerMsg::Plugins { state } => serde_json::json!({ "t": "plugins", "state": state }),
        ServerMsg::Memory { state } => serde_json::json!({ "t": "memory", "state": state }),
        ServerMsg::Agents { state } => serde_json::json!({ "t": "agents", "state": state }),
        ServerMsg::CardResult { ok, message, expires_at } => {
            serde_json::json!({ "t": "card", "ok": ok, "message": message, "expires_at": expires_at })
        }
        _ => return None,
    };
    Some(format!("chat:{v}"))
}

#[cfg(test)]
mod tests {
    use c2ly_protocol::ServerMsg;

    // The assistants' list reaches the window (it was dropped here, so the app never
    // offered ChatGPT or Gemini).
    #[test]
    fn the_assistants_list_reaches_the_window() {
        let msg = ServerMsg::Agents { state: serde_json::json!({ "on": true, "agents": [{ "id": "codex" }] }) };
        let line = super::line(&c2ly_protocol::encode(&msg).unwrap()).expect("forwarded");
        let v: serde_json::Value = serde_json::from_str(line.strip_prefix("chat:").unwrap()).unwrap();
        assert_eq!((v["t"].as_str(), v["state"]["agents"][0]["id"].as_str()), (Some("agents"), Some("codex")));
    }
}
