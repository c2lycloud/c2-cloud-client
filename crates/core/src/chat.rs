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

/// The way to the server over the line there is now, or was last: closed with it.
pub(crate) fn present() -> Option<mpsc::UnboundedSender<ClientMsg>> {
    OUTBOX.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Send a conversation message to the server.
pub fn send(mut msg: ClientMsg) -> Result<()> {
    let outbox = OUTBOX.lock().unwrap_or_else(|e| e.into_inner());
    let gone = || anyhow!("not connected to the server");
    let tx = outbox.as_ref().filter(|tx| !tx.is_closed()).ok_or_else(gone)?;
    if let ClientMsg::ChatSend { session: Some(s), id, .. } = &mut msg {
        // Every one has a number: a stop names it.
        crate::kept::said(s, id.get_or_insert_with(number))?;
    }
    // Named on the line before, this server would end whatever is there now. It is owed.
    if names_what(&msg) && !crate::kept::stops_read() {
        return Err(anyhow!("this server cannot be told which turn to stop"));
    }
    tx.send(msg).map_err(|_| gone())
}

/// As if it had been let through to a line that was just replaced.
#[cfg(test)]
pub(crate) fn send_unchecked(msg: ClientMsg) {
    if let Some(tx) = OUTBOX.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        let _ = tx.send(msg);
    }
}

/// A stop of one turn or of certain messages, which an older server reads as one of whatever is
/// there. (`-`: a conversation from before turns had names, as every one of such a server.)
pub(crate) fn names_what(msg: &ClientMsg) -> bool {
    matches!(msg, ClientMsg::ChatStop { turn, ids, .. } if turn.as_deref().is_some_and(|t| t != "-") || !ids.is_empty())
}

/// A number of its own for a message that came without one.
fn number() -> String {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    format!("c-{at:x}-{}", N.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}

/// The log line for a conversation frame from the server, if `buf` is one.
pub(crate) fn line(buf: &[u8]) -> Option<String> {
    let v = match c2ly_protocol::decode::<ServerMsg>(buf).ok()? {
        ServerMsg::ChatEvent { session, kind, text, .. } => {
            serde_json::json!({ "t": "event", "session": session, "kind": kind, "text": text })
        }
        ServerMsg::ChatSessions { sessions, organize, lead } => {
            serde_json::json!({ "t": "sessions", "sessions": sessions, "organize": organize, "lead": lead })
        }
        ServerMsg::ChatHistory { session, events, more, before, live, so_far } => {
            serde_json::json!({ "t": "history", "session": session, "events": events, "more": more, "before": before, "live": live, "so_far": so_far })
        }
        ServerMsg::ChatTranscript { session, text, done } => {
            serde_json::json!({ "t": "transcript", "session": session, "text": text, "done": done })
        }
        ServerMsg::ChatDeleted { sessions } => serde_json::json!({ "t": "deleted", "sessions": sessions }),
        ServerMsg::ChatSearchHits { q, hits } => serde_json::json!({ "t": "chat_search_hits", "q": q, "hits": hits }),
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

/// The server has dealt with the stop of this turn: for the window that asked for it.
pub(crate) fn stopped_line(session: &str, turn: Option<&str>) -> String {
    format!("chat:{}", serde_json::json!({ "t": "stopped", "session": session, "turn": turn }))
}

#[cfg(test)]
mod tests {
    use c2ly_protocol::ServerMsg;

    /// What the window has a use for reaches it.
    #[test]
    fn search_hits_and_deletions_reach_the_window() {
        let json = |m: ServerMsg| -> serde_json::Value { serde_json::from_str(super::line(&c2ly_protocol::encode(&m).unwrap()).unwrap().strip_prefix("chat:").unwrap()).unwrap() };
        let v = json(ServerMsg::ChatSearchHits { q: "x".into(), hits: vec![c2ly_protocol::ChatHit { session: "s".into(), snippet: "a x".into(), at: 1 }] });
        assert_eq!((&v["t"], &v["q"], &v["hits"][0]["session"]), (&"chat_search_hits".into(), &"x".into(), &"s".into()));
        assert_eq!(json(ServerMsg::ChatDeleted { sessions: vec!["s".into()] }), serde_json::json!({ "t": "deleted", "sessions": ["s"] }));
    }

    // The page to show, with the reply being written, reaches the window as that.
    #[test]
    fn the_page_to_show_reaches_the_window() {
        let json = |msg: &ServerMsg| -> serde_json::Value {
            let line = super::line(&c2ly_protocol::encode(msg).unwrap()).unwrap();
            serde_json::from_str(line.strip_prefix("chat:").unwrap()).unwrap()
        };
        let so_far = c2ly_protocol::SoFar { text: "Good mor".into(), ..Default::default() };
        let v = json(&ServerMsg::ChatHistory { session: "s".into(), events: vec![], more: false, before: None, live: true, so_far: Some(so_far) });
        assert_eq!((v["live"].as_bool(), v["so_far"]["text"].as_str()), (Some(true), Some("Good mor")));
        // An older server says neither.
        let old: ServerMsg = serde_json::from_str(r#"{"t":"chat_history","session":"s","events":[]}"#).unwrap();
        let v = json(&old);
        assert!(v["live"] == false && v["so_far"].is_null());
    }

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
