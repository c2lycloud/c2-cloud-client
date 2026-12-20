//! Persistent device supervisor (M7.4).
//!
//! A real device stays online: it reconnects (with backoff) after each session ends or
//! after a failure, instead of exiting on the first disconnect. The user can **pause**
//! it — a paused device holds no connection, so the cloud cannot drive it — and resume
//! or stop it. Status is reported through the same log callback as `status:<state>`
//! lines, which the UI turns into a status light.

use crate::consent::Consent;
use crate::run_m2_logged;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Shared switches the UI flips to pause/resume/stop a running device loop.
#[derive(Default)]
pub struct Control {
    paused: AtomicBool,
    stop: AtomicBool,
    /// The network has just come back (or the computer woke): set by [`nudge`].
    nudged: AtomicBool,
    /// Set once [`run_device_loop`] has exited and dropped its live connection.
    exited: AtomicBool,
    wake: tokio::sync::Notify,
    done: tokio::sync::Notify,
}

/// Wakes whatever waits on the network: a live link is probed at once, a reconnect
/// waiting out its backoff goes now.
static NUDGE: std::sync::OnceLock<tokio::sync::Notify> = std::sync::OnceLock::new();
pub(crate) fn nudges() -> &'static tokio::sync::Notify {
    NUDGE.get_or_init(tokio::sync::Notify::new)
}

impl Control {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }
    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
        self.wake.notify_waiters();
    }
    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        self.wake.notify_waiters();
    }
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }
    pub fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }
    fn mark_exited(&self) {
        self.exited.store(true, Ordering::SeqCst);
        self.done.notify_waiters();
    }
    /// Wait until [`run_device_loop`] for this handle has exited.
    pub async fn wait_exited(&self) {
        loop {
            let notified = self.done.notified();
            if self.exited.load(Ordering::SeqCst) {
                return;
            }
            notified.await;
        }
    }
    /// The network has just come back: check the link now, or reconnect without
    /// waiting out the backoff.
    pub fn nudge(&self) {
        // On another network the server's own port may be open again: tried first.
        crate::network_changed();
        self.probe();
    }
    /// Check the link now (a message not answered at once), the way to the server kept.
    pub fn probe(&self) {
        self.nudged.store(true, Ordering::SeqCst);
        nudges().notify_waiters();
    }
    fn take_nudge(&self) -> bool {
        self.nudged.swap(false, Ordering::SeqCst)
    }
}

/// Returns once the loop is paused or stopped (woken immediately on pause/stop).
async fn halted(ctl: &Control) {
    loop {
        let notified = ctl.wake.notified();
        if ctl.is_stopped() || ctl.is_paused() {
            return;
        }
        notified.await;
    }
}

/// Sleep `secs`, but in short slices so a pause/stop takes effect within ~250ms.
async fn nap(secs: u64, ctl: &Control) {
    // ±25% at random: after a server restart, every app does not come back at the
    // same instant.
    let quarter = secs.max(1) * 4;
    let jitter = (rand_u64() % (quarter / 2 + 1)) as i64 - (quarter / 4) as i64;
    let ticks = (quarter as i64 + jitter).max(1) as u64;
    for _ in 0..ticks {
        if ctl.is_stopped() || ctl.is_paused() || ctl.take_nudge() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// A random number (for the jitter of reconnects; nothing secret).
fn rand_u64() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    h.finish()
}

/// Keep the device connected until stopped. Each `run_m2_logged` returns when the server
/// closes the connection (a session finished); we then reconnect. `invite` is only
/// meaningful on first registration; afterwards the server authenticates by key.
pub async fn run_device_loop(
    url: &str,
    invite: Option<String>,
    root: PathBuf,
    ctl: Arc<Control>,
    consent: Arc<Consent>,
    log: &(dyn Fn(String) + Send + Sync),
) {
    struct ExitGuard(Arc<Control>);
    impl Drop for ExitGuard {
        fn drop(&mut self) {
            self.0.mark_exited();
        }
    }
    let _exit_guard = ExitGuard(ctl.clone());
    let mut backoff = 1u64;
    // The owner just asked to connect: this login may take over from another computer.
    crate::TAKEOVER.store(true, std::sync::atomic::Ordering::SeqCst);
    loop {
        if ctl.is_stopped() {
            log("status:stopped".to_string());
            return;
        }
        if ctl.is_paused() {
            log("status:paused".to_string());
            tokio::time::sleep(Duration::from_millis(300)).await;
            continue;
        }

        log("status:connecting".to_string());
        ctl.take_nudge(); // this attempt is the answer to any nudge so far
        // A pause or stop ends the live connection at once (dropping it closes the
        // socket), not only once the server closes it: otherwise it would linger next
        // to the one a reconnect opens, and both would feed the window.
        let run = tokio::select! {
            r = run_m2_logged(url, invite.clone(), root.clone(), consent.clone(), log) => Some(r),
            _ = halted(&ctl) => None,
        };
        let Some(run) = run else { continue };
        match run {
            Ok(n) => {
                log(format!("status:offline|session ended (served {n}); reconnecting"));
                backoff = 1;
                nap(1, &ctl).await;
            }
            Err(e) => {
                log(format!("status:error|{e}"));
                nap(backoff, &ctl).await;
                // At most 10 s between attempts: a computer back on the network is
                // online again soon (the app also nudges when the network returns).
                backoff = backoff.saturating_mul(2).min(10);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn stopping_closes_a_live_connection() {
        // A server that takes the connection and never answers: the login hangs.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let closed = Arc::new(AtomicBool::new(false));
        let seen = closed.clone();
        tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            use futures_util::StreamExt;
            while let Some(Ok(_)) = ws.next().await {}
            seen.store(true, Ordering::SeqCst); // the client went away
        });
        let dir = std::env::temp_dir().join(format!("c2ly-sup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("C2LY_KEY_FILE", dir.join("key"));
        let ctl = Control::new();
        let c = ctl.clone();
        let run = tokio::spawn(async move {
            run_device_loop(&url, None, dir, c, Consent::new(crate::consent::Mode::Skip), &|_| {}).await;
        });
        tokio::time::sleep(Duration::from_millis(500)).await;
        ctl.stop();
        tokio::time::timeout(Duration::from_secs(3), run).await.expect("the loop ends soon after stop").unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(closed.load(Ordering::SeqCst), "the live connection was closed");
    }
}

#[cfg(test)]
mod cancel_tests {
    use super::*;
    use c2ly_protocol::transport::{mux, recv_json};
    use c2ly_protocol::{ClientMsg, RpcRequest, RpcResponse, ServerMsg, PLANE_CONTROL, PLANE_DEVICE};

    // A device loop owns the window's one message channel (a newer loop takes it over
    // and the older one leaves), so these run one at a time.
    static ONE_LOOP: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[tokio::test]
    async fn a_cancel_stops_a_running_command_and_answers_it() {
        let _one = ONE_LOOP.lock().await;
        // A minimal server: log the device in, have it run a long command, cancel it.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            let (tx, mut control, mut device) = mux(ws);
            let _hello: ClientMsg = recv_json(&mut control).await.unwrap();
            tx.send_json(PLANE_CONTROL, &ServerMsg::Challenge { nonce: "n".into(), cert: None, proof: None }).await.unwrap();
            let _proof: ClientMsg = recv_json(&mut control).await.unwrap();
            let welcome = ServerMsg::Welcome { proto: c2ly_protocol::PROTOCOL_VERSION, server: "test".into(), session_id: "s".into(), member: None, zip: false, cert: None, proof: None };
            tx.send_json(PLANE_CONTROL, &welcome).await.unwrap();
            let cmd = if cfg!(windows) { "Start-Sleep 30" } else { "sleep 30" };
            let call = RpcRequest { id: 1, method: "tools/call".into(), params: serde_json::json!({ "name": "exec", "arguments": { "command": cmd } }) };
            tx.send_json(PLANE_DEVICE, &call).await.unwrap();
            tokio::time::sleep(Duration::from_millis(700)).await;
            let started = std::time::Instant::now();
            tx.send_json(PLANE_DEVICE, &RpcRequest { id: 0, method: "cancel".into(), params: serde_json::Value::Null }).await.unwrap();
            let resp: RpcResponse = recv_json(&mut device).await.unwrap();
            (resp, started.elapsed())
        });
        let dir = std::env::temp_dir().join(format!("c2ly-cancel-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("C2LY_KEY_FILE", dir.join("key"));
        let ctl = Control::new();
        let c = ctl.clone();
        let client = tokio::spawn(async move {
            run_device_loop(&url, None, dir, c, Consent::new(crate::consent::Mode::Skip), &|_| {}).await;
        });
        let (resp, took) = tokio::time::timeout(Duration::from_secs(10), server).await.expect("answered").unwrap();
        ctl.stop();
        let _ = tokio::time::timeout(Duration::from_secs(3), client).await;
        assert_eq!(resp.id, 1);
        assert_eq!(resp.error.map(|e| e.message).as_deref(), Some("stopped by the user"));
        assert!(took < Duration::from_secs(2), "answered at once, not after the command: {took:?}");
    }

    #[tokio::test]
    async fn a_dropped_connection_is_noticed_without_traffic() {
        let _one = ONE_LOOP.lock().await;
        // The server logs the device in, then goes away. The loop must see that and
        // reconnect on its own, not only once the user sends something.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            let (tx, mut control, _device) = mux(ws);
            let _hello: ClientMsg = recv_json(&mut control).await.unwrap();
            tx.send_json(PLANE_CONTROL, &ServerMsg::Challenge { nonce: "n".into(), cert: None, proof: None }).await.unwrap();
            let _proof: ClientMsg = recv_json(&mut control).await.unwrap();
            let welcome = ServerMsg::Welcome { proto: c2ly_protocol::PROTOCOL_VERSION, server: "test".into(), session_id: "s".into(), member: Some("小王".into()), zip: false, cert: None, proof: None };
            tx.send_json(PLANE_CONTROL, &welcome).await.unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            drop(tx); // the socket closes; nobody accepts a reconnect
        });
        let dir = std::env::temp_dir().join(format!("c2ly-drop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("C2LY_KEY_FILE", dir.join("key"));
        let lines = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen = lines.clone();
        let ctl = Control::new();
        let c = ctl.clone();
        let client = tokio::spawn(async move {
            let log = move |l: String| seen.lock().unwrap().push(l);
            run_device_loop(&url, None, dir, c, Consent::new(crate::consent::Mode::Skip), &log).await;
        });
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            if lines.lock().unwrap().iter().any(|l| l.starts_with("status:offline") || l.starts_with("status:error")) {
                break;
            }
            assert!(tokio::time::Instant::now() < deadline, "the loop never noticed the drop: {:?}", lines.lock().unwrap());
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        ctl.stop();
        let _ = tokio::time::timeout(Duration::from_secs(3), client).await;
        // The employee's name from the welcome reaches the window.
        assert!(lines.lock().unwrap().iter().any(|l| l == r#"member:{"name":"小王"}"#), "{:?}", lines.lock().unwrap());
    }
}
