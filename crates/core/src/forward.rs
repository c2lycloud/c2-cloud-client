//! C2 Cloud: a port of the cloud computer, on this computer. What the owner started in
//! their container (a development server, say, on port 3000) is opened here at
//! `http://127.0.0.1:<port>`: this listens on this computer's loopback only, and each
//! connection made to it (by the owner's browser) becomes one stream over the device's
//! own link to the server, which connects it to that port in the owner's container.
//!
//! Nothing here is reachable from another machine, and nothing is forwarded while the
//! app is not connected.

use anyhow::{bail, Result};
use base64::Engine;
use c2ly_protocol::{ClientMsg, ServerMsg};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};

/// One message of data, before base64 (the server takes up to 256 KB of base64).
const PIECE: usize = 32 * 1024;
/// How long the server may take to open a stream.
const OPENING: Duration = Duration::from_secs(20);

/// What the server sends for a stream: bytes, or None when it has closed.
type FromPort = mpsc::UnboundedReceiver<Option<Vec<u8>>>;
type Opened = std::result::Result<(String, FromPort), String>;

struct Listener {
    remote: u16,
    task: tokio::task::AbortHandle,
    open: Arc<AtomicU64>,
    last_error: Arc<Mutex<String>>,
}

static LISTENERS: Mutex<Option<HashMap<u16, Listener>>> = Mutex::new(None);
static ASKED: Mutex<Option<HashMap<String, oneshot::Sender<Opened>>>> = Mutex::new(None);
static STREAMS: Mutex<Option<HashMap<String, mpsc::UnboundedSender<Option<Vec<u8>>>>>> = Mutex::new(None);
static NEXT: AtomicU64 = AtomicU64::new(1);

fn with<T, R>(m: &Mutex<Option<HashMap<String, T>>>, f: impl FnOnce(&mut HashMap<String, T>) -> R) -> R {
    f(m.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new))
}

/// Opens the cloud computer's port `remote` on this computer: at the same port number
/// if it is free here (or at `local`, when given), else at one the system picks. The
/// local port it listens on.
pub async fn start(remote: u16, local: Option<u16>) -> Result<u16> {
    if remote < 1024 {
        bail!("ports below 1024 are not forwarded");
    }
    {
        // Already open: at any port when none is asked for, else at that very port. The
        // app asks again for the ports it remembers, so this must not fail.
        let l = LISTENERS.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((port, _)) = l.iter().flatten().find(|(p, x)| x.remote == remote && local.is_none_or(|w| w == **p)) {
            return Ok(*port);
        }
    }
    let listener = match tokio::net::TcpListener::bind(("127.0.0.1", local.unwrap_or(remote))).await {
        Ok(l) => l,
        Err(e) if local.is_some() => bail!("port {} is not free on this computer ({e})", local.unwrap_or(remote)),
        Err(_) => tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?,
    };
    let port = listener.local_addr()?.port();
    let open = Arc::new(AtomicU64::new(0));
    let last_error = Arc::new(Mutex::new(String::new()));
    let (n, le) = (Arc::clone(&open), Arc::clone(&last_error));
    let task = tokio::spawn(async move {
        while let Ok((sock, _)) = listener.accept().await {
            let (n, le) = (Arc::clone(&n), Arc::clone(&le));
            tokio::spawn(async move {
                n.fetch_add(1, Ordering::SeqCst);
                if let Err(e) = carry(sock, remote).await {
                    *le.lock().unwrap_or_else(|e| e.into_inner()) = e.to_string();
                }
                n.fetch_sub(1, Ordering::SeqCst);
            });
        }
    })
    .abort_handle();
    LISTENERS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(port, Listener { remote, task, open, last_error });
    Ok(port)
}

/// Stops listening on `local`. Connections already open through it go on until they close.
pub fn stop(local: u16) -> bool {
    match LISTENERS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).remove(&local) {
        Some(l) => {
            l.task.abort();
            true
        }
        None => false,
    }
}

/// The ports open on this computer: `[{local, remote, connections, error}]`.
pub fn list() -> serde_json::Value {
    let l = LISTENERS.lock().unwrap_or_else(|e| e.into_inner());
    let mut rows: Vec<_> = l
        .iter()
        .flatten()
        .map(|(local, x)| (*local, serde_json::json!({ "local": local, "remote": x.remote, "connections": x.open.load(Ordering::SeqCst), "error": *x.last_error.lock().unwrap_or_else(|e| e.into_inner()) })))
        .collect();
    rows.sort_by_key(|(p, _)| *p);
    rows.into_iter().map(|(_, v)| v).collect()
}

/// One connection made on this computer, carried to the cloud computer's port.
async fn carry(mut sock: tokio::net::TcpStream, remote: u16) -> Result<()> {
    let id = format!("p{}", NEXT.fetch_add(1, Ordering::SeqCst));
    let (tx, rx) = oneshot::channel();
    with(&ASKED, |a| a.insert(id.clone(), tx));
    if let Err(e) = crate::chat::send(ClientMsg::PortOpen { id: id.clone(), port: remote }) {
        with(&ASKED, |a| a.remove(&id));
        return Err(e);
    }
    let (stream, mut from_port) = match tokio::time::timeout(OPENING, rx).await {
        Ok(Ok(Ok(opened))) => opened,
        Ok(Ok(Err(why))) => bail!("{why}"),
        _ => {
            with(&ASKED, |a| a.remove(&id));
            bail!("the server did not answer");
        }
    };
    let _ = sock.set_nodelay(true);
    let mut buf = vec![0u8; PIECE];
    let b64 = base64::engine::general_purpose::STANDARD;
    let done = loop {
        tokio::select! {
            n = sock.read(&mut buf) => match n {
                Ok(0) | Err(_) => {
                    let _ = crate::chat::send(ClientMsg::PortClose { stream: stream.clone() });
                    break Ok(());
                }
                Ok(n) => if let Err(e) = crate::chat::send(ClientMsg::PortData { stream: stream.clone(), data: b64.encode(&buf[..n]) }) {
                    break Err(e);
                },
            },
            d = from_port.recv() => match d {
                Some(Some(bytes)) => if sock.write_all(&bytes).await.is_err() {
                    let _ = crate::chat::send(ClientMsg::PortClose { stream: stream.clone() });
                    break Ok(());
                },
                _ => break Ok(()),
            },
        }
    };
    with(&STREAMS, |s| s.remove(&stream));
    done
}

/// A frame from the server: taken here if it is about a forwarded port (true), so its
/// data is not written to the log like a conversation's events.
pub(crate) fn on_frame(buf: &[u8]) -> bool {
    // Cheap first: most frames are not these.
    if !buf.windows(6).any(|w| w == b"\"port_") {
        return false;
    }
    let Ok(ServerMsg::ChatEvent { kind, text, .. }) = c2ly_protocol::decode::<ServerMsg>(buf) else { return false };
    if !kind.starts_with("port_") {
        return false;
    }
    let body: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let field = |k: &str| body[k].as_str().unwrap_or_default().to_string();
    match kind.as_str() {
        "port_opened" => {
            let (id, stream) = (field("id"), field("stream"));
            let (tx, rx) = mpsc::unbounded_channel();
            // Registered before the asker hears of it: data may follow at once.
            with(&STREAMS, |s| s.insert(stream.clone(), tx));
            let asker = with(&ASKED, |a| a.remove(&id));
            if asker.and_then(|a| a.send(Ok((stream.clone(), rx))).ok()).is_none() {
                // Nobody waits for it any more (the browser gave up): close it.
                with(&STREAMS, |s| s.remove(&stream));
                let _ = crate::chat::send(ClientMsg::PortClose { stream });
            }
        }
        "port_error" => {
            if let Some(a) = with(&ASKED, |a| a.remove(&field("id"))) {
                let _ = a.send(Err(field("error")));
            }
        }
        "port_data" => {
            let bytes = base64::engine::general_purpose::STANDARD.decode(field("data")).unwrap_or_default();
            let known = with(&STREAMS, |s| s.get(&field("stream")).map(|tx| tx.send(Some(bytes)).is_ok()));
            if known != Some(true) {
                let _ = crate::chat::send(ClientMsg::PortClose { stream: field("stream") });
            }
        }
        "port_closed" => {
            if let Some(tx) = with(&STREAMS, |s| s.remove(&field("stream"))) {
                let _ = tx.send(None);
            }
        }
        _ => return false,
    }
    true
}

/// Whether a connection goes through a forwarded port now, or one is being opened.
pub(crate) fn busy() -> bool {
    with(&STREAMS, |s| !s.is_empty()) || with(&ASKED, |a| !a.is_empty())
}

/// A new connection to the server: the streams of the last one are gone there.
pub(crate) fn reset() {
    with(&STREAMS, |s| {
        for (_, tx) in s.drain() {
            let _ = tx.send(None);
        }
    });
    with(&ASKED, |a| {
        for (_, tx) in a.drain() {
            let _ = tx.send(Err("the connection to the server was lost".into()));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn free_port() -> u16 {
        std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port()
    }

    /// The app asks for the same port again at every start: it gets it, not an error; and
    /// a port taken by something else is refused, never moved to another one.
    #[tokio::test]
    async fn a_port_asked_for_stays_that_port() {
        let p = free_port();
        assert_eq!(start(p, Some(p)).await.unwrap(), p);
        assert_eq!(start(p, Some(p)).await.unwrap(), p);
        assert_eq!(start(p, None).await.unwrap(), p);
        assert!(stop(p));

        let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let q = taken.local_addr().unwrap().port();
        let err = start(q, Some(q)).await.unwrap_err().to_string();
        assert!(err.contains("not free"), "{err}");
        assert!(list().as_array().unwrap().iter().all(|r| r["local"] != q));
    }
}
