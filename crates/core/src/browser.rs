//! A browser Claude drives on the device (M13): Chrome or Edge already on the computer,
//! started by C2 with its own profile (nothing of the owner's sign-ins) and a DevTools
//! port on loopback, driven over the Chrome DevTools Protocol. One window, one tab, kept
//! between calls; the owner sees everything it does and can close it at any time.
//!
//! Claude reads a page as text (headings, text, and the interactive elements numbered
//! `[n]`) rather than as pictures: quicker, cheaper and more exact. It asks for a picture
//! only when the page is one (a canvas, a chart). Elements are addressed by that number,
//! which `browser_read` assigns afresh each time.
//!
//! C2 Cloud: the same browser, headless, in a customer's container, driven by the
//! server over the DevTools pipe of a process it started there ([`over_pipe`], then
//! [`call_on`]); nothing of it listens on any port.

use anyhow::{anyhow, bail, Context, Result};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

const START_TIMEOUT: Duration = Duration::from_secs(25);
const LOAD_TIMEOUT: Duration = Duration::from_secs(20);
const CMD_TIMEOUT: Duration = Duration::from_secs(30);
/// How much of a page's text one read returns (characters).
const READ_MAX: usize = 12_000;

/// After a start fails, further calls fail at once for this long instead of starting
/// (and leaving open) one more window each.
const FAIL_COOLDOWN: Duration = Duration::from_secs(20);

pub struct Browser {
    /// The process C2 started, or none when it adopted one left from an earlier run.
    child: Mutex<Option<tokio::process::Child>>,
    /// The browser's process id (ours or adopted), for closing it when C2 exits.
    pid: u32,
    tx: mpsc::UnboundedSender<String>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>,
    next: AtomicU64,
    /// The page target and the session attached to it.
    page: Mutex<Option<(String, String)>>,
}

fn slot() -> &'static tokio::sync::Mutex<Option<Arc<Browser>>> {
    static B: OnceLock<tokio::sync::Mutex<Option<Arc<Browser>>>> = OnceLock::new();
    B.get_or_init(Default::default)
}

/// Where Chrome or Edge is on this computer, if anywhere.
fn executable() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("C2LY_BROWSER") {
        if !p.is_empty() {
            return Some(PathBuf::from(p));
        }
    }
    let candidates: Vec<PathBuf> = if cfg!(target_os = "macos") {
        [
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
            "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
        ]
        .iter()
        .map(PathBuf::from)
        .collect()
    } else if cfg!(target_os = "windows") {
        let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
        let pf86 = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into());
        let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
        vec![
            format!(r"{pf}\Google\Chrome\Application\chrome.exe"),
            format!(r"{pf86}\Google\Chrome\Application\chrome.exe"),
            format!(r"{local}\Google\Chrome\Application\chrome.exe"),
            format!(r"{pf86}\Microsoft\Edge\Application\msedge.exe"),
            format!(r"{pf}\Microsoft\Edge\Application\msedge.exe"),
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect()
    } else {
        ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge"]
            .iter()
            .filter_map(|n| which(n))
            .collect()
    };
    candidates.into_iter().find(|p| p.is_file())
}

fn which(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| std::env::split_paths(&paths).map(|d| d.join(name)).find(|p| p.is_file()))
}

/// The profile C2's browser uses: its own, so Claude never has the owner's sessions.
fn profile_dir() -> PathBuf {
    let base = if cfg!(target_os = "windows") {
        std::env::var("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir())
    } else if cfg!(target_os = "macos") {
        std::env::var("HOME").map(|h| PathBuf::from(h).join("Library/Application Support")).unwrap_or_else(|_| std::env::temp_dir())
    } else {
        std::env::var("HOME").map(|h| PathBuf::from(h).join(".local/share")).unwrap_or_else(|_| std::env::temp_dir())
    };
    base.join("c2ly").join("browser")
}

async fn free_port() -> Result<u16> {
    let l = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    Ok(l.local_addr()?.port())
}

fn last_failure() -> &'static Mutex<Option<(std::time::Instant, String)>> {
    static F: OnceLock<Mutex<Option<(std::time::Instant, String)>>> = OnceLock::new();
    F.get_or_init(Default::default)
}

/// The running browser: the one kept between calls, else one left running by an earlier
/// C2 (adopted, or closed when it cannot be reached), else a new one.
async fn get() -> Result<Arc<Browser>> {
    let mut slot = slot().lock().await;
    if let Some(b) = slot.as_ref() {
        if b.alive() {
            return Ok(Arc::clone(b));
        }
    }
    if let Some((at, why)) = last_failure().lock().unwrap().clone() {
        if at.elapsed() < FAIL_COOLDOWN {
            bail!("{why} (not trying again for a moment)");
        }
    }
    let b = match adopt().await {
        Some(b) => b,
        None => match launch().await {
            Ok(b) => b,
            Err(e) => {
                *last_failure().lock().unwrap() = Some((std::time::Instant::now(), e.to_string()));
                return Err(e);
            }
        },
    };
    *last_failure().lock().unwrap() = None;
    let b = Arc::new(b);
    *slot = Some(Arc::clone(&b));
    Ok(b)
}

/// Run a console program to its end, without a window popping up for it on Windows.
fn quiet(cmd: &mut std::process::Command) -> std::io::Result<std::process::Output> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(crate::CREATE_NO_WINDOW);
    }
    cmd.output()
}

/// A Chrome or Edge on C2's profile that an earlier C2 left running (pid, DevTools port).
/// Starting another with the same profile would only open one more window in it, with
/// no way to drive it: so it is adopted when its port answers, and closed when not.
fn running() -> Vec<(u32, Option<u16>)> {
    let profile = profile_dir().to_string_lossy().to_string();
    let out = if cfg!(target_os = "windows") {
        quiet(std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command",
                "Get-CimInstance Win32_Process -Filter \"Name='chrome.exe' or Name='msedge.exe'\" | ForEach-Object { \"$($_.ProcessId) $($_.CommandLine)\" }"]))
    } else {
        std::process::Command::new("ps").args(["-axo", "pid=,args="]).output()
    };
    let Ok(out) = out else { return vec![] };
    String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| parse_running(l, &profile)).collect()
}

/// One `pid args…` line: the main browser process on `profile` (helpers carry `--type=`).
fn parse_running(line: &str, profile: &str) -> Option<(u32, Option<u16>)> {
    let line = line.trim();
    let (pid, args) = line.split_once(' ')?;
    let pid: u32 = pid.trim().parse().ok()?;
    if !args.contains("--user-data-dir=") || !args.contains(profile) || args.contains("--type=") {
        return None;
    }
    let port = args.split_whitespace().find_map(|a| a.strip_prefix("--remote-debugging-port=")).and_then(|p| p.parse().ok());
    Some((pid, port))
}

fn kill(pid: u32) {
    if cfg!(target_os = "windows") {
        let _ = quiet(std::process::Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]));
    } else {
        let _ = std::process::Command::new("kill").arg(pid.to_string()).output();
    }
}

async fn adopt() -> Option<Browser> {
    let found = tokio::task::spawn_blocking(running).await.ok()?;
    if found.is_empty() {
        return None;
    }
    let http = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(3)).build().ok()?;
    for &(pid, port) in &found {
        if let Some(port) = port {
            if let Some(ws) = ws_url(&http, port).await {
                if let Ok(b) = connect(ws, None, pid).await {
                    return Some(b);
                }
            }
        }
    }
    for &(pid, _) in &found {
        kill(pid);
    }
    tokio::time::sleep(Duration::from_millis(700)).await;
    None
}

/// The browser's WebSocket endpoint, if its DevTools port answers.
async fn ws_url(http: &reqwest::Client, port: u16) -> Option<String> {
    let t = http.get(format!("http://127.0.0.1:{port}/json/version")).send().await.ok()?.text().await.ok()?;
    serde_json::from_str::<Value>(&t).ok()?["webSocketDebuggerUrl"].as_str().map(str::to_string)
}

/// Close C2's browser (from the app's exit, where nothing async runs any more).
pub fn shutdown() {
    let b = slot().try_lock().ok().and_then(|mut s| s.take());
    if let Some(b) = b {
        if let Some(c) = b.child.lock().unwrap().as_mut() {
            let _ = c.start_kill();
        }
        kill(b.pid);
    }
}

async fn launch() -> Result<Browser> {
    let exe = executable().ok_or_else(|| {
        anyhow!("no Chrome or Edge was found on this computer; install Google Chrome or Microsoft Edge to let Claude use a browser")
    })?;
    let port = free_port().await?;
    let profile = profile_dir();
    std::fs::create_dir_all(&profile).ok();
    let mut cmd = tokio::process::Command::new(&exe);
    cmd.arg(format!("--remote-debugging-port={port}"))
        .arg(format!("--user-data-dir={}", profile.display()))
        .args([
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-sync",
            "--disable-background-networking",
            // Closing the last window ends the process (Windows would otherwise keep it in the tray).
            "--disable-background-mode",
            "--disable-features=Translate,MediaRouter",
            "--window-size=1280,900",
            "--new-window",
            "about:blank",
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    let mut child = cmd.spawn().with_context(|| format!("starting {}", exe.display()))?;
    let pid = child.id().unwrap_or(0);

    // Wait for the DevTools port, then attach to the browser endpoint.
    let http = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(3)).build()?;
    let started = tokio::time::Instant::now();
    let ws_url = loop {
        if let Some(u) = ws_url(&http, port).await {
            break u;
        }
        // The process ending here means another browser on this profile took the window:
        // nothing to drive, and starting again would only open more windows.
        if child.try_wait().map(|s| s.is_some()).unwrap_or(true) {
            bail!("another Chrome or Edge is already using C2's browser profile and could not be reached; close every Chrome window C2 opened earlier, then try again");
        }
        if started.elapsed() > START_TIMEOUT {
            bail!("the browser did not start in time");
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    };
    connect(ws_url, Some(child), pid).await
}

/// A browser started with `--remote-debugging-pipe` whose DevTools pipe is `child`'s
/// standard input and output (commands and replies end with a NUL byte), such as one
/// started in a container through `docker exec -i`.
pub async fn over_pipe(mut child: tokio::process::Child) -> Result<Arc<Browser>> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
    let mut stdin = child.stdin.take().ok_or_else(|| anyhow!("the browser's pipe is not open"))?;
    let stdout = child.stdout.take().ok_or_else(|| anyhow!("the browser's pipe is not open"))?;
    let pid = child.id().unwrap_or(0);
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>> = Default::default();
    tokio::spawn(async move {
        while let Some(m) = rx.recv().await {
            let mut b = m.into_bytes();
            b.push(0);
            if stdin.write_all(&b).await.is_err() || stdin.flush().await.is_err() {
                break;
            }
        }
    });
    let routes = Arc::clone(&pending);
    tokio::spawn(async move {
        let mut r = tokio::io::BufReader::new(stdout);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match r.read_until(0, &mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            if buf.last() == Some(&0) {
                buf.pop();
            }
            if let Ok(v) = serde_json::from_slice::<Value>(&buf) {
                if let Some(id) = v["id"].as_u64() {
                    if let Some(w) = routes.lock().unwrap().remove(&id) {
                        let _ = w.send(v);
                    }
                }
            }
        }
        routes.lock().unwrap().clear();
    });
    let b = Browser { child: Mutex::new(Some(child)), pid, tx, pending, next: AtomicU64::new(1), page: Mutex::new(None) };
    // The browser answers once it is up: the first command waits for it.
    let started = tokio::time::Instant::now();
    loop {
        match tokio::time::timeout(Duration::from_secs(5), b.send(None, "Browser.getVersion", json!({}))).await {
            Ok(Ok(_)) => break,
            _ if !b.alive() => bail!("the browser stopped as it started"),
            _ if started.elapsed() > START_TIMEOUT => bail!("the browser did not start in time"),
            _ => tokio::time::sleep(Duration::from_millis(200)).await,
        }
    }
    b.attach_page().await?;
    Ok(Arc::new(b))
}

/// Attach to a browser's DevTools endpoint and to its page.
async fn connect(ws_url: String, child: Option<tokio::process::Child>, pid: u32) -> Result<Browser> {
    let (ws, _) = tokio_tungstenite::connect_async(&ws_url).await.context("connecting to the browser")?;
    let (mut sink, mut stream) = ws.split();
    let (tx, mut rx) = mpsc::unbounded_channel::<String>();
    let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>> = Default::default();
    // Writer and reader tasks; replies are routed to their waiting call by id.
    tokio::spawn(async move {
        while let Some(m) = rx.recv().await {
            if sink.send(tokio_tungstenite::tungstenite::Message::Text(m)).await.is_err() {
                break;
            }
        }
    });
    let routes = Arc::clone(&pending);
    tokio::spawn(async move {
        while let Some(Ok(m)) = stream.next().await {
            if let tokio_tungstenite::tungstenite::Message::Text(t) = m {
                if let Ok(v) = serde_json::from_str::<Value>(&t) {
                    if let Some(id) = v["id"].as_u64() {
                        if let Some(w) = routes.lock().unwrap().remove(&id) {
                            let _ = w.send(v);
                        }
                    }
                }
            }
        }
        // The browser went away: every waiting call fails.
        routes.lock().unwrap().clear();
    });
    let b = Browser { child: Mutex::new(child), pid, tx, pending, next: AtomicU64::new(1), page: Mutex::new(None) };
    b.attach_page().await?;
    Ok(b)
}

impl Browser {
    /// Still running and still connected (the owner may have closed it).
    pub fn alive(&self) -> bool {
        let running = match self.child.lock().unwrap().as_mut() {
            Some(c) => c.try_wait().map(|s| s.is_none()).unwrap_or(false),
            None => true,
        };
        running && !self.tx.is_closed()
    }

    /// One DevTools command; `session`: to the page, else to the browser itself.
    async fn send(&self, session: Option<&str>, method: &str, params: Value) -> Result<Value> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let mut msg = json!({ "id": id, "method": method, "params": params });
        if let Some(s) = session {
            msg["sessionId"] = json!(s);
        }
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        self.tx.send(msg.to_string()).map_err(|_| anyhow!("the browser was closed"))?;
        let reply = tokio::time::timeout(CMD_TIMEOUT, rx).await.map_err(|_| anyhow!("the browser did not answer in time"))?.map_err(|_| anyhow!("the browser was closed"))?;
        if let Some(e) = reply.get("error") {
            bail!("{}", e["message"].as_str().unwrap_or("browser error"));
        }
        Ok(reply["result"].clone())
    }

    /// Attach to the browser's page (its first tab, or a new one when none is left).
    async fn attach_page(&self) -> Result<()> {
        let targets = self.send(None, "Target.getTargets", json!({})).await?;
        let existing = targets["targetInfos"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|t| t["type"] == "page")
            .and_then(|t| t["targetId"].as_str().map(str::to_string));
        let target = match existing {
            Some(t) => t,
            None => self.send(None, "Target.createTarget", json!({ "url": "about:blank" })).await?["targetId"]
                .as_str()
                .ok_or_else(|| anyhow!("no page"))?
                .to_string(),
        };
        let r = self.send(None, "Target.attachToTarget", json!({ "targetId": target, "flatten": true })).await?;
        let session = r["sessionId"].as_str().ok_or_else(|| anyhow!("could not attach to the page"))?.to_string();
        *self.page.lock().unwrap() = Some((target, session));
        Ok(())
    }

    /// A command to the page; if the owner closed the tab, a new one is opened once.
    async fn page(&self, method: &str, params: Value) -> Result<Value> {
        let session = self.page.lock().unwrap().as_ref().map(|(_, s)| s.clone());
        if let Some(s) = session {
            match self.send(Some(&s), method, params.clone()).await {
                // "Session with given id not found", "No target with given id": the owner
                // closed the tab; "Target.*" errors likewise.
                Err(e) if { let m = e.to_string().to_lowercase(); m.contains("session") || m.contains("target") } => {}
                other => return other,
            }
        }
        self.attach_page().await?;
        let s = self.page.lock().unwrap().as_ref().map(|(_, s)| s.clone()).unwrap_or_default();
        self.send(Some(&s), method, params).await
    }

    async fn eval(&self, js: &str) -> Result<Value> {
        let r = self
            .page("Runtime.evaluate", json!({ "expression": js, "returnByValue": true, "awaitPromise": true }))
            .await?;
        if let Some(e) = r.get("exceptionDetails") {
            bail!("page script failed: {}", e["exception"]["description"].as_str().or(e["text"].as_str()).unwrap_or("error"));
        }
        Ok(r["result"]["value"].clone())
    }

    /// Wait until the page has finished loading (or give up quietly after a while).
    async fn settle(&self) {
        let started = tokio::time::Instant::now();
        tokio::time::sleep(Duration::from_millis(300)).await;
        while started.elapsed() < LOAD_TIMEOUT {
            match self.eval("document.readyState").await {
                Ok(v) if v == "complete" => break,
                Err(_) => break,
                _ => tokio::time::sleep(Duration::from_millis(200)).await,
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }

    /// The page as text: title, address, headings, text and numbered elements.
    async fn read(&self, scroll: Option<&str>) -> Result<Value> {
        if let Some(s) = scroll {
            let js = match s {
                "down" => "window.scrollBy(0, innerHeight * 0.85)",
                "up" => "window.scrollBy(0, -innerHeight * 0.85)",
                "top" => "window.scrollTo(0, 0)",
                "bottom" => "window.scrollTo(0, document.documentElement.scrollHeight)",
                other => bail!("scroll must be down, up, top or bottom, not {other}"),
            };
            self.eval(js).await?;
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let v = self.eval(&format!("({OUTLINE_JS})({READ_MAX})")).await?;
        let v: Value = serde_json::from_str(v.as_str().unwrap_or("{}")).unwrap_or_default();
        if v["url"] == "about:blank" {
            return Ok(json!({ "text": "(the browser shows a blank page: it was just started or reopened; use browser_open with the address you want)", "url": "about:blank", "title": "" }));
        }
        let mut text = format!("{}\n{}\n", v["title"].as_str().unwrap_or(""), v["url"].as_str().unwrap_or(""));
        let (sy, sh, ih) = (v["scrollY"].as_f64().unwrap_or(0.0), v["scrollH"].as_f64().unwrap_or(0.0), v["innerH"].as_f64().unwrap_or(1.0));
        if sh > ih * 1.2 {
            text.push_str(&format!("(page is {:.1} screens tall; at {:.0}%)\n", sh / ih, 100.0 * sy / (sh - ih).max(1.0)));
        }
        text.push('\n');
        text.push_str(v["text"].as_str().unwrap_or(""));
        if v["more"] == true {
            text.push_str("\n(… more text was cut; scroll or search within the page)");
        }
        Ok(json!({ "text": text, "url": v["url"], "title": v["title"] }))
    }

    /// Where element `[n]` is on screen, scrolled into view.
    async fn locate(&self, n: u64) -> Result<(f64, f64, String)> {
        let js = format!(
            "(() => {{ const e = document.querySelector('[data-c2ref=\"{n}\"]'); if (!e) return null; \
             e.scrollIntoView({{ block: 'center', inline: 'center' }}); const r = e.getBoundingClientRect(); \
             return JSON.stringify({{ x: r.left + r.width / 2, y: r.top + r.height / 2, tag: e.tagName.toLowerCase() }}); }})()"
        );
        let v = self.eval(&js).await?;
        let v: Value = serde_json::from_str(v.as_str().unwrap_or("null")).unwrap_or(Value::Null);
        if v.is_null() {
            bail!("there is no element [{n}] on the page now; call browser_read again and use its numbers");
        }
        Ok((v["x"].as_f64().unwrap_or(0.0), v["y"].as_f64().unwrap_or(0.0), v["tag"].as_str().unwrap_or("").to_string()))
    }

    async fn mouse(&self, kind: &str, x: f64, y: f64) -> Result<()> {
        let mut p = json!({ "type": kind, "x": x, "y": y, "button": "left", "clickCount": 1 });
        if kind == "mouseMoved" {
            p["button"] = json!("none");
        }
        self.page("Input.dispatchMouseEvent", p).await?;
        Ok(())
    }

    async fn click_at(&self, x: f64, y: f64) -> Result<()> {
        self.mouse("mouseMoved", x, y).await?;
        self.mouse("mousePressed", x, y).await?;
        self.mouse("mouseReleased", x, y).await
    }

    async fn key(&self, key: &str, code: &str, vk: u32, text: &str) -> Result<()> {
        self.page("Input.dispatchKeyEvent", json!({ "type": "keyDown", "key": key, "code": code, "windowsVirtualKeyCode": vk, "text": text })).await?;
        self.page("Input.dispatchKeyEvent", json!({ "type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": vk })).await?;
        Ok(())
    }
}

/// Serve one tool call.
pub async fn call(name: &str, args: &Value) -> Result<Value> {
    if name == "browser_close" {
        if let Some(b) = slot().lock().await.take() {
            let _ = b.send(None, "Browser.close", json!({})).await;
            if let Some(c) = b.child.lock().unwrap().as_mut() {
                let _ = c.start_kill();
            }
            kill(b.pid);
        }
        return Ok(json!({ "text": "browser closed" }));
    }
    let b = get().await?;
    call_on(&b, name, args).await
}

/// Close a browser started with [`over_pipe`].
pub async fn close(b: &Browser) {
    let _ = tokio::time::timeout(Duration::from_secs(3), b.send(None, "Browser.close", json!({}))).await;
    if let Some(c) = b.child.lock().unwrap().as_mut() {
        let _ = c.start_kill();
    }
}

/// Serve one tool call (all but browser_close) on a given browser.
pub async fn call_on(b: &Browser, name: &str, args: &Value) -> Result<Value> {
    let s = |k: &str| args.get(k).and_then(Value::as_str).map(str::trim).filter(|v| !v.is_empty());
    let n = |k: &str| args.get(k).and_then(Value::as_u64);
    match name {
        "browser_open" => {
            let url = s("url").ok_or_else(|| anyhow!("url is required"))?;
            let url = if url.contains("://") { url.to_string() } else { format!("https://{url}") };
            if !(url.starts_with("http://") || url.starts_with("https://") || url.starts_with("file://")) {
                bail!("only http, https and file links can be opened");
            }
            let r = b.page("Page.navigate", json!({ "url": url })).await?;
            if let Some(e) = r["errorText"].as_str().filter(|e| !e.is_empty()) {
                bail!("could not open {url}: {e}");
            }
            b.settle().await;
            b.read(None).await
        }
        "browser_read" => b.read(s("scroll")).await,
        "browser_click" => {
            let n = n("ref").ok_or_else(|| anyhow!("ref (the element's number from browser_read) is required"))?;
            let (x, y, tag) = b.locate(n).await?;
            if tag == "select" {
                bail!("[{n}] is a drop-down list: use browser_type with the option's text instead of clicking it");
            }
            b.click_at(x, y).await?;
            b.settle().await;
            b.read(None).await
        }
        "browser_type" => {
            let n = n("ref").ok_or_else(|| anyhow!("ref (the element's number from browser_read) is required"))?;
            let text = args.get("text").and_then(Value::as_str).unwrap_or("");
            let enter = args.get("enter").and_then(Value::as_bool).unwrap_or(false);
            let (x, y, tag) = b.locate(n).await?;
            if tag == "select" {
                let js = format!(
                    "(() => {{ const e = document.querySelector('[data-c2ref=\"{n}\"]'); const want = {}; \
                     const o = [...e.options].find(o => o.text.trim() === want) || [...e.options].find(o => o.text.trim().toLowerCase().includes(want.toLowerCase()) || o.value === want); \
                     if (!o) return 'none'; e.value = o.value; e.dispatchEvent(new Event('input', {{ bubbles: true }})); e.dispatchEvent(new Event('change', {{ bubbles: true }})); return o.text; }})()",
                    serde_json::to_string(text)?
                );
                let picked = b.eval(&js).await?;
                if picked == "none" {
                    bail!("no option named {text:?} in [{n}]; browser_read lists its options");
                }
                b.settle().await;
                return Ok(json!({ "text": format!("picked {}", picked.as_str().unwrap_or("")) }));
            }
            b.click_at(x, y).await?;
            // Replace what is there unless asked to keep it.
            if args.get("append").and_then(Value::as_bool) != Some(true) {
                let js = format!(
                    "(() => {{ const e = document.querySelector('[data-c2ref=\"{n}\"]'); if (!e) return; \
                     if (e.select) e.select(); else {{ const r = document.createRange(); r.selectNodeContents(e); const sel = getSelection(); sel.removeAllRanges(); sel.addRange(r); }} }})()"
                );
                let _ = b.eval(&js).await;
                b.key("Delete", "Delete", 46, "").await?;
            }
            if !text.is_empty() {
                b.page("Input.insertText", json!({ "text": text })).await?;
            }
            if enter {
                b.key("Enter", "Enter", 13, "\r").await?;
                b.settle().await;
                return b.read(None).await;
            }
            Ok(json!({ "text": format!("typed into [{n}]") }))
        }
        "browser_screenshot" => {
            let r = b.page("Page.captureScreenshot", json!({ "format": "jpeg", "quality": 60 })).await?;
            let data = r["data"].as_str().ok_or_else(|| anyhow!("no picture came back"))?;
            Ok(json!({ "base64": data, "media_type": "image/jpeg" }))
        }
        other => bail!("unknown browser tool {other}"),
    }
}

/// Walks the page in reading order: visible text, headings and interactive elements
/// (each given a `data-c2ref` number for the next call). Called with the character cap.
const OUTLINE_JS: &str = r#"(max) => {
  const inter = 'a[href],button,input,select,textarea,[role=button],[role=link],[role=tab],[role=menuitem],[role=checkbox],[role=radio],[role=option],[role=switch],[role=combobox],[role=textbox],[contenteditable=true],summary';
  const clean = s => (s || '').replace(/\s+/g, ' ').trim();
  const vis = e => { if (!e || !e.isConnected) return false; const r = e.getBoundingClientRect(); if (r.width < 1 && r.height < 1) return false; const s = getComputedStyle(e); return s.visibility !== 'hidden' && s.display !== 'none' && s.opacity !== '0'; };
  const label = e => clean((e.labels && e.labels[0] && e.labels[0].innerText) || e.getAttribute('aria-label') || e.placeholder || e.title || e.alt || e.name || '');
  document.querySelectorAll('[data-c2ref]').forEach(e => e.removeAttribute('data-c2ref'));
  let n = 0, size = 0; const out = [];
  const w = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, { acceptNode(x) {
    if (x.nodeType === 3) { const p = x.parentElement; return p && !p.closest(inter) && clean(x.data) && vis(p) ? 1 : 2; }
    const t = x.tagName; if (t === 'SCRIPT' || t === 'STYLE' || t === 'NOSCRIPT' || t === 'TEMPLATE' || t === 'SVG' || t === 'svg') return 2;
    if (!vis(x)) return 2;
    return x.matches(inter) || /^H[1-6]$/.test(t) ? 1 : 3; } });
  let x;
  while ((x = w.nextNode()) && size < max) {
    let s = '';
    if (x.nodeType === 3) { s = clean(x.data).slice(0, 300); }
    else {
      const tag = x.tagName.toLowerCase();
      if (/^h[1-6]$/.test(tag)) { s = '\n' + '#'.repeat(+tag[1]) + ' ' + clean(x.innerText).slice(0, 200); }
      else {
        n++; x.setAttribute('data-c2ref', n);
        const kind = x.getAttribute('role') || (tag === 'a' ? 'link' : tag === 'input' ? 'input:' + (x.type || 'text') : tag);
        const t = tag === 'input' ? '' : clean(x.innerText).slice(0, 80); const l = label(x);
        s = '[' + n + '] ' + kind; if (t) s += ' "' + t + '"'; if (l && l !== t) s += ' (' + l + ')';
        if ((tag === 'input' || tag === 'textarea') && x.value && x.type !== 'password') s += ' value="' + clean(x.value).slice(0, 60) + '"';
        if (x.checked) s += ' checked';
        if (tag === 'select') { const o = x.options[x.selectedIndex]; s += ' = "' + clean(o ? o.text : '') + '" options: ' + [...x.options].slice(0, 25).map(o => clean(o.text)).join(' | '); }
        if (x.disabled) s += ' disabled';
        if (tag === 'a' && x.href && !x.href.startsWith('javascript')) { const h = x.getAttribute('href') || ''; if (h && h !== '#') s += ' → ' + h.slice(0, 80); }
      }
    }
    if (s) { out.push(s); size += s.length + 1; }
  }
  return JSON.stringify({ title: document.title, url: location.href, scrollY: scrollY, scrollH: document.documentElement.scrollHeight, innerH: innerHeight, text: out.join('\n'), more: size >= max });
}"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_main_browser_process_on_the_profile() {
        let p = "/Users/me/Library/Application Support/c2ly/browser";
        let main = format!("5799 /Applications/Google Chrome.app/Contents/MacOS/Google Chrome --remote-debugging-port=55676 --user-data-dir={p} --no-first-run about:blank");
        assert_eq!(parse_running(&main, p), Some((5799, Some(55676))));
        let helper = format!("5808 /Applications/Google Chrome Helper --type=gpu-process --user-data-dir={p}");
        assert_eq!(parse_running(&helper, p), None, "helpers are not the browser");
        let other = "77 /Applications/Google Chrome.app/Contents/MacOS/Google Chrome --user-data-dir=/Users/me/other";
        assert_eq!(parse_running(other, p), None, "the owner's own Chrome is left alone");
        let noport = format!("12 chrome.exe --user-data-dir={p}");
        assert_eq!(parse_running(&noport, p), Some((12, None)), "an instance without a port is found, to be closed");
        assert_eq!(parse_running("garbage", p), None);
    }

    /// Drives a real Chrome on this computer: `cargo test -p c2ly-core browser -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn opens_reads_clicks_and_types() {
        let url = std::env::var("C2LY_TEST_URL").unwrap_or_else(|_| "https://example.com".into());
        let r = call("browser_open", &json!({ "url": url })).await.unwrap();
        let text = r["text"].as_str().unwrap().to_string();
        println!("{text}");
        assert!(text.contains("[1]"), "numbered elements");
        let shot = call("browser_screenshot", &json!({})).await.unwrap();
        assert!(shot["base64"].as_str().unwrap().len() > 1000);
        let r = call("browser_click", &json!({ "ref": 1 })).await.unwrap();
        println!("after click: {}", r["url"]);
        let r = call("browser_read", &json!({ "scroll": "down" })).await.unwrap();
        println!("{}", r["text"].as_str().unwrap().lines().take(5).collect::<Vec<_>>().join("\n"));
        call("browser_close", &json!({})).await.unwrap();
    }
}
