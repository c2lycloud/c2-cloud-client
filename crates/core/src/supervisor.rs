//! Persistent device supervisor (M7.4).
//!
//! A real device stays online: it reconnects (with backoff) after each session ends or
//! after a failure, instead of exiting on the first disconnect. The user can **pause**
//! it — a paused device holds no connection, so the cloud cannot drive it — and resume
//! or stop it. Status is reported through the same log callback as `status:<state>`
//! lines, which the UI turns into a status light.

use crate::consent::Consent;
use crate::kept::Kept;
use crate::run_line;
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
    }
    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }
    pub fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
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

/// Returns once the loop is paused or stopped (checked every 250ms, like [`nap`]).
async fn halted(ctl: &Control) {
    while !(ctl.is_stopped() || ctl.is_paused()) {
        tokio::time::sleep(Duration::from_millis(250)).await;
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

/// Keep the device connected until stopped. Each `run_line` returns when the server
/// closes the connection (a session finished); we then reconnect. `invite` is only
/// meaningful on first registration; afterwards the server authenticates by key.
/// Calls the server marked go on while the line is down (see `kept`).
pub async fn run_device_loop(
    url: &str,
    invite: Option<String>,
    root: PathBuf,
    ctl: Arc<Control>,
    consent: Arc<Consent>,
    log: &(dyn Fn(String) + Send + Sync),
) {
    let kept = Kept::of_this_loop();
    tokio::select! {
        _ = stay_connected(url, invite, root, ctl, consent, log, &kept) => {}
        never = kept.sweep() => match never {},
    }
}

async fn stay_connected(
    url: &str,
    invite: Option<String>,
    root: PathBuf,
    ctl: Arc<Control>,
    consent: Arc<Consent>,
    log: &(dyn Fn(String) + Send + Sync),
    kept: &Kept,
) {
    let mut backoff = 1u64;
    // The owner just asked to connect: this login may take over from another computer.
    crate::TAKEOVER.store(true, std::sync::atomic::Ordering::SeqCst);
    loop {
        if ctl.is_stopped() {
            log("status:stopped".to_string());
            return;
        }
        if ctl.is_paused() {
            kept.end_all(); // a paused computer does nothing for the server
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
            r = run_line(url, invite.clone(), root.clone(), consent.clone(), log, kept) => Some(r),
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
        let _one = super::cancel_tests::ONE_LOOP.lock().await;
        // A server that takes the connection and never answers: the login hangs.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let (up, is_up) = tokio::sync::oneshot::channel();
        let (gone, is_gone) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.unwrap();
            let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
            let _ = up.send(());
            use futures_util::StreamExt;
            while let Some(Ok(_)) = ws.next().await {}
            let _ = gone.send(()); // the client went away
        });
        let dir = crate::test_tmp::TestDir::new("c2ly-sup");
        std::env::set_var("C2LY_KEY_FILE", dir.join("key"));
        let ctl = Control::new();
        let c = ctl.clone();
        let run_dir = dir.to_path_buf();
        let run = tokio::spawn(async move {
            run_device_loop(&url, None, run_dir, c, Consent::new(crate::consent::Mode::Skip), &|_| {}).await;
        });
        tokio::time::timeout(Duration::from_secs(20), is_up).await.expect("it connects").unwrap();
        ctl.stop();
        tokio::time::timeout(Duration::from_secs(3), run).await.expect("the loop ends soon after stop").unwrap();
        tokio::time::timeout(Duration::from_secs(3), is_gone).await.expect("the live connection was closed").unwrap();
    }
}

#[cfg(test)]
pub(crate) mod cancel_tests {
    use super::*;
    use c2ly_protocol::transport::{mux, recv_json};
    use c2ly_protocol::{ClientMsg, RpcRequest, RpcResponse, ServerMsg, PLANE_CONTROL, PLANE_DEVICE};

    // A device loop owns the window's one message channel (a newer loop takes it over
    // and the older one leaves), so these run one at a time.
    pub(crate) static ONE_LOOP: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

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
            let welcome = ServerMsg::Welcome { proto: c2ly_protocol::PROTOCOL_VERSION, server: "test".into(), session_id: "s".into(), member: None, zip: false, cert: None, proof: None, stops: false };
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
        let dir = crate::test_tmp::TestDir::new("c2ly-cancel");
        std::env::set_var("C2LY_KEY_FILE", dir.join("key"));
        let ctl = Control::new();
        let c = ctl.clone();
        let run_dir = dir.to_path_buf();
        let client = tokio::spawn(async move {
            run_device_loop(&url, None, run_dir, c, Consent::new(crate::consent::Mode::Skip), &|_| {}).await;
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
            let welcome = ServerMsg::Welcome { proto: c2ly_protocol::PROTOCOL_VERSION, server: "test".into(), session_id: "s".into(), member: Some("小王".into()), zip: false, cert: None, proof: None, stops: false };
            tx.send_json(PLANE_CONTROL, &welcome).await.unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            drop(tx); // the socket closes; nobody accepts a reconnect
        });
        let dir = crate::test_tmp::TestDir::new("c2ly-drop");
        std::env::set_var("C2LY_KEY_FILE", dir.join("key"));
        let lines = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen = lines.clone();
        let ctl = Control::new();
        let c = ctl.clone();
        let run_dir = dir.to_path_buf();
        let client = tokio::spawn(async move {
            let log = move |l: String| seen.lock().unwrap().push(l);
            run_device_loop(&url, None, run_dir, c, Consent::new(crate::consent::Mode::Skip), &log).await;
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

    /// A key that is not given at once (macOS asks the person): said, and over once it is there.
    #[tokio::test]
    async fn waiting_for_the_key_is_said() {
        for (takes, asks, says) in [(0, true, vec![]), (1500, false, vec![]), (1500, true, vec!["status:key", "status:connecting"])] {
            let lines = std::sync::Mutex::new(Vec::<String>::new());
            let read = tokio::task::spawn_blocking(move || std::thread::sleep(Duration::from_millis(takes)));
            crate::said_if_long(read, asks, &|l| lines.lock().unwrap().push(l)).await.unwrap();
            assert_eq!(*lines.lock().unwrap(), says, "{takes} {asks}");
        }
    }

    /// The network swallows everything for a while, and nobody is told: noticed soon when nothing
    /// runs over the line; with a command running here, the line is left the time to come back.
    #[tokio::test]
    async fn a_line_gone_quiet_is_noticed_soon_but_no_command_is_cut_off_for_it() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let _one = ONE_LOOP.lock().await;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        // Between the two: carries the bytes, or keeps them while it is out of order.
        let front = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", front.local_addr().unwrap());
        let out = Arc::new(AtomicBool::new(false));
        let (broken, links) = (out.clone(), Arc::new(std::sync::atomic::AtomicUsize::new(0)));
        let counted = links.clone();
        tokio::spawn(async move {
            while let Ok((a, _)) = front.accept().await {
                counted.fetch_add(1, Ordering::SeqCst);
                let b = tokio::net::TcpStream::connect(at).await.unwrap();
                let ((mut ar, mut aw), (mut br, mut bw)) = (a.into_split(), b.into_split());
                let (one, two) = (broken.clone(), broken.clone());
                async fn carry(r: &mut (impl AsyncReadExt + Unpin), w: &mut (impl AsyncWriteExt + Unpin), out: &AtomicBool) {
                    let mut buf = [0u8; 4096];
                    while let Ok(n @ 1..) = r.read(&mut buf).await {
                        while out.load(Ordering::SeqCst) {
                            tokio::time::sleep(Duration::from_millis(50)).await;
                        }
                        if w.write_all(&buf[..n]).await.is_err() {
                            return;
                        }
                    }
                    let _ = w.shutdown().await;
                }
                tokio::spawn(async move { carry(&mut ar, &mut bw, &one).await });
                tokio::spawn(async move { carry(&mut br, &mut aw, &two).await });
            }
        });
        let (said, mut answers) = tokio::sync::mpsc::unbounded_channel::<RpcResponse>();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let said = said.clone();
                tokio::spawn(async move {
                    let Ok(ws) = tokio_tungstenite::accept_async(tcp).await else { return };
                    let (tx, mut control, mut device) = mux(ws);
                    let Ok(_hello) = recv_json::<ClientMsg>(&mut control).await else { return };
                    let welcome = ServerMsg::Welcome { proto: c2ly_protocol::PROTOCOL_VERSION, server: "test".into(), session_id: "s".into(), member: None, zip: false, cert: None, proof: None, stops: false };
                    tx.send_json(PLANE_CONTROL, &welcome).await.unwrap();
                    let cmd = if cfg!(windows) { "Start-Sleep 11" } else { "sleep 11" };
                    let call = RpcRequest { id: 1, method: "tools/call".into(), params: serde_json::json!({ "name": "exec", "arguments": { "command": cmd } }) };
                    tx.send_json(PLANE_DEVICE, &call).await.unwrap();
                    while let Ok(resp) = recv_json::<RpcResponse>(&mut device).await {
                        let _ = said.send(resp);
                    }
                });
            }
        });
        let dir = crate::test_tmp::TestDir::new("c2ly-quiet");
        std::env::set_var("C2LY_KEY_FILE", dir.join("key"));
        let ctl = Control::new();
        let (c, run_dir) = (ctl.clone(), dir.to_path_buf());
        let client = tokio::spawn(async move { run_device_loop(&url, None, run_dir, c, Consent::new(crate::consent::Mode::Skip), &|_| {}).await });
        tokio::time::sleep(Duration::from_millis(1500)).await;
        // While the command runs: longer than a line at rest is given.
        out.store(true, Ordering::SeqCst);
        tokio::time::sleep(crate::QUIET + c2ly_protocol::transport::PROBE + Duration::from_secs(1)).await;
        assert_eq!(links.load(Ordering::SeqCst), 1, "the line was given up under a running command");
        out.store(false, Ordering::SeqCst);
        let resp = tokio::time::timeout(Duration::from_secs(10), answers.recv()).await.expect("the command's answer came over the same line").unwrap();
        assert!(resp.id == 1 && resp.error.is_none(), "{:?}", resp.error);
        // At rest: a line that answers stays, however quiet; one that does not is left soon.
        tokio::time::sleep(crate::QUIET + c2ly_protocol::transport::PROBE + Duration::from_secs(1)).await;
        assert_eq!(links.load(Ordering::SeqCst), 1, "a line that answers was given up");
        out.store(true, Ordering::SeqCst);
        let since = tokio::time::Instant::now();
        while links.load(Ordering::SeqCst) == 1 {
            assert!(since.elapsed() < Duration::from_secs(14), "a dead line was not noticed");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        ctl.stop();
        let _ = tokio::time::timeout(Duration::from_secs(3), client).await;
    }

    type ServerLine = (c2ly_protocol::transport::MuxSender, c2ly_protocol::transport::PlaneRx, c2ly_protocol::transport::PlaneRx);

    const OPEN: u8 = 0;
    const REFUSES: u8 = 1;
    const GONE: u8 = 2;
    /// Lets it in, and does not say that it reads what a stop is for.
    const OLDER: u8 = 3;

    /// A server that lets the device in each time and hands each line to the test; or
    /// turns it away, or says nothing at all, as `door` has it.
    async fn lines(door: Arc<std::sync::atomic::AtomicU8>) -> (String, tokio::sync::mpsc::UnboundedReceiver<ServerLine>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}", listener.local_addr().unwrap());
        let (give, got) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let Ok(ws) = tokio_tungstenite::accept_async(tcp).await else { continue };
                let (tx, mut control, device) = mux(ws);
                let Ok(_hello) = recv_json::<ClientMsg>(&mut control).await else { continue };
                let now = door.load(Ordering::SeqCst);
                if now == GONE {
                    continue;
                }
                if now == REFUSES {
                    let _ = tx.send_json(PLANE_CONTROL, &ServerMsg::Error { message: "blocked".into() }).await;
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    continue;
                }
                let welcome = ServerMsg::Welcome { proto: c2ly_protocol::PROTOCOL_VERSION, server: "test".into(), session_id: "s".into(), member: None, zip: false, cert: None, proof: None, stops: now != OLDER };
                tx.send_json(PLANE_CONTROL, &welcome).await.unwrap();
                if give.send((tx, control, device)).is_err() {
                    return;
                }
            }
        });
        (url, got)
    }

    async fn ask(line: &ServerLine, id: u64, method: &str, params: serde_json::Value) {
        line.0.send_json(PLANE_DEVICE, &RpcRequest { id, method: method.into(), params }).await.unwrap();
    }

    async fn told(line: &mut ServerLine) -> RpcResponse {
        tokio::time::timeout(Duration::from_secs(12), recv_json(&mut line.2)).await.expect("an answer").unwrap()
    }

    /// Writes a line to `began`, waits `secs`, then writes one to `ended` and says so.
    fn slow(secs: u32) -> serde_json::Value {
        let cmd = if cfg!(windows) {
            format!("Add-Content began x; Start-Sleep {secs}; Add-Content ended x; echo whole")
        } else {
            format!("echo x >> began; sleep {secs}; echo x >> ended; echo whole")
        };
        serde_json::json!({ "name": "exec", "arguments": { "command": cmd }, "access": "full", "call": "k1" })
    }

    fn count(dir: &std::path::Path, name: &str) -> usize {
        std::fs::read_to_string(dir.join(name)).map(|t| t.lines().count()).unwrap_or(0)
    }

    async fn until(what: &str, secs: u64, f: impl Fn() -> bool) {
        let since = std::time::Instant::now();
        while !f() {
            assert!(since.elapsed() < Duration::from_secs(secs), "{what}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// A stop that could not be said waits for a server that reads what it is for: one that went
    /// back to an older version meanwhile would stop what is there now.
    #[tokio::test]
    async fn a_stop_that_is_owed_is_not_told_to_an_older_server() {
        let _one = ONE_LOOP.lock().await;
        let door = Arc::new(std::sync::atomic::AtomicU8::new(OPEN));
        let (url, mut got) = lines(door.clone()).await;
        let dir = crate::test_tmp::TestDir::new("c2ly-owed");
        std::env::set_var("C2LY_KEY_FILE", dir.join("key"));
        let ctl = Control::new();
        let (c, run_dir) = (ctl.clone(), dir.to_path_buf());
        let client = tokio::spawn(async move { run_device_loop(&url, None, run_dir, c, Consent::new(crate::consent::Mode::Skip), &|_| {}).await });
        async fn next(got: &mut tokio::sync::mpsc::UnboundedReceiver<ServerLine>) -> ServerLine {
            tokio::time::timeout(Duration::from_secs(15), got.recv()).await.expect("a line").unwrap()
        }
        /// The first stop it is told over this line, if one comes.
        async fn stop(line: &mut ServerLine) -> Option<ClientMsg> {
            let first = async {
                loop {
                    match recv_json::<ClientMsg>(&mut line.1).await {
                        Ok(m @ ClientMsg::ChatStop { .. }) => return Some(m),
                        Ok(_) => {}
                        Err(_) => return None,
                    }
                }
            };
            tokio::time::timeout(Duration::from_millis(1500), first).await.ok().flatten()
        }
        let line = next(&mut got).await;
        line.0.send_json(PLANE_CONTROL, &ServerMsg::ChatTurn { session: "A".into(), turn: "one".into() }).await.unwrap();
        let since = std::time::Instant::now();
        while crate::stop_here("A").is_none() {
            assert!(since.elapsed() < Duration::from_secs(5), "it never heard of the turn");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        door.store(OLDER, Ordering::SeqCst);
        drop(line);
        for _ in 0..2 {
            let mut older = next(&mut got).await;
            // Asked for on the line before, and said only now: not by the window's way either.
            let named = ClientMsg::ChatStop { session: "A".into(), turn: Some("one".into()), ids: vec!["m".into()] };
            for _ in 0..50 {
                let _ = crate::chat::send(named.clone());
                crate::chat::send_unchecked(named.clone());
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert!(stop(&mut older).await.is_none());
            assert!(crate::chat::send(named).unwrap_err().to_string().contains("which turn"), "and the window is told");
            // The owner's own, of whatever is there, goes as it always did.
            crate::chat::send(ClientMsg::ChatStop { session: "A".into(), turn: None, ids: vec![] }).unwrap();
            assert!(matches!(stop(&mut older).await, Some(ClientMsg::ChatStop { turn: None, .. })));
        }
        door.store(OPEN, Ordering::SeqCst);
        // (One more of the older kind may have been let in already.)
        let mut line = next(&mut got).await;
        let mut heard = stop(&mut line).await;
        if heard.is_none() {
            drop(line);
            heard = stop(&mut next(&mut got).await).await;
        }
        assert!(matches!(heard, Some(ClientMsg::ChatStop { session, turn, .. }) if session == "A" && turn.as_deref() == Some("one")));
        ctl.stop();
        let _ = tokio::time::timeout(Duration::from_secs(3), client).await;
    }

    /// The line breaks under a command: it goes on, runs once, and its answer is there for
    /// the next line, and for the one after when that one breaks before the answer is known
    /// to have arrived. The window hears of it once.
    #[tokio::test]
    async fn a_command_outlasts_the_line_and_its_answer_is_asked_for_again() {
        let _one = ONE_LOOP.lock().await;
        let (url, mut got) = lines(Arc::default()).await;
        let dir = crate::test_tmp::TestDir::new("c2ly-kept");
        std::env::set_var("C2LY_KEY_FILE", dir.join("key"));
        let ctl = Control::new();
        let (c, run_dir) = (ctl.clone(), dir.to_path_buf());
        let said = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen = said.clone();
        let client = tokio::spawn(async move {
            let log = move |l: String| seen.lock().unwrap().push(l);
            run_device_loop(&url, None, run_dir, c, Consent::new(crate::consent::Mode::Skip), &log).await
        });
        let line = got.recv().await.unwrap();
        ask(&line, 1, "tools/call", slow(3)).await;
        until("the command began", 10, || count(&dir, "began") == 1).await;
        drop(line);
        let mut line = got.recv().await.unwrap();
        ask(&line, 0, "call/keep", serde_json::json!({ "call": "k1" })).await;
        ask(&line, 1, "call/result", serde_json::json!({ "call": "k1" })).await;
        let r = told(&mut line).await;
        assert!(r.id == 1 && r.result.as_ref().is_some_and(|v| v["stdout"].as_str().unwrap_or("").contains("whole")), "{r:?}");
        drop(line);
        let mut line = got.recv().await.unwrap();
        ask(&line, 1, "call/result", serde_json::json!({ "call": "k1" })).await;
        let r = told(&mut line).await;
        assert!(r.result.as_ref().is_some_and(|v| v["stdout"].as_str().unwrap_or("").contains("whole")), "{r:?}");
        // The same call sent again is not run again.
        assert_eq!((count(&dir, "began"), count(&dir, "ended")), (1, 1));
        // The next request shows the answer arrived: nothing is kept for it any more.
        ask(&line, 2, "call/result", serde_json::json!({ "call": "k1" })).await;
        assert_eq!(told(&mut line).await.error.map(|e| e.code), Some(c2ly_protocol::CALL_NOT_KEPT));
        ctl.stop();
        let _ = tokio::time::timeout(Duration::from_secs(3), client).await;
        assert_eq!(said.lock().unwrap().iter().filter(|l| l.starts_with("activity:")).count(), 1);
    }

    /// Nothing runs on for a server that does not ask for it, stops it, or turns this
    /// computer away; nor once the owner disconnects or pauses.
    #[tokio::test]
    async fn a_command_nobody_wants_any_more_ends() {
        let _one = ONE_LOOP.lock().await;
        for how in ["unasked", "cancelled", "turned away", "stopped", "paused", "no key", "away"] {
            let door = Arc::new(std::sync::atomic::AtomicU8::new(OPEN));
            let (url, mut got) = lines(door.clone()).await;
            let dir = crate::test_tmp::TestDir::new("c2ly-unwanted");
            std::env::set_var("C2LY_KEY_FILE", dir.join("key"));
            let ctl = Control::new();
            let (c, run_dir) = (ctl.clone(), dir.to_path_buf());
            let client = tokio::spawn(async move { run_device_loop(&url, None, run_dir, c, Consent::new(crate::consent::Mode::Skip), &|_| {}).await });
            let line = got.recv().await.unwrap();
            // Left alone, it would end well before the calls are given up on their own.
            let secs = match how {
                "unasked" => 7,
                "away" => 12,
                _ => 4,
            };
            let mut call = slow(secs);
            if how == "no key" {
                call.as_object_mut().unwrap().remove("call");
            }
            ask(&line, 1, "tools/call", call).await;
            until("the command began", 10, || count(&dir, "began") == 1).await;
            let since = std::time::Instant::now();
            door.store(match how { "turned away" => REFUSES, "away" => GONE, _ => OPEN }, Ordering::SeqCst);
            drop(line);
            match how {
                "stopped" => ctl.stop(),
                "paused" => ctl.pause(),
                "cancelled" => {
                    let mut line = got.recv().await.unwrap();
                    ask(&line, 0, "cancel", serde_json::Value::Null).await;
                    ask(&line, 1, "call/result", serde_json::json!({ "call": "k1" })).await;
                    assert_eq!(told(&mut line).await.error.map(|e| e.code), Some(-2), "{how}");
                }
                _ => {}
            }
            tokio::time::sleep(Duration::from_millis(u64::from(secs) * 1000 + 1500).saturating_sub(since.elapsed())).await;
            assert_eq!(count(&dir, "ended"), 0, "{how}: the command ran on");
            ctl.stop();
            let _ = tokio::time::timeout(Duration::from_secs(3), client).await;
        }
    }

    /// `slow`, with its own number and marks (`began-A`), for conversation `of`.
    fn slow_of(of: &str, secs: u32) -> serde_json::Value {
        let mut call = slow(secs);
        let cmd = call["arguments"]["command"].as_str().unwrap().replace("began", &format!("began-{of}")).replace("ended", &format!("ended-{of}"));
        (call["arguments"]["command"], call["call"], call["tag"], call["of"]) = (cmd.into(), format!("k{of}").into(), format!("k{of}").into(), of.into());
        call["turn"] = "one".into();
        call
    }

    /// The same, called `name`, in this turn of the conversation.
    fn slow_in(turn: &str, of: &str, name: &str, secs: u32) -> serde_json::Value {
        let mut call = slow_of(name, secs);
        (call["of"], call["turn"]) = (of.into(), turn.into());
        call
    }

    fn stopped(r: &RpcResponse) -> bool {
        r.error.as_ref().is_some_and(|e| e.code == -2 && e.message == "stopped by the user")
    }

    type Said = Arc<std::sync::Mutex<Vec<String>>>;

    /// A device loop on `url`, working in `dir`, with what it tells the window.
    fn looped(url: &str, dir: &std::path::Path, consent: Arc<Consent>) -> (Arc<Control>, tokio::task::JoinHandle<()>, Said) {
        std::env::set_var("C2LY_KEY_FILE", dir.join("key"));
        let (ctl, said) = (Control::new(), Said::default());
        let (url, c, run_dir, seen) = (url.to_string(), ctl.clone(), dir.to_path_buf(), said.clone());
        let task = tokio::spawn(async move {
            let log = move |l: String| seen.lock().unwrap().push(l);
            run_device_loop(&url, None, run_dir, c, consent, &log).await
        });
        (ctl, task, said)
    }

    /// A stop names its calls: the others run on. A call stopped before it came is not
    /// started, over this line or the next; and one stopped answers so when asked again.
    #[tokio::test]
    async fn a_stop_ends_the_calls_it_names_and_no_other() {
        let _one = ONE_LOOP.lock().await;
        let (url, mut got) = lines(Arc::default()).await;
        let dir = crate::test_tmp::TestDir::new("c2ly-named");
        let (ctl, client, said) = looped(&url, &dir, Consent::new(crate::consent::Mode::Skip));
        let mut line = got.recv().await.unwrap();
        // C has a number but no key: it may be stopped, not asked for again.
        let mut c = slow_of("C", 4);
        c.as_object_mut().unwrap().remove("call");
        ask(&line, 1, "tools/call", slow_of("A", 4)).await;
        ask(&line, 2, "tools/call", slow_of("B", 4)).await;
        ask(&line, 3, "tools/call", c).await;
        until("all began", 10, || ["began-A", "began-B", "began-C"].iter().all(|n| count(&dir, n) == 1)).await;
        ask(&line, 0, "cancel", serde_json::json!({ "calls": ["kA", "kC", "kD"] })).await;
        let (one, two) = (told(&mut line).await, told(&mut line).await);
        assert!(stopped(&one) && stopped(&two) && one.id + two.id == 4, "{one:?} {two:?}");
        ask(&line, 4, "tools/call", slow_of("D", 0)).await;
        let r = told(&mut line).await;
        assert!(r.id == 4 && stopped(&r), "{r:?}");
        let r = told(&mut line).await;
        assert!(r.id == 2 && r.error.is_none(), "{r:?}");
        drop(line);
        let mut line = got.recv().await.unwrap();
        ask(&line, 1, "call/result", serde_json::json!({ "call": "kA" })).await;
        assert!(stopped(&told(&mut line).await));
        ask(&line, 2, "tools/call", slow_of("D", 0)).await;
        assert!(stopped(&told(&mut line).await));
        assert_eq!(["began-A", "ended-A", "began-B", "ended-B", "began-C", "ended-C", "began-D"].map(|n| count(&dir, n)), [1, 0, 1, 1, 1, 0, 0]);
        ctl.stop();
        let _ = tokio::time::timeout(Duration::from_secs(3), client).await;
        // The window can tell whose record it is.
        let said = said.lock().unwrap();
        let of: Vec<serde_json::Value> = said.iter().filter_map(|l| l.strip_prefix("activity:")).map(|a| serde_json::from_str::<serde_json::Value>(a).unwrap()["of"].clone()).collect();
        assert_eq!(of, ["B"]);
    }

    /// An older server gives no numbers, and cancels everything. Its next line counts its
    /// requests from the start: those are other calls.
    #[tokio::test]
    async fn an_older_server_stops_everything_and_its_next_calls_run() {
        let _one = ONE_LOOP.lock().await;
        let (url, mut got) = lines(Arc::default()).await;
        let dir = crate::test_tmp::TestDir::new("c2ly-older");
        let (ctl, client, _) = looped(&url, &dir, Consent::new(crate::consent::Mode::Skip));
        let mut line = got.recv().await.unwrap();
        let old = |of: &str, secs: u32| {
            let mut call = slow_of(of, secs);
            for k in ["call", "tag", "of", "turn"] {
                call.as_object_mut().unwrap().remove(k);
            }
            call
        };
        ask(&line, 1, "tools/call", old("A", 4)).await;
        ask(&line, 2, "tools/call", old("B", 4)).await;
        until("both began", 10, || count(&dir, "began-A") + count(&dir, "began-B") == 2).await;
        ask(&line, 0, "cancel", serde_json::Value::Null).await;
        assert!(stopped(&told(&mut line).await) && stopped(&told(&mut line).await));
        drop(line);
        let mut line = got.recv().await.unwrap();
        ask(&line, 1, "tools/call", old("C", 0)).await;
        let r = told(&mut line).await;
        assert!(r.error.is_none(), "{r:?}");
        ctl.stop();
        let _ = tokio::time::timeout(Duration::from_secs(3), client).await;
        assert_eq!(["ended-A", "ended-B", "ended-C"].map(|n| count(&dir, n)), [0, 0, 1]);
    }

    /// Stop pressed at this computer with no line: its command ends now, another
    /// conversation's does not; the server hears it first on the next lines, with the turn it
    /// was for, until it says that it knows. Another loop owes nothing.
    #[tokio::test]
    async fn a_stop_made_here_without_a_line_holds_at_once_and_is_told_first() {
        async fn first(line: &mut ServerLine) -> Option<(String, Option<String>)> {
            match tokio::time::timeout(Duration::from_millis(1500), recv_json(&mut line.1)).await.ok()?.unwrap() {
                ClientMsg::ChatStop { session, turn, .. } => Some((session, turn)),
                m => panic!("{m:?}"),
            }
        }
        async fn say(line: &ServerLine, m: ServerMsg) {
            line.0.send_json(PLANE_CONTROL, &m).await.unwrap();
        }
        let status = |session: &str, text: &str, turn: Option<&str>| ServerMsg::ChatEvent { session: session.into(), kind: "status".into(), text: text.into(), turn: turn.map(Into::into) };
        let owed = || Some(("A".to_string(), Some("one".to_string())));
        let _one = ONE_LOOP.lock().await;
        let door = Arc::new(std::sync::atomic::AtomicU8::new(OPEN));
        let (url, mut got) = lines(door.clone()).await;
        let dir = crate::test_tmp::TestDir::new("c2ly-here");
        let (ctl, client, _) = looped(&url, &dir, Consent::new(crate::consent::Mode::Skip));
        let line = got.recv().await.unwrap();
        ask(&line, 1, "tools/call", slow_of("A", 4)).await;
        ask(&line, 2, "tools/call", slow_of("B", 4)).await;
        until("both began", 10, || count(&dir, "began-A") + count(&dir, "began-B") == 2).await;
        door.store(GONE, Ordering::SeqCst);
        drop(line);
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(crate::stop_here("A").is_some());
        assert!(crate::stop_here("").is_none(), "calls of an older server have no conversation");
        until("B ended", 10, || count(&dir, "ended-B") == 1).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(count(&dir, "ended-A"), 0, "the stopped command ran on");
        door.store(OPEN, Ordering::SeqCst);
        // The first line breaks before the server answers: told again on the next.
        for _ in 0..2 {
            let mut line = got.recv().await.unwrap();
            assert_eq!(first(&mut line).await, owed());
            ask(&line, 1, "call/result", serde_json::json!({ "call": "kA" })).await;
            assert!(stopped(&told(&mut line).await));
        }
        // At rest, or a word on another turn: not that it knows of this stop.
        let line = got.recv().await.unwrap();
        say(&line, status("A", "idle", None)).await;
        say(&line, status("A", "running", Some("two"))).await;
        say(&line, ServerMsg::ChatStopped { session: "A".into(), turn: Some("two".into()), ids: vec![] }).await;
        say(&line, ServerMsg::ChatStopped { session: "B".into(), turn: Some("one".into()), ids: vec![] }).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(line);
        let mut line = got.recv().await.unwrap();
        assert_eq!(first(&mut line).await, owed());
        say(&line, ServerMsg::ChatStopped { session: "A".into(), turn: Some("one".into()), ids: vec![] }).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        drop(line);
        let mut line = got.recv().await.unwrap();
        assert!(first(&mut line).await.is_none(), "the server knows");
        // The turn it said to be in ("two") is the one stopped now.
        assert!(crate::stop_here("A").is_some());
        drop(line);
        let mut line = got.recv().await.unwrap();
        assert_eq!(first(&mut line).await, Some(("A".into(), Some("two".into()))));
        // Another account, or another server: not its business.
        ctl.stop();
        let _ = tokio::time::timeout(Duration::from_secs(3), client).await;
        drop(line);
        let (url, mut got) = lines(Arc::default()).await;
        let (ctl, client, _) = looped(&url, &dir, Consent::new(crate::consent::Mode::Skip));
        assert!(first(&mut got.recv().await.unwrap()).await.is_none(), "told to another server");
        ctl.stop();
        let _ = tokio::time::timeout(Duration::from_secs(3), client).await;
        assert!(crate::stop_here("A").is_none(), "no loop runs");
    }

    /// The computer holds to a stop by itself, however slow the server is to read of it: no
    /// call of that turn starts, before the server's receipt or after. The next turn of the
    /// conversation, and other conversations, work as ever.
    #[tokio::test]
    async fn a_turn_stopped_here_starts_nothing_more() {
        let _one = ONE_LOOP.lock().await;
        let (url, mut got) = lines(Arc::default()).await;
        let dir = crate::test_tmp::TestDir::new("c2ly-halted");
        let (ctl, client, _) = looped(&url, &dir, Consent::new(crate::consent::Mode::Skip));
        let mut line = got.recv().await.unwrap();
        // All it knows of the turn is that it began: its first call is not here yet.
        let e = ServerMsg::ChatEvent { session: "A".into(), kind: "status".into(), text: "running".into(), turn: Some("one".into()) };
        line.0.send_json(PLANE_CONTROL, &e).await.unwrap();
        until("it is known", 5, || crate::stop_here("A").is_some()).await;
        drop(line);
        line = got.recv().await.unwrap();
        ask(&line, 1, "tools/call", slow_in("one", "A", "late", 0)).await;
        assert!(stopped(&told(&mut line).await));
        ask(&line, 2, "tools/call", slow_in("one", "B", "other", 0)).await;
        assert!(told(&mut line).await.error.is_none());
        ask(&line, 3, "tools/call", slow_in("two", "A", "next", 0)).await;
        assert!(told(&mut line).await.error.is_none());
        line.0.send_json(PLANE_CONTROL, &ServerMsg::ChatStopped { session: "A".into(), turn: Some("one".into()), ids: vec![] }).await.unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        ask(&line, 4, "tools/call", slow_in("one", "A", "later", 0)).await;
        assert!(stopped(&told(&mut line).await));
        // An older server names no turns: what it asks for is not refused.
        let mut old = slow_in("one", "A", "old", 0);
        old.as_object_mut().unwrap().remove("turn");
        ask(&line, 5, "tools/call", old).await;
        assert!(told(&mut line).await.error.is_none());
        assert_eq!(["began-late", "began-later", "ended-other", "ended-next", "ended-old"].map(|n| count(&dir, n)), [0, 0, 1, 1, 1]);
        ctl.stop();
        let _ = tokio::time::timeout(Duration::from_secs(3), client).await;
    }

    /// An older server names no turns: a stop here ends what runs here, and says that the
    /// server will not be told.
    #[tokio::test]
    async fn a_stop_of_an_unnamed_turn_holds_here_and_owes_nothing() {
        let _one = ONE_LOOP.lock().await;
        let (url, mut got) = lines(Arc::default()).await;
        let dir = crate::test_tmp::TestDir::new("c2ly-unnamed");
        let (ctl, client, _) = looped(&url, &dir, Consent::new(crate::consent::Mode::Skip));
        let mut line = got.recv().await.unwrap();
        let mut a = slow_of("A", 4);
        a["turn"] = serde_json::Value::Null;
        ask(&line, 1, "tools/call", a).await;
        until("it began", 10, || count(&dir, "began-A") == 1).await;
        assert!(crate::stop_here("A").is_none());
        assert!(stopped(&told(&mut line).await));
        drop(line);
        let mut line = got.recv().await.unwrap();
        assert!(tokio::time::timeout(Duration::from_millis(1000), recv_json::<ClientMsg>(&mut line.1)).await.is_err());
        ctl.stop();
        let _ = tokio::time::timeout(Duration::from_secs(3), client).await;
    }

    /// The line breaks while the owner is asked: what they answer starts nothing by itself.
    /// The command runs once the server asks for this same call over a new line, or never.
    #[tokio::test]
    async fn nothing_starts_without_a_line() {
        let _one = ONE_LOOP.lock().await;
        for how in ["wanted", "unasked", "away", "declined", "no answer", "stopped first", "cancelled first"] {
            let door = Arc::new(std::sync::atomic::AtomicU8::new(OPEN));
            let (url, mut got) = lines(door.clone()).await;
            let dir = crate::test_tmp::TestDir::new("c2ly-asked");
            let wait = Duration::from_secs(if how == "no answer" { 2 } else { 60 });
            let consent = Consent::with_timeout(crate::consent::Mode::AskExec, wait);
            let (asker, mut asks) = tokio::sync::mpsc::unbounded_channel();
            consent.set_asker(asker);
            let (ctl, client, _) = looped(&url, &dir, consent);
            let line = got.recv().await.unwrap();
            ask(&line, 1, "tools/call", slow_of("A", 0)).await;
            let card = tokio::time::timeout(Duration::from_secs(10), asks.recv()).await.unwrap().unwrap();
            door.store(GONE, Ordering::SeqCst);
            drop(line);
            tokio::time::sleep(Duration::from_millis(500)).await;
            let result = serde_json::json!({ "call": "kA" });
            match how {
                "stopped first" => assert!(crate::stop_here("A").is_some()),
                "cancelled first" => {
                    door.store(OPEN, Ordering::SeqCst);
                    let line = got.recv().await.unwrap();
                    ask(&line, 0, "cancel", serde_json::json!({ "calls": ["kA"] })).await;
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                _ => {}
            }
            if how.ends_with("first") {
                until("its card can be taken down", 5, || card.reply.is_closed()).await;
            }
            if how != "no answer" {
                let _ = card.reply.send(how != "declined");
            }
            tokio::time::sleep(Duration::from_millis(2500)).await;
            assert_eq!(count(&dir, "began-A"), 0, "{how}: begun without a line");
            if how == "away" {
                tokio::time::sleep(crate::kept::AWAY).await;
            }
            door.store(OPEN, Ordering::SeqCst);
            let mut line = got.recv().await.unwrap();
            if how == "unasked" {
                tokio::time::sleep(crate::kept::UNASKED + Duration::from_secs(1)).await;
            }
            ask(&line, 1, "call/result", result).await;
            let r = told(&mut line).await;
            match how {
                "wanted" => assert!(r.error.is_none(), "{r:?}"),
                "unasked" | "away" => assert_eq!(r.error.as_ref().map(|e| e.code), Some(c2ly_protocol::CALL_NOT_KEPT), "{how}"),
                "declined" | "no answer" => assert!(r.error.as_ref().is_some_and(|e| e.message.contains("declined")), "{how}: {r:?}"),
                _ => assert!(stopped(&r), "{how}: {r:?}"),
            }
            assert_eq!(count(&dir, "ended-A"), usize::from(how == "wanted"), "{how}");
            ctl.stop();
            let _ = tokio::time::timeout(Duration::from_secs(3), client).await;
        }
    }

    /// The window sends something all the time (typing in a terminal), and nothing comes back.
    #[tokio::test(start_paused = true)]
    async fn a_silence_is_asked_about_once_whatever_else_goes_on_and_not_while_something_runs() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (mut far, near) = tokio::io::duplex(64);
        let (mut near, line) = c2ly_protocol::transport::watched(near);
        let (start, busy) = (tokio::time::Instant::now(), std::cell::Cell::new(false));
        let mut quiet = crate::Quiet::default();
        // Every `each`, the wait is given up and begun again, until `until`. When it is asked. (All
        // in tenths of QUIET.)
        let mut asked = async |each: f64, until: f64| {
            let (mut at, tenth) = (Vec::new(), crate::QUIET / 10);
            loop {
                let left = tenth.mul_f64(until).saturating_sub(start.elapsed());
                if left.is_zero() {
                    break;
                }
                tokio::select! {
                    _ = quiet.due(&line, || busy.get()) => at.push((start.elapsed().as_secs_f64() / crate::QUIET.as_secs_f64() * 10.0).round() as u32),
                    _ = tokio::time::sleep(tenth.mul_f64(each).min(left)) => {}
                }
            }
            at
        };
        assert_eq!(asked(0.5, 45.0).await, [10], "in time, and once");
        // Something came: the next silence begins there.
        far.write_all(b"x").await.unwrap();
        near.read_exact(&mut [0]).await.unwrap();
        assert_eq!(asked(0.5, 90.0).await, [55]);
        // Not while something runs (between two looks it ends); and then at the next look, once.
        far.write_all(b"x").await.unwrap();
        near.read_exact(&mut [0]).await.unwrap();
        busy.set(true);
        assert!(asked(30.0, 119.5).await.is_empty());
        busy.set(false);
        assert_eq!(asked(0.5, 150.0).await, [120]);
    }
}
