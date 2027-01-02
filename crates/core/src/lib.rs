//! Headless client core.
//!
//! - Connection + the M4 passkey-style login (challenge/response with an Ed25519
//!   device key held in the OS keychain), then
//! - the device plane from M2: an MCP-shaped tool host (`tools/list` / `tools/call`)
//!   that runs exec / fs / read-bytes against the real machine under a root allowlist,
//!   with exec confined by an OS sandbox ([`sandbox`]).

pub mod activity;
mod awake;
pub mod browser;
pub mod screen;
pub mod consent;
pub mod desktop;
pub mod find;
pub mod folders;
pub mod hooks;
pub mod mcp;
pub mod chat;
pub mod forward;
pub mod identity;
mod kept;
pub use kept::{stop_here, stop_now, Stopped};
mod keystore;
pub mod ownkey;
pub mod sandbox;
pub mod supervisor;
pub mod textfile;
pub mod tls;
pub mod update;

use anyhow::{anyhow, bail, Result};
use c2ly_protocol::transport::recv_json;
use c2ly_protocol::{
    ClientMsg, RpcRequest, ServerMsg, PLANE_CONTROL, PLANE_DEVICE, PROTOCOL_VERSION,
};
use consent::Consent;
use std::path::PathBuf;
use std::sync::Arc;

/// Connect, run the M4 login (challenge/response with the device key), then serve the
/// server's device-plane RPC against the local machine until the connection closes.
/// `invite` is sent only to register a new device. Returns the number of calls served.
pub async fn run_m2(
    url: &str,
    invite: Option<String>,
    root: PathBuf,
    consent: Arc<Consent>,
) -> Result<u64> {
    run_m2_logged(url, invite, root, consent, &|line| println!("{line}")).await
}

/// Same as [`run_m2`] but reports progress through `log` instead of stdout, so a UI
/// Windows process flag: start a console program without a console window.
#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// The app has no console: on Windows a console program it starts would open one of its own, over
/// what the user (or Claude, looking at the screen) is looking at. Elsewhere nothing changes.
pub fn no_console(cmd: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// The invite or seat card a download carried in its file name, as the company's join
/// page names it (`C2_setup_K7QM3XPA.exe`; a browser may add ` (1)`): the code in its
/// usual form (`K7QM-3XPA`, `ABCD-EFGH-JKLM-NPQR`). None for an installer without one
/// (`C2_0.1.21_x64-setup.exe`).
pub fn join_code_in_name(name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    let at = lower.find("setup")? + "setup".len();
    let rest = name[at..].trim_start_matches(['_', '-', ' ']);
    let code: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    if code.len() != 8 && code.len() != 16 {
        return None;
    }
    let up = code.to_ascii_uppercase();
    let parts: Vec<String> = up.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).to_string()).collect();
    Some(parts.join("-"))
}

#[cfg(test)]
mod proxy_tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A proxy that gives `answer` to the first who asks, and what it was asked.
    async fn proxy(answer: &'static str) -> (String, tokio::task::JoinHandle<String>) {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = l.local_addr().unwrap().to_string();
        (at, tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            let mut asked = vec![0u8; 4096];
            let n = s.read(&mut asked).await.unwrap();
            s.write_all(answer.as_bytes()).await.unwrap();
            String::from_utf8_lossy(&asked[..n]).into_owned()
        }))
    }

    /// The window goes by the address alone, so it is in every word on a proxy, and who signs in
    /// to it in none.
    #[tokio::test]
    async fn what_is_said_of_a_proxy_names_it_and_never_who_signs_in_to_it() {
        let (at, asked) = proxy("HTTP/1.1 200 OK\r\n\r\n").await;
        let (_link, said) = super::through_proxy(&format!("http://me:not-a-real-word@{at}"), "example.com", 443).await.unwrap();
        assert_eq!(said, at);
        assert!(asked.await.unwrap().contains("Proxy-Authorization: Basic "));
        for (answer, end) in [
            ("HTTP/1.1  407   Proxy Authentication Required\r\n\r\n", " refused the connection: HTTP/1.1 407 Proxy Authentication Required"),
            ("HTTP/1.1 502 Bad Gateway\r\n\r\n", " refused the connection: HTTP/1.1 502 Bad Gateway"),
            ("", " closed the connection"),
        ] {
            let (at, _asked) = proxy(answer).await;
            let why = super::through_proxy(&format!("me:not-a-real-word@{at}"), "example.com", 443).await.unwrap_err().to_string();
            assert_eq!(why, format!("the proxy {at}{end}"));
        }
        let nobody = { let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); l.local_addr().unwrap().to_string() };
        let why = super::through_proxy(&format!("http://me:not-a-real-word@{nobody}/"), "example.com", 443).await.unwrap_err().to_string();
        assert!(why.starts_with(&format!("the proxy {nobody} could not be reached: ")) && !why.contains("not-a-real-word"), "{why}");
        let why = super::through_proxy("http://me:not-a-real-word@host:80o", "example.com", 443).await.unwrap_err().to_string();
        assert_eq!(why, "the proxy's port is not a number");
    }
}

#[cfg(test)]
mod join_code_tests {
    use super::join_code_in_name as code;

    #[test]
    fn early_challenge_is_asked_in_the_address() {
        assert_eq!(super::early("wss://1.2.3.4:8443"), "wss://1.2.3.4:8443/?early=1");
        assert_eq!(super::early("wss://c2ly.cloud/link"), "wss://c2ly.cloud/link?early=1");
        assert_eq!(super::early("wss://c2ly.cloud/link?tls=1"), "wss://c2ly.cloud/link?tls=1&early=1");
        assert_eq!(super::early("ws://link.c2ly/link"), "ws://link.c2ly/link?early=1");
    }

    #[test]
    fn the_code_comes_out_of_the_installer_name() {
        assert_eq!(code("C2_setup_K7QM3XPA.exe").as_deref(), Some("K7QM-3XPA"));
        assert_eq!(code("C2_setup_k7qm3xpa (1).exe").as_deref(), Some("K7QM-3XPA"), "a second download");
        assert_eq!(code("C2_setup_ABCDEFGHJKMNPQRS.exe").as_deref(), Some("ABCD-EFGH-JKMN-PQRS"), "a seat card");
        assert_eq!(code("C2_0.1.21_x64-setup.exe"), None, "an update has none");
        assert_eq!(code("C2_setup_K7QM.exe"), None);
        assert_eq!(code("c2ly-desktop.exe"), None);
    }
}

/// A canonical path without Windows' verbatim prefix (`\\?\D:\x` becomes `D:\x`):
/// programs started in a verbatim working directory (cmd.exe among them) refuse it as a
/// UNC path. Paths that need the prefix (UNC shares, `\\?\UNC\…`) keep it.
pub fn plain_path(p: std::path::PathBuf) -> std::path::PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if rest.len() >= 3 && rest.as_bytes()[1] == b':' && rest.as_bytes()[0].is_ascii_alphabetic() => {
            std::path::PathBuf::from(rest)
        }
        _ => p,
    }
}

/// A program as it is typed to run it: in quotes when its path needs them (on Windows for
/// PowerShell, which runs a quoted path only after `&`).
pub fn typed(program: &str, windows: bool) -> String {
    let plain = |c: char| c.is_alphanumeric() || "/._-+~".contains(c) || (windows && "\\:".contains(c));
    if program.is_empty() {
        "c2ly-client".into()
    } else if program.chars().all(plain) {
        program.into()
    } else if windows {
        // (PowerShell takes the curly ones for quotes too.)
        format!("& '{}'", program.chars().flat_map(|c| std::iter::repeat_n(c, if "'‘’‚‛".contains(c) { 2 } else { 1 })).collect::<String>())
    } else {
        format!("'{}'", program.replace('\'', "'\\''"))
    }
}

#[cfg(test)]
mod typed_tests {
    use super::typed;

    #[test]
    fn the_command_to_run_again_can_be_typed_as_it_is() {
        assert_eq!(typed("c2ly-client", false), "c2ly-client");
        assert_eq!(typed("", true), "c2ly-client");
        assert_eq!(typed("/Applications/C2 Cloud.app/Contents/MacOS/c2ly-client", false), "'/Applications/C2 Cloud.app/Contents/MacOS/c2ly-client'");
        assert_eq!(typed("/home/d'arc/x", false), r"'/home/d'\''arc/x'");
        assert_eq!(typed(r"C:\Users\a\c2ly-client.exe", true), r"C:\Users\a\c2ly-client.exe");
        assert_eq!(typed(r"C:\Users\d'arc\C2 Cloud\c2ly-client.exe", true), r"& 'C:\Users\d''arc\C2 Cloud\c2ly-client.exe'");
        assert_eq!(typed(r"C:\Users\d’arc\x.exe", true), r"& 'C:\Users\d’’arc\x.exe'");
    }
}

/// The parts of an invite as the administrator sends it, `c2ly1.` + base64url(JSON
/// {u: server URL, p: certificate fingerprint, c: code, a: second way in}).
#[derive(Clone, Debug, PartialEq)]
pub struct Invite {
    pub url: String,
    pub pin: Option<String>,
    pub code: String,
    pub alt: Option<String>,
}

pub fn invite_parts(text: &str) -> Option<Invite> {
    use base64::Engine;
    let body = text.trim().strip_prefix("c2ly1.")?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(body.trim_end_matches('=')).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let part = |k: &str| v[k].as_str().map(str::to_string);
    // (A second way that `set_alt` would not take is none.)
    Some(Invite { url: part("u")?, pin: part("p"), code: part("c")?, alt: part("a").filter(|a| alt_ok(a)) })
}

/// The second way in (wss://name/link on port 443), as the server last said or the app
/// gave it; and whether it was the way that worked last.
static ALT: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
static ALT_WORKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_alt(alt: Option<String>) {
    *ALT.lock().unwrap_or_else(|e| e.into_inner()) = alt.filter(|a| alt_ok(a));
}

fn alt_ok(url: &str) -> bool {
    url.starts_with("wss://") || loopback_ws(url)
}

/// ws:// to this machine itself: a local test of the second way, with
/// no public certificate in front; the server's own pinned TLS still runs inside it.
fn loopback_ws(url: &str) -> bool {
    ["ws://127.0.0.1:", "ws://localhost:", "ws://[::1]:"].iter().any(|p| url.starts_with(p))
}

/// The network changed: the first way is tried first again.
pub fn network_changed() {
    ALT_WORKED.store(false, std::sync::atomic::Ordering::SeqCst);
}

/// How long the first way (8443) has before the second (443) is tried as well.
const FIRST_WAY_SECS: u64 = 4;

/// A link's WebSocket, whichever way it came (straight to 8443, or tunnelled through 443).
trait WsLink:
    futures_util::Stream<Item = Result<tokio_tungstenite::tungstenite::Message, tokio_tungstenite::tungstenite::Error>>
    + futures_util::Sink<tokio_tungstenite::tungstenite::Message, Error = tokio_tungstenite::tungstenite::Error>
    + Send
    + Unpin
{
}
impl<T> WsLink for T where
    T: futures_util::Stream<Item = Result<tokio_tungstenite::tungstenite::Message, tokio_tungstenite::tungstenite::Error>>
        + futures_util::Sink<tokio_tungstenite::tungstenite::Message, Error = tokio_tungstenite::tungstenite::Error>
        + Send
        + Unpin
{
}
type Ws = std::pin::Pin<Box<dyn WsLink>>;
/// An opened link: its WebSocket, when it was last heard, and the proxy it goes through (its
/// address), if any.
type Opened = (Ws, c2ly_protocol::transport::Activity, Option<String>);
type RawWs = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<c2ly_protocol::transport::Watched<tokio::net::TcpStream>>>;

/// An HTTP proxy the owner set (Settings → Connection), else HTTPS_PROXY / ALL_PROXY
/// from the environment: `http://[user:password@]host:port`.
static PROXY: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub fn set_proxy(p: Option<String>) {
    *PROXY.lock().unwrap_or_else(|e| e.into_inner()) = p.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
}

fn proxy() -> Option<String> {
    PROXY.lock().unwrap_or_else(|e| e.into_inner()).clone().or_else(|| {
        ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"].iter().find_map(|k| std::env::var(k).ok()).filter(|p| p.starts_with("http://") || !p.contains("://"))
    })
}

/// Whether NO_PROXY / no_proxy names `host` (a name, a ".domain" or "domain" suffix, or *).
fn no_proxy(host: &str) -> bool {
    let list = std::env::var("NO_PROXY").or_else(|_| std::env::var("no_proxy")).unwrap_or_default();
    let host = host.to_ascii_lowercase();
    list.split(',').map(|e| e.trim().to_ascii_lowercase()).filter(|e| !e.is_empty()).any(|e| {
        let e = e.split(':').next().unwrap_or("").to_string();
        e == "*" || host == e.trim_start_matches('.') || host.ends_with(&format!(".{}", e.trim_start_matches('.')))
    })
}

/// What `http://[user:password@]host:port` says: who signs in to it, its host and its port.
fn proxy_parts(proxy: &str) -> Result<(Option<String>, String, u16)> {
    let rest = proxy.strip_prefix("http://").unwrap_or(proxy).trim_end_matches('/');
    let (auth, at) = match rest.rsplit_once('@') {
        Some((a, h)) => (Some(a.to_string()), h),
        None => (None, rest),
    };
    let (ph, pp) = match at.rsplit_once(':') {
        Some((h, p)) => (h.to_string(), p.parse::<u16>().map_err(|_| anyhow!("the proxy's port is not a number"))?),
        None => (at.to_string(), 8080),
    };
    Ok((auth, ph.trim_start_matches('[').trim_end_matches(']').to_string(), pp))
}

fn host_port(host: &str, port: u16) -> String {
    if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") }
}

/// A tunnel through an HTTP proxy (CONNECT): what goes through it is the link's own TLS,
/// which the proxy cannot read. With the proxy's address, without who signs in to it: the
/// window tells by it whether this very proxy has worked before (every refusal here names it too).
async fn through_proxy(proxy: &str, host: &str, port: u16) -> Result<(tokio::net::TcpStream, String)> {
    use base64::Engine as _;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (auth, ph, pp) = proxy_parts(proxy)?;
    let (target, at) = (host_port(host, port), host_port(&ph, pp));
    let mut s = tokio::net::TcpStream::connect((ph.as_str(), pp)).await.map_err(|e| anyhow!("the proxy {at} could not be reached: {e}"))?;
    let closed = |why: String| anyhow!("the proxy {at} closed the connection{why}");
    let mut req = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
    if let Some(a) = auth {
        req.push_str(&format!("Proxy-Authorization: Basic {}\r\n", base64::engine::general_purpose::STANDARD.encode(a)));
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes()).await.map_err(|e| closed(format!(": {e}")))?;
    // The proxy's answer, up to the blank line (no more: what follows is the link's).
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 8192 || s.read(&mut b).await.map_err(|e| closed(format!(": {e}")))? == 0 {
            return Err(closed(String::new()));
        }
        head.push(b[0]);
    }
    let head = String::from_utf8_lossy(&head);
    let first: Vec<&str> = head.lines().next().unwrap_or("").split_whitespace().collect();
    if first.get(1) != Some(&"200") {
        return Err(anyhow!("the proxy {at} refused the connection: {}", first.join(" ")));
    }
    Ok((s, at))
}

/// The socket to `url`'s host and port (no delay on small frames), its reads watched
/// (a large frame arriving slowly still shows the server alive), then the WebSocket over
/// it, with TLS by `connector` (None: the public certificates, as a browser).
async fn open_ws(url: &str, connector: Option<tokio_tungstenite::Connector>, login: Option<String>) -> Result<Opened> {
    let (ws, act, via) = open_raw(&early(url), connector, login).await?;
    Ok((Box::pin(ws), act, via))
}

/// The second way (443): the WebSocket to `alt` with the name's public certificate, and
/// inside it the server's own TLS, checked against the pin, then the link's WebSocket.
/// Whoever ends the outer TLS (Caddy; or anyone holding a public certificate for the
/// name and sitting in the way) carries only the inner TLS and can neither read nor
/// change the link. Without a pin (a test setup) the outer WebSocket is the link.
async fn open_tunnel(alt: &str, login: Option<String>) -> Result<Opened> {
    let Some(pin) = tls::pin().filter(|p| !p.trim().is_empty()) else {
        return open_ws(alt, None, None).await;
    };
    let url = format!("{alt}{}tls=1", if alt.contains('?') { '&' } else { '?' });
    // The quick login goes on the inner upgrade only, never where Caddy reads it.
    let (outer, act, via) = open_raw(&url, None, None).await?;
    let connector = tokio_rustls::TlsConnector::from(tls::pinned_config(&pin)?);
    let name = rustls::pki_types::ServerName::try_from("link.c2ly").map_err(|e| anyhow!("{e}"))?.to_owned();
    let inner = connector
        .connect(name, c2ly_protocol::transport::WsBytes::new(outer))
        .await
        .map_err(|e| anyhow!("the server's own TLS through port 443 failed: {e}"))?;
    let (ws, _) = tokio_tungstenite::client_async(with_login(&early("ws://link.c2ly/link"), login)?, inner).await?;
    Ok((Box::pin(ws), act, via))
}

/// Ask for the login challenge right behind the WebSocket's answer (`early=1`): the
/// Hello and the Proof then go together and login takes one round trip, not two.
/// Servers before it ignore the address's query and challenge after the Hello as before.
fn early(url: &str) -> String {
    let path_at = url.find("://").map(|i| i + 3).unwrap_or(0);
    let url = if url[path_at..].contains('/') { url.to_string() } else { format!("{url}/") };
    format!("{url}{}early=1", if url.contains('?') { '&' } else { '?' })
}

/// The upgrade request to `url`, with the quick login in its header when there is one.
fn with_login(url: &str, login: Option<String>) -> Result<tokio_tungstenite::tungstenite::handshake::client::Request> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
    let mut req = url.into_client_request()?;
    if let Some(h) = login.and_then(|h| tokio_tungstenite::tungstenite::http::HeaderValue::from_str(&h).ok()) {
        req.headers_mut().insert(c2ly_protocol::QUICK_LOGIN_HEADER, h);
    }
    Ok(req)
}

async fn open_raw(url: &str, connector: Option<tokio_tungstenite::Connector>, login: Option<String>) -> Result<(RawWs, c2ly_protocol::transport::Activity, Option<String>)> {
    let uri: tokio_tungstenite::tungstenite::http::Uri = url.parse().map_err(|_| anyhow!("not an address: {url}"))?;
    let host = uri.host().ok_or_else(|| anyhow!("no host in {url}"))?.trim_start_matches('[').trim_end_matches(']').to_string();
    let port = uri.port_u16().unwrap_or(if uri.scheme_str() == Some("wss") { 443 } else { 80 });
    let (tcp, via) = match proxy().filter(|_| !no_proxy(&host)) {
        Some(p) => through_proxy(&p, &host, port).await.map(|(tcp, at)| (tcp, Some(at)))?,
        None => (tokio::net::TcpStream::connect((host.as_str(), port)).await?, None),
    };
    let _ = tcp.set_nodelay(true);
    let (tcp, act) = c2ly_protocol::transport::watched(tcp);
    let (ws, _) = tokio_tungstenite::client_async_tls_with_config(with_login(url, login)?, tcp, None, connector).await?;
    Ok((ws, act, via))
}

/// Open the WebSocket: the server's own way (8443, its pinned certificate), and when that
/// does not answer within a few seconds or is refused, the second way through 443 (the
/// name's public certificate, like a browser). Whichever worked is tried first next
/// time, until the network changes. The device proves who it is the same way on both.
async fn dial(url: &str, login: Option<String>) -> Result<(Opened, bool)> {
    let alt = ALT.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let first = |url: String| {
        let login = login.clone();
        async move {
            if url.starts_with("wss://") {
                let pin = tls::pin().ok_or_else(|| anyhow!("wss:// needs the server's cert fingerprint (C2LY_CERT_SHA256, or the app's setting)"))?;
                let connector = tls::pinned_connector(&pin)?;
                open_ws(&url, Some(connector), login).await
            } else {
                open_ws(&url, None, None).await
            }
        }
    };
    let second = |alt: String| {
        let login = login.clone();
        async move { open_tunnel(&alt, login).await }
    };
    let Some(alt) = alt.filter(|a| a != url) else {
        return Ok((within(first(url.to_string())).await??, false));
    };
    if ALT_WORKED.load(std::sync::atomic::Ordering::SeqCst) {
        if let Ok(Ok(ws)) = within(second(alt.clone())).await {
            return Ok((ws, true));
        }
        ALT_WORKED.store(false, std::sync::atomic::Ordering::SeqCst);
        return Ok((within(first(url.to_string())).await??, false));
    }
    // The first way alone for a few seconds; then both, the first to open wins, all
    // within the connection wait the owner set (a slow line still gets it whole).
    let total = std::time::Duration::from_secs(CONNECT_SECS.load(std::sync::atomic::Ordering::SeqCst));
    let deadline = tokio::time::Instant::now() + total;
    let one = first(url.to_string());
    tokio::pin!(one);
    let why_first = match tokio::time::timeout(std::time::Duration::from_secs(FIRST_WAY_SECS).min(total), &mut one).await {
        Ok(Ok(ws)) => return Ok((ws, false)),
        Ok(Err(e)) => Some(e.to_string()),
        Err(_) => None, // still trying: it keeps going beside the second way
    };
    let two = second(alt);
    tokio::pin!(two);
    let mut first_done = why_first.is_some();
    let mut why_first = why_first.unwrap_or_default();
    let mut why_second = String::new();
    let mut second_done = false;
    loop {
        if first_done && second_done {
            return Err(anyhow!("the server could not be reached: port 8443 ({why_first}), port 443 ({why_second})"));
        }
        tokio::select! {
            r = &mut one, if !first_done => match r {
                Ok(ws) => return Ok((ws, false)),
                Err(e) => { first_done = true; why_first = e.to_string(); }
            },
            r = &mut two, if !second_done => match r {
                Ok(ws) => {
                    ALT_WORKED.store(true, std::sync::atomic::Ordering::SeqCst);
                    return Ok((ws, true));
                }
                Err(e) => { second_done = true; why_second = e.to_string(); }
            },
            _ = tokio::time::sleep_until(deadline) => {
                let secs = total.as_secs();
                return Err(anyhow!("could not reach the server within {secs} s (port 8443{}; port 443{})",
                    if first_done { format!(": {why_first}") } else { String::new() },
                    if second_done { format!(": {why_second}") } else { String::new() }));
            }
        }
    }
}

/// How long connecting may take before it counts as failed (seconds; the app's
/// "connection wait" setting, default 15).
static CONNECT_SECS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(15);

pub fn set_connect_timeout(secs: u64) {
    CONNECT_SECS.store(secs.clamp(5, 600), std::sync::atomic::Ordering::SeqCst);
}

async fn within<F: std::future::Future>(f: F) -> Result<F::Output> {
    let secs = CONNECT_SECS.load(std::sync::atomic::Ordering::SeqCst);
    tokio::time::timeout(std::time::Duration::from_secs(secs), f)
        .await
        .map_err(|_| anyhow!("could not reach the server within {secs} s"))
}

/// An authenticated control-plane connection (used by terminal companion CLI commands
/// `pair` and `term`, without starting a desktop device-tool host).
pub struct ControlSession {
    pub tx: c2ly_protocol::transport::MuxSender,
    pub control: tokio::sync::mpsc::Receiver<Vec<u8>>,
    pub device_id: String,
    pub server: String,
    pub member: Option<String>,
}

/// Dial, authenticate with Challenge/Proof (and optional server proof / TLS pin), and
/// return an open control-plane session for lightweight CLI commands (`pair`, `term`).
pub async fn connect_control(
    url: &str,
    invite: Option<String>,
    device_name: Option<String>,
) -> Result<ControlSession> {
    let key = identity::load_or_create()?;
    let invite = invite.map(|i| invite_parts(&i).map(|i| i.code).unwrap_or(i));
    let server_nonce = c2ly_protocol::crypto::random_nonce();
    let name = device_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(computer_name);
    let hello = ClientMsg::Hello {
        proto: PROTOCOL_VERSION,
        device_id: key.device_id(),
        public_key: key.public_b64(),
        invite,
        name,
        takeover: false,
        member_name: None,
        zip: true,
        server_nonce: Some(server_nonce.clone()),
        stops: true,
    };
    let pin = tls::pin().filter(|p| !p.trim().is_empty());
    let quick = pin.as_deref().map(|pin| {
        let nonce = c2ly_protocol::crypto::random_nonce();
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let signature = key.sign_b64(&c2ly_protocol::quick_login_message(&nonce, at, &key.device_id(), pin));
        c2ly_protocol::QuickLogin { hello: hello.clone(), nonce, at, signature }.to_header()
    });

    let ((ws, act, _), _via_alt) = dial(url, quick).await?;
    let (tx, mut control, _device) = c2ly_protocol::transport::mux_watched(ws, act);
    tx.send_json(PLANE_CONTROL, &hello).await?;

    let mut reply = recv_json::<ServerMsg>(&mut control).await?;
    if let ServerMsg::Challenge { nonce, cert, proof } = reply {
        if let (Some(pin), Some(cert), Some(proof)) = (pin.as_deref(), cert, proof) {
            tls::check_server_proof(
                pin,
                &cert,
                &proof,
                &c2ly_protocol::server_proof_message(&server_nonce, &key.device_id()),
            )
            .map_err(|e| anyhow!("the server could not prove who it is: {e}"))?;
        }
        let signed = match pin.as_deref() {
            Some(pin) => c2ly_protocol::login_message(&nonce, &key.device_id(), pin),
            None => nonce.as_bytes().to_vec(),
        };
        tx.send_json(PLANE_CONTROL, &ClientMsg::Proof { signature: key.sign_b64(&signed) }).await?;
        reply = recv_json::<ServerMsg>(&mut control).await?;
    }

    match reply {
        ServerMsg::Welcome { server, member, zip, cert, proof, .. } => {
            if let (Some(pin), Some(cert), Some(proof)) = (pin.as_deref(), cert, proof) {
                tls::check_server_proof(
                    pin,
                    &cert,
                    &proof,
                    &c2ly_protocol::server_proof_message(&server_nonce, &key.device_id()),
                )
                .map_err(|e| anyhow!("the server could not prove who it is: {e}"))?;
            }
            tx.set_zip(zip);
            Ok(ControlSession {
                tx,
                control,
                device_id: key.device_id(),
                server,
                member,
            })
        }
        ServerMsg::Error { message } => bail!("server rejected the device: {message}"),
        other => Err(anyhow!("expected a challenge or welcome, got {other:?}")),
    }
}

/// (M5) can stream it live. The CLI passes a `println!` logger.
pub async fn run_m2_logged(
    url: &str,
    invite: Option<String>,
    root: PathBuf,
    consent: Arc<Consent>,
    log: &(dyn Fn(String) + Send + Sync),
) -> Result<u64> {
    run_line(url, invite, root, consent, log, &kept::Kept::default()).await
}

/// How long the key may take before that is said.
const KEY_WAIT: std::time::Duration = std::time::Duration::from_secs(if cfg!(test) { 1 } else { 3 });

/// The key of this computer, read beside the loop: after an update macOS asks the person first
/// whether the new program may, and until they answer nothing moves here. That is said
/// (`status:key`, where it is what is waited for: `asks`), and a pause or stop gets through.
async fn said_if_long<T>(mut read: tokio::task::JoinHandle<T>, asks: bool, log: &(dyn Fn(String) + Send + Sync)) -> Result<T> {
    if let Ok(got) = tokio::time::timeout(KEY_WAIT, &mut read).await {
        return got.map_err(|e| anyhow!("reading this computer's key: {e}"));
    }
    if asks {
        log("status:key".to_string());
    }
    let got = read.await.map_err(|e| anyhow!("reading this computer's key: {e}"))?;
    if asks {
        log("status:connecting".to_string());
    }
    Ok(got)
}

/// One connection of a device loop, whose calls (`kept`) outlast it.
pub(crate) async fn run_line(
    url: &str,
    invite: Option<String>,
    root: PathBuf,
    consent: Arc<Consent>,
    log: &(dyn Fn(String) + Send + Sync),
    kept: &kept::Kept,
) -> Result<u64> {
    let ask = identity::asking();
    let key = said_if_long(tokio::task::spawn_blocking(ask), cfg!(target_os = "macos"), log).await??;

    // Hello: identity + optional invite (the code out of a whole `c2ly1.` invite, or a
    // seat card's key, with the name a new employee goes by).
    let invite = invite.map(|i| invite_parts(&i).map(|i| i.code).unwrap_or(i));
    let member_name = MEMBER_NAME.lock().unwrap_or_else(|e| e.into_inner()).take();
    // The server proves who it is by signing this (see `ServerMsg::Challenge`).
    let server_nonce = c2ly_protocol::crypto::random_nonce();
    let hello = ClientMsg::Hello {
        proto: PROTOCOL_VERSION,
        device_id: key.device_id(),
        public_key: key.public_b64(),
        invite,
        name: computer_name(),
        takeover: TAKEOVER.swap(false, std::sync::atomic::Ordering::SeqCst),
        member_name,
        zip: true,
        server_nonce: Some(server_nonce.clone()),
        stops: true,
    };
    // The quick login rides on the upgrade request: a server that takes it answers with
    // Welcome at once; one that does not (an older one, or our clock too far from its)
    // challenges, and the Hello sent as a frame below is answered as before.
    let pin = tls::pin().filter(|p| !p.trim().is_empty());
    let quick = pin.as_deref().map(|pin| {
        let nonce = c2ly_protocol::crypto::random_nonce();
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let signature = key.sign_b64(&c2ly_protocol::quick_login_message(&nonce, at, &key.device_id(), pin));
        c2ly_protocol::QuickLogin { hello: hello.clone(), nonce, at, signature }.to_header()
    });

    // wss:// uses a pinned self-signed server cert (C2LY_CERT_SHA256); ws:// is plain;
    // the second way (443) when the first does not answer.
    let ((ws, act, through), _via_alt) = dial(url, quick).await?;
    let line = act.clone();
    let (tx, mut control, mut device) = c2ly_protocol::transport::mux_watched(ws, act);
    tx.send_json(PLANE_CONTROL, &hello).await?;

    // Challenge → Proof: sign the server's nonce with the device key; and first, the
    // server's own proof when it gives one: its pinned certificate's key signed our
    // nonce. (Both ways already end in the pinned TLS: through 443 it runs inside the
    // WebSocket, see `open_tunnel`.) A server that took the quick login skips this.
    let mut reply = recv_json::<ServerMsg>(&mut control).await?;
    if let ServerMsg::Challenge { nonce, cert, proof } = reply {
        if let (Some(pin), Some(cert), Some(proof)) = (pin.as_deref(), cert, proof) {
            tls::check_server_proof(pin, &cert, &proof, &c2ly_protocol::server_proof_message(&server_nonce, &key.device_id()))
                .map_err(|e| anyhow!("the server could not prove who it is: {e}"))?;
        }
        // Sign the nonce bound to the certificate pinned here (login v2), so the
        // signature is good only at the server that certificate belongs to.
        let signed = match pin.as_deref() {
            Some(pin) => c2ly_protocol::login_message(&nonce, &key.device_id(), pin),
            None => nonce.as_bytes().to_vec(),
        };
        tx.send_json(PLANE_CONTROL, &ClientMsg::Proof { signature: key.sign_b64(&signed) }).await?;
        reply = recv_json::<ServerMsg>(&mut control).await?;
    }

    // Welcome (or rejection: bad signature / single-session / unknown device).
    match reply {
        ServerMsg::Welcome { proto, server, session_id, member, zip, cert, proof, stops } => {
            // The challenge came early or not at all: the server's proof comes here.
            if let (Some(pin), Some(cert), Some(proof)) = (pin.as_deref(), cert, proof) {
                tls::check_server_proof(pin, &cert, &proof, &c2ly_protocol::server_proof_message(&server_nonce, &key.device_id()))
                    .map_err(|e| anyhow!("the server could not prove who it is: {e}"))?;
            }
            // The server compresses large frames to us; we do the same to it.
            tx.set_zip(zip);
            kept.server_reads_stops(stops);
            log(format!("control: logged in to {server} (proto {proto}); session {session_id}"));
            if let Some(m) = member {
                log(format!("member:{}", serde_json::json!({ "name": m })));
            }
        }
        ServerMsg::Error { message } => {
            // Blocked, moved, locked: nothing goes on running for this server.
            kept.end_all();
            bail!("server rejected the device: {message}")
        }
        other => return Err(anyhow!("expected a challenge or welcome, got {other:?}")),
    }

    let host = Arc::new(device::DeviceHost::with_consent(root, consent));
    log(format!("device: serving tools under {}", host.root().display()));

    let reads_stops = kept.reads_stops();
    let mut chat_rx = chat::connect();
    // Online once what the window sends reaches this link (messages it kept are sent
    // again on this word).
    // Before it, the proxy this link goes through, if any.
    log(format!("proxy:{}", through.unwrap_or_default()));
    log("status:online".to_string());
    for note in kept.line_up() {
        log(format!("activity:{note}"));
    }
    let _line = kept::Line(kept);
    // Stops made here that the server may not know of: before anything else it hears. (None for
    // an older server, which would stop what is there now.)
    for (session, what) in kept.owed() {
        tx.send_json(PLANE_CONTROL, &ClientMsg::ChatStop { session, turn: what.turn, ids: what.ids }).await?;
    }
    let mut served = 0u64;
    // Calls run beside the loop, so a long command does not hold up the window's
    // messages (a Stop among them); `kept` has them, and ends them on a `cancel`.
    let mut running = futures_util::stream::FuturesUnordered::new();
    let mut running_ids = std::collections::BTreeSet::new();
    let nudge = supervisor::nudges();
    let mut quiet = Quiet::default();
    loop {
        tokio::select! {
            // A command runs here for the server, or a port is in use: a new line would cut it
            // off, so the old one has all its time to come back by itself.
            _ = quiet.due(&line, || !running_ids.is_empty() || forward::busy()) => tx.probe(),
            // The network has just changed: make sure this link still answers.
            _ = nudge.notified() => tx.probe(),
            msg = chat_rx.recv() => {
                let Some(msg) = msg else { break }; // a newer loop took over the window
                // The last look: as this very line's server said.
                if chat::names_what(&msg) && !reads_stops {
                    continue;
                }
                tx.send_json(PLANE_CONTROL, &msg).await?;
            }
            buf = device.recv() => {
                // A closed plane means the socket is gone: leave, so the supervisor
                // reconnects now, not once something has to be sent.
                let Some(buf) = buf else { break };
                let req: RpcRequest = c2ly_protocol::decode(&buf)?;
                log(format!("device: <- {} (id {})", req.method, req.id));
                if req.method == "cancel" {
                    // A notification (no answer of its own): these calls, or (an older
                    // server) all of them. Each is answered as stopped, so the server's
                    // link goes on.
                    match req.params["calls"].as_array() {
                        Some(calls) => kept.stop(&calls.iter().filter_map(|c| c.as_str()).collect::<Vec<_>>()),
                        None => kept.stop_all(),
                    }
                    continue;
                }
                let (key, _) = kept::key_of(&req);
                if req.method == "call/keep" {
                    // A notification: the server will ask for this call's answer, once
                    // what it has asked before is answered.
                    kept.ask(&key);
                    continue;
                }
                kept.arrived();
                running_ids.insert(req.id);
                let id = req.id;
                match req.method.as_str() {
                    "call/result" => kept.ask(&key),
                    _ => kept.start(&host, req),
                }
                running.push(async move {
                    let (resp, ended) = kept.answer(&key, id).await;
                    (key, resp, ended.and_then(|e| e.take_note()))
                });
            }
            Some((key, resp, note)) = futures_util::StreamExt::next(&mut running), if !running.is_empty() => {
                running_ids.remove(&resp.id);
                if let Some(a) = note {
                    log(format!("activity:{a}"));
                }
                tx.send_json(PLANE_DEVICE, &resp).await?;
                kept.answered(&key);
                served += 1;
            }
            buf = control.recv() => {
                let Some(buf) = buf else { break };
                // The server reports this device's spend as a `usage:<json>` line; the UI
                // shows it, the CLI just prints it. Anything else on control is ignored.
                if let Ok(ServerMsg::Usage { five_hours, today, week, month, budget_usd, locked, quota, quota_at, expires_at, points, auto_renew, label, cloud, move_min, me, former, forecast, forecast_pct, rewind_ids }) =
                    c2ly_protocol::decode(&buf)
                {
                    let v = serde_json::json!({
                        "five_hours": five_hours, "today": today, "week": week, "month": month, "budget_usd": budget_usd,
                        "locked": locked, "quota": quota, "quota_at": quota_at, "expires_at": expires_at,
                        "points": points, "auto_renew": auto_renew, "label": label, "cloud": cloud, "move_min": move_min, "me": me, "former": former,
                        "forecast": forecast, "forecast_pct": forecast_pct, "rewind_ids": rewind_ids
                    });
                    log(format!("usage:{v}"));
                } else if forward::on_frame(&buf) {
                    // A forwarded port's data: carried to its connection, not logged.
                } else if let Some(line) = chat::line(&buf) {
                    match c2ly_protocol::decode(&buf) {
                        Ok(ServerMsg::ChatEvent { session, turn: Some(turn), .. }) => kept.saw(&session, &turn),
                        Ok(ServerMsg::ChatEvent { kind, text, .. }) if kind == "refused" => kept.refused(&text),
                        // Also the one that began a conversation: this says which it is.
                        Ok(ServerMsg::ChatEvent { session, kind, text, .. }) if kind == "accepted" => kept.accepted(&session, &text),
                        _ => {}
                    }
                    log(line);
                } else if let Ok(ServerMsg::ChatStopped { session, turn, ids }) = c2ly_protocol::decode(&buf) {
                    log(chat::stopped_line(&session, turn.as_deref()));
                    kept.settled(&session, &kept::Stopped { turn, ids });
                } else if let Ok(ServerMsg::ChatTurn { session, turn }) = c2ly_protocol::decode(&buf) {
                    kept.saw(&session, &turn);
                } else if let Ok(ServerMsg::Error { message }) = c2ly_protocol::decode(&buf) {
                    // Said just before the server ends this connection (say, signed in elsewhere).
                    kept.end_all();
                    log(format!("server: {message}"));
                } else if let Ok(ServerMsg::Endpoint { url, pin, alt }) = c2ly_protocol::decode(&buf) {
                    if alt.is_some() {
                        set_alt(alt.clone());
                    }
                    let v = serde_json::json!({ "url": url, "pin": pin, "alt": alt });
                    log(format!("endpoint:{v}"));
                } else if let Ok(ServerMsg::Policy { network }) = c2ly_protocol::decode(&buf) {
                    crate::sandbox::set_server_network(network);
                    let v = serde_json::json!({ "network": network });
                    log(format!("policy:{v}"));
                } else if let Ok(ServerMsg::Release { manifest, signature }) =
                    c2ly_protocol::decode(&buf)
                {
                    match update::accept_notice(&manifest, &signature) {
                        Ok(Some(m)) => {
                            let v = serde_json::json!({
                                "version": m.version,
                                "current": update::CURRENT_VERSION,
                                "notes": m.notes,
                                "artifact": m.for_this_platform(),
                                "platform": update::platform(),
                            });
                            log(format!("update:{v}"));
                        }
                        Ok(None) => {} // verified, but not newer than this build
                        Err(e) => log(format!("update: notice ignored: {e}")),
                    }
                }
            }
            else => break,
        }
    }
    Ok(served)
}

/// Nothing came from the server for this long: it is asked whether the line is alive, long before
/// silence alone ends it. (It pings every 15 s by itself, so on a line at rest this is asked now
/// and then; the answer is a few bytes.)
const QUIET: std::time::Duration = std::time::Duration::from_secs(if cfg!(test) { 1 } else { 10 });

/// When to ask. Its clock goes on whatever else happens on the link meanwhile.
struct Quiet {
    /// The silence it was last asked in, by when that began.
    asked: Option<tokio::time::Instant>,
    look: std::pin::Pin<Box<tokio::time::Sleep>>,
}

impl Default for Quiet {
    fn default() -> Self {
        Self { asked: None, look: Box::pin(tokio::time::sleep(QUIET)) }
    }
}

impl Quiet {
    /// Returns when to ask: once in each silence of the `line`, and not while it is `busy`. May be
    /// dropped and called again at any time.
    async fn due(&mut self, line: &c2ly_protocol::transport::Activity, busy: impl Fn() -> bool) {
        loop {
            self.look.as_mut().await;
            let (since, now) = (line.last(), tokio::time::Instant::now());
            let silent = since + QUIET <= now;
            // Asked already, or not to be asked now: looked at again a little later.
            self.look.as_mut().reset(if silent { now + QUIET / 10 } else { since + QUIET });
            if silent && !busy() && self.asked != Some(since) {
                self.asked = Some(since);
                return;
            }
        }
    }
}

/// The next login was asked for by hand (the supervisor sets it when the owner connects):
/// it may sign this employee out of another computer. Reconnects do not.
pub(crate) static TAKEOVER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The name a new employee joining with a seat card goes by (set by the app before it
/// connects with the card; sent with the next Hello only).
pub static MEMBER_NAME: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// A small public JSON document (the company's seats.json), or None.
pub async fn fetch_json(url: &str) -> Option<serde_json::Value> {
    if !url.starts_with("https://") {
        return None;
    }
    let r = reqwest::Client::builder().timeout(std::time::Duration::from_secs(8)).build().ok()?.get(url).send().await.ok()?;
    if !r.status().is_success() {
        return None;
    }
    serde_json::from_str(&r.text().await.ok()?).ok()
}

/// This computer's name (as shown on the network), if it has one.
fn computer_name() -> Option<String> {
    #[cfg(windows)]
    let name = std::env::var("COMPUTERNAME").ok();
    #[cfg(target_os = "macos")]
    let name = std::process::Command::new("scutil").args(["--get", "ComputerName"]).output().ok()
        .filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    #[cfg(not(any(windows, target_os = "macos")))]
    let name = std::fs::read_to_string("/etc/hostname").ok().map(|s| s.trim().to_string());
    name.filter(|n| !n.is_empty())
}

pub mod device {
    //! The device host: runs the server's reverse RPC on the local machine. Every
    //! path is relative and resolved under a single root; anything escaping the root
    //! is refused. (OS sandbox + per-call consent are M4 — this is the first gate.)

    use crate::consent::Consent;
    use anyhow::{anyhow, bail, Result};
    use base64::Engine;
    use c2ly_protocol::{RpcError, RpcRequest, RpcResponse};
    use std::sync::Arc;
    use serde_json::{json, Value};
    use std::path::{Component, Path, PathBuf};

    // Output caps: everything a tool returns goes into the model's context, so a large
    // file or a chatty command must not land there whole. The model pages or searches.
    const READ_LINES: usize = 400; // default fs_read page
    const READ_MAX_BYTES: usize = 64 * 1024; // hard cap per fs_read page
    const EXEC_MAX_BYTES: usize = 16 * 1024; // per stream; head + tail kept
    const LIST_MAX: usize = 500;
    const IMAGE_MAX_BYTES: usize = 4 * 1024 * 1024;
    const BYTES_PREVIEW: usize = 3 * 1024; // non-image read_bytes

    pub struct DeviceHost {
        root: PathBuf,
        consent: Arc<Consent>,
    }

    /// How far the agent may reach on this computer, as the administrator set it for
    /// the employee (the server passes it with every call): `project` keeps every path
    /// in the project folder; `read` lets reads go anywhere and keeps writes in the
    /// folder; `full` lets both go anywhere. Paths outside the folder are absolute.
    #[derive(Clone, Copy, PartialEq, Debug)]
    pub enum Access {
        Project,
        Read,
        Full,
    }

    /// Set by the device owner: writes stay in the working folder even when the
    /// administrator allows more (reads keep whatever reach they were given).
    static WRITES_IN_FOLDER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    pub fn set_writes_in_folder(on: bool) {
        WRITES_IN_FOLDER.store(on, std::sync::atomic::Ordering::SeqCst);
    }

    impl Access {
        /// The administrator's reach, narrowed by the owner's switch: `full` becomes `read`.
        pub fn owner_limited(self) -> Self {
            Self::limited(self, WRITES_IN_FOLDER.load(std::sync::atomic::Ordering::SeqCst))
        }
        fn limited(self, writes_in_folder: bool) -> Self {
            if writes_in_folder && self == Access::Full { Access::Read } else { self }
        }
    }

    #[cfg(test)]
    #[test]
    fn the_owner_keeps_writes_in_the_folder() {
        assert_eq!(Access::Full.limited(true), Access::Read);
        assert_eq!(Access::Full.limited(false), Access::Full);
        assert_eq!(Access::Read.limited(true), Access::Read);
        assert_eq!(Access::Project.limited(true), Access::Project, "never widened");
    }

    impl Access {
        fn from(v: Option<&str>) -> Self {
            match v {
                Some("full") => Access::Full,
                Some("read") => Access::Read,
                _ => Access::Project,
            }
        }
    }

    /// What the server sends along with a tool call.
    pub struct Opts {
        pub access: Access,
        /// Seconds one `exec` may run (clamped to 10 s – 1 h); None: this device's default.
        pub timeout: Option<u64>,
    }

    /// Commands started with `background: true`, kept across reconnects until the app
    /// quits (they are killed with it).
    struct Job {
        child: tokio::process::Child,
        out: Arc<std::sync::Mutex<Vec<u8>>>,
        command: String,
        began: std::time::Instant,
        /// The tasks copying its output: waited for once it has ended, so that "ended"
        /// is never said before its last words are in `out`.
        readers: Vec<tokio::task::JoinHandle<()>>,
        /// What it started (see `Group`), ended with it by `job_kill`.
        group: Group,
    }
    const JOB_KEEP_BYTES: usize = 256 * 1024; // most recent output kept per job
    fn jobs() -> &'static tokio::sync::Mutex<std::collections::BTreeMap<u32, Job>> {
        static JOBS: std::sync::OnceLock<tokio::sync::Mutex<std::collections::BTreeMap<u32, Job>>> =
            std::sync::OnceLock::new();
        JOBS.get_or_init(Default::default)
    }

    /// Copy a stream into a job's output, keeping only the most recent bytes.
    fn collect<R: tokio::io::AsyncRead + Unpin + Send + 'static>(mut r: R, out: Arc<std::sync::Mutex<Vec<u8>>>) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            use tokio::io::AsyncReadExt;
            let mut buf = [0u8; 8192];
            while let Ok(n) = r.read(&mut buf).await {
                if n == 0 {
                    break;
                }
                let mut o = out.lock().unwrap_or_else(|e| e.into_inner());
                o.extend_from_slice(&buf[..n]);
                if o.len() > JOB_KEEP_BYTES {
                    let cut = o.len() - JOB_KEEP_BYTES;
                    o.drain(..cut);
                }
            }
        })
    }

    impl DeviceHost {
        /// A host that runs every call (consent mode "skip").
        pub fn new(root: PathBuf) -> Self {
            Self::with_consent(root, Consent::new(crate::consent::Mode::Skip))
        }

        pub fn with_consent(root: PathBuf, consent: Arc<Consent>) -> Self {
            Self { root, consent }
        }

        /// Ask the device owner when the consent mode covers this call.
        async fn allowed(&self, tool: &str, summary: &str) -> Result<()> {
            if self.consent.approve(tool, summary).await {
                // The line may have gone while the owner was asked.
                crate::kept::begin().await;
                Ok(())
            } else {
                Err(anyhow!(
                    "the device owner declined this {tool} call; do not retry it — \
                     continue another way or say what you need and why"
                ))
            }
        }

        pub fn root(&self) -> &Path {
            &self.root
        }

        /// Turn a request into a response, mapping any error into an `RpcError`.
        pub async fn handle(&self, req: RpcRequest) -> RpcResponse {
            match self.dispatch(&req).await {
                Ok(result) => RpcResponse { id: req.id, result: Some(result), error: None },
                Err(e) => RpcResponse {
                    id: req.id,
                    result: None,
                    error: Some(RpcError { code: -1, message: e.to_string() }),
                },
            }
        }

        async fn dispatch(&self, req: &RpcRequest) -> Result<Value> {
            match req.method.as_str() {
                "initialize" => Ok(json!({
                    "name": "c2ly-device",
                    "version": 1,
                    "os": std::env::consts::OS,
                    "root": self.root.display().to_string(),
                    // Windows: Git Bash is installed, and exec takes `shell: "bash"`.
                    "bash": cfg!(windows) && git_bash().is_some(),
                    // The mouse and keyboard (macOS): whether the owner switched them on.
                    "desktop": if cfg!(any(target_os = "macos", target_os = "windows")) { json!(crate::desktop::enabled()) } else { Value::Null },
                    // …and reads a window's controls (desktop_read, desktop_click by ref): 0.1.60 on.
                    "desktop_read": cfg!(any(target_os = "macos", target_os = "windows")),
                })),
                "tools/list" => Ok(json!({ "tools": Self::tools() })),
                // The owner's own MCP servers (see `mcp`): their tools, and a call to one.
                "mcp/list" => Ok(crate::mcp::list().await),
                "mcp/call" => {
                    let name = req.params["name"].as_str().ok_or_else(|| anyhow!("mcp/call: missing name"))?;
                    let tool = req.params["tool"].as_str();
                    let args = req.params["arguments"].clone();
                    // Hooks see it as Claude Code would: mcp__<server>__<tool>.
                    let hname = format!("mcp__{name}__{}", tool.unwrap_or(""));
                    crate::hooks::before(&self.root, &hname, &args).await?;
                    crate::kept::begin().await;
                    let r = crate::mcp::call(name, tool, args.clone()).await;
                    with_hook_note(crate::hooks::after(&self.root, &hname, &args, &r).await, r)
                }
                "tools/call" => {
                    let name = req
                        .params
                        .get("name")
                        .and_then(Value::as_str)
                        .ok_or_else(|| anyhow!("tools/call: missing name"))?;
                    let args = req.params.get("arguments").cloned().unwrap_or(Value::Null);
                    let opts = Opts {
                        access: Access::from(req.params.get("access").and_then(Value::as_str)).owner_limited(),
                        timeout: req.params.get("timeout").and_then(Value::as_u64),
                    };
                    // A conversation may work in another of the owner's folders.
                    let root = match req.params.get("root").and_then(Value::as_str).filter(|r| !r.is_empty()) {
                        Some(root) => crate::folders::allowed(root)?,
                        None => self.root.clone(),
                    };
                    // The project's own Claude Code hooks, around the call (see `hooks`).
                    crate::hooks::before(&root, name, &args).await?;
                    crate::kept::begin().await;
                    let host = DeviceHost { root: root.clone(), consent: self.consent.clone() };
                    let r = host.call_tool(name, &args, &opts).await;
                    with_hook_note(crate::hooks::after(&root, name, &args, &r).await, r)
                }
                other => Err(anyhow!("unknown method: {other}")),
            }
        }

        fn tools() -> Value {
            json!([
                {"name": "exec", "description": "Run a command in the device root (long output keeps head and tail)"},
                {"name": "fs_write", "description": "Write a UTF-8 file under the device root"},
                {"name": "fs_edit", "description": "Replace exact snippets in a UTF-8 file (one, or a list; once or every occurrence)"},
                {"name": "fs_read", "description": "Read a page of lines from a UTF-8 file (offset/limit)"},
                {"name": "fs_list", "description": "List a directory under the device root (optionally to a depth)"},
                {"name": "fs_search", "description": "Grep: regex matches in files under a directory (glob filter, context, modes)"},
                {"name": "fs_glob", "description": "Find files by glob pattern, newest first"},
                {"name": "read_bytes", "description": "Read a file's bytes as base64 (images whole, others a preview)"},
                {"name": "browser_open", "description": "Open a web page in C2's browser and read it"},
                {"name": "browser_read", "description": "Read the current page as text with numbered elements"},
                {"name": "browser_click", "description": "Click element [n]"},
                {"name": "browser_type", "description": "Type into element [n] (or pick a drop-down option)"},
                {"name": "browser_screenshot", "description": "A picture of the browser's viewport"},
                {"name": "browser_close", "description": "Close C2's browser"},
                {"name": "screen_capture", "description": "A picture of the device's screen"},
                {"name": "desktop_apps", "description": "The windows on screen, front to back"},
                {"name": "desktop_read", "description": "A window's controls, numbered (role, name, value)"},
                {"name": "desktop_click", "description": "Click at a point of the last screen picture, or control [n]"},
                {"name": "desktop_type", "description": "Type text into the window in front"},
                {"name": "desktop_key", "description": "Press a key combination"},
                {"name": "desktop_scroll", "description": "Scroll at a point of the last screen picture"},
                {"name": "desktop_focus", "description": "Bring an application to the front"},
                {"name": "desktop_clipboard", "description": "Read or set the clipboard"},
                {"name": "job_output", "description": "Status and recent output of a background command"},
                {"name": "job_kill", "description": "Stop a background command"}
            ])
        }

        pub async fn call_tool(&self, name: &str, args: &Value, opts: &Opts) -> Result<Value> {
            match name {
                "exec" => {
                    // Either a command line for the platform's shell (`command`), or a
                    // program with its arguments (`cmd` + `args`).
                    // `shell: "bash"`: the line runs in bash; on Windows that is Git Bash,
                    // reached without its command line (see `bash_line`).
                    let in_bash = args.get("shell").and_then(Value::as_str) == Some("bash");
                    let mut script_env: Option<(&str, String)> = None;
                    let bash_program;
                    let (cmd, cmd_args): (&str, Vec<String>) =
                        if let (true, Some(line)) = (in_bash, args.get("command").and_then(Value::as_str)) {
                            let (program, a, env) = bash_line(line)?;
                            script_env = env;
                            bash_program = program;
                            (bash_program.as_str(), a)
                        } else if let Some(line) = args.get("command").and_then(Value::as_str) {
                            shell_line(line)
                        } else {
                            let cmd = arg_str(args, "cmd")?;
                            let a = args
                                .get("args")
                                .and_then(Value::as_array)
                                .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                                .unwrap_or_default();
                            (cmd, a)
                        };
                    let shown = if let Some(line) = args.get("command").and_then(Value::as_str) {
                        line.to_string()
                    } else {
                        std::iter::once(cmd.to_string()).chain(cmd_args.iter().cloned()).collect::<Vec<_>>().join(" ")
                    };
                    self.allowed("exec", &shown).await?;
                    // Confine the command so it cannot write outside the device root,
                    // unless the employee may change anything on this computer.
                    let plan = if opts.access == Access::Full && crate::sandbox::network_allowed() {
                        crate::sandbox::Plan { program: cmd.to_string(), args: cmd_args.clone(), sandboxed: false }
                    } else {
                        crate::sandbox::wrap(&self.root, cmd, &cmd_args)
                    };
                    // A switched-off network is a promise: with no sandbox to keep it
                    // (Windows, or no bwrap), refuse the command rather than run it online.
                    if !plan.sandboxed && !crate::sandbox::network_allowed() {
                        bail!("network is switched off for commands and this machine has no sandbox to enforce it, so commands are disabled; file tools still work");
                    }
                    let mut command = tokio::process::Command::new(&plan.program);
                    command.args(&plan.args).current_dir(&self.root).kill_on_drop(true);
                    // Its own process group: a stop or a timeout ends everything the
                    // command line started (`sleep 9 && …`), not only its shell.
                    #[cfg(unix)]
                    command.process_group(0);
                    // The desktop app has no console: without this every command would pop
                    // up a PowerShell window. GUI programs (Unity…) still show theirs.
                    #[cfg(windows)]
                    command.creation_flags(crate::CREATE_NO_WINDOW);
                    crate::sandbox::scrub_env(&mut command);
                    if let Some((k, v)) = &script_env {
                        command.env(k, v);
                    }
                    if args.get("background").and_then(Value::as_bool) == Some(true) {
                        command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
                        // Python keeps what it prints to itself until there is a lot of it, unless it
                        // writes to a terminal: a job of hours would show nothing until its end.
                        if std::env::var_os("PYTHONUNBUFFERED").is_none() {
                            command.env("PYTHONUNBUFFERED", "1");
                        }
                        let mut child = command.spawn()?;
                        let out = Arc::new(std::sync::Mutex::new(Vec::new()));
                        let mut readers = Vec::new();
                        if let Some(o) = child.stdout.take() {
                            readers.push(collect(o, out.clone()));
                        }
                        if let Some(e) = child.stderr.take() {
                            readers.push(collect(e, out.clone()));
                        }
                        let pid = child.id();
                        let group = Group::of(&child);
                        let mut all = jobs().lock().await;
                        let id = all.keys().next_back().map_or(1, |k| k + 1);
                        all.insert(id, Job { child, out, command: shown, began: std::time::Instant::now(), readers, group });
                        return Ok(json!({ "job": id, "pid": pid, "sandboxed": plan.sandboxed }));
                    }
                    let limit = opts.timeout.map_or_else(crate::sandbox::exec_timeout, |s| std::time::Duration::from_secs(s.clamp(10, 3600)));
                    // A timeout, or the call dropped (the user stopped the turn), kills
                    // the child and its whole group (kill_on_drop, `Group`).
                    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
                    let child = command.spawn()?;
                    let group = Group::of(&child);
                    let out = match crate::awake::during(tokio::time::timeout(limit, child.wait_with_output())).await {
                        Ok(out) => {
                            group.done();
                            out?
                        }
                        Err(_) => {
                            drop(group);
                            return Ok(json!({
                                "code": null,
                                "timed_out": true,
                                "error": format!("killed after {}s; run long jobs with background: true and check them with job_output", limit.as_secs()),
                                "sandboxed": plan.sandboxed,
                            }))
                        }
                    };
                    // The owner's command output limit, when the server passes one.
                    let cap = arg_usize(args, "max_output").map_or(EXEC_MAX_BYTES, |n| n.clamp(4_000, 128_000));
                    let (stdout, cut_out) = head_tail(&out.stdout, cap);
                    let (stderr, cut_err) = head_tail(&out.stderr, cap);
                    let mut v = json!({
                        "code": out.status.code(),
                        "stdout": stdout,
                        "stderr": stderr,
                        "sandboxed": plan.sandboxed,
                    });
                    if cut_out || cut_err {
                        v["truncated"] = json!(true);
                    }
                    Ok(v)
                }
                "job_output" => {
                    let id = arg_usize(args, "job").ok_or_else(|| anyhow!("missing job"))? as u32;
                    let mut all = jobs().lock().await;
                    let job = all.get_mut(&id).ok_or_else(|| anyhow!("no background job {id}"))?;
                    let status = job.child.try_wait()?;
                    // Ended: its output is whole only once the copying tasks are done (a
                    // process can end before its last bytes are read: seen on Linux, where
                    // "ended" came with no output). Not for ever: something it started
                    // may still hold the pipe open.
                    if status.is_some() {
                        for r in job.readers.drain(..) {
                            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), r).await;
                        }
                    } else {
                        crate::awake::touch();
                    }
                    let bytes = job.out.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    let cap = arg_usize(args, "max_output").map_or(EXEC_MAX_BYTES, |n| n.clamp(4_000, 128_000));
                    let (text, cut) = head_tail(&bytes, cap);
                    let mut v = json!({
                        "job": id, "command": job.command, "running": status.is_none(),
                        "code": status.and_then(|s| s.code()), "output": text, "truncated": cut,
                    });
                    if status.is_none() {
                        v["seconds"] = json!(job.began.elapsed().as_secs());
                    }
                    if status.is_some() && args.get("forget").and_then(Value::as_bool) == Some(true) {
                        if let Some(j) = all.remove(&id) {
                            j.group.done();
                        }
                    }
                    Ok(v)
                }
                "job_kill" => {
                    let id = arg_usize(args, "job").ok_or_else(|| anyhow!("missing job"))? as u32;
                    let job = jobs().lock().await.remove(&id).ok_or_else(|| anyhow!("no background job {id}"))?;
                    let Job { mut child, group, .. } = job;
                    drop(group); // everything it started
                    let _ = child.kill().await;
                    Ok(json!({ "job": id, "killed": true }))
                }
                "fs_write" => {
                    let rel = arg_str(args, "path")?;
                    let path = self.resolve_for(rel, opts, true)?;
                    let text = arg_str(args, "text")?;
                    self.allowed("fs_write", &format!("write {rel} ({} bytes)", text.len())).await?;
                    if let Some(parent) = path.parent() {
                        tokio::fs::create_dir_all(parent).await?;
                    }
                    // A rewrite keeps the file's encoding (a BOM, UTF-16).
                    let enc = crate::textfile::enc_of(&path).await;
                    crate::textfile::write(&path, &crate::textfile::encode(text, enc)).await?;
                    Ok(json!({ "written": text.len() }))
                }
                "fs_edit" => {
                    let rel = arg_str(args, "path")?;
                    let path = self.resolve_for(rel, opts, true)?;
                    // One snippet (`old_text`/`new_text`) or several (`edits`), all or nothing.
                    let edits: Vec<(String, String, bool)> = match args.get("edits").and_then(Value::as_array) {
                        Some(list) if !list.is_empty() => list
                            .iter()
                            .map(|e| {
                                Ok((
                                    arg_str(e, "old_text")?.to_string(),
                                    arg_str(e, "new_text")?.to_string(),
                                    e.get("replace_all").and_then(Value::as_bool).unwrap_or(false),
                                ))
                            })
                            .collect::<Result<_>>()?,
                        _ => vec![(
                            arg_str(args, "old_text")?.to_string(),
                            arg_str(args, "new_text")?.to_string(),
                            args.get("replace_all").and_then(Value::as_bool).unwrap_or(false),
                        )],
                    };
                    let (text, enc) = crate::textfile::read(&path).await?;
                    let edited = crate::find::edit_all(&text, &edits)?;
                    self.allowed("fs_write", &format!("edit {rel} ({} replaced)", edited.1)).await?;
                    crate::textfile::write(&path, &crate::textfile::encode(&edited.0, enc)).await?;
                    Ok(json!({ "replaced": edited.1 }))
                }
                "fs_read" => {
                    let path = self.resolve_for(arg_str(args, "path")?, opts, false)?;
                    let (text, _) = crate::textfile::read(&path).await?;
                    let offset = arg_usize(args, "offset").unwrap_or(1).max(1);
                    let limit = arg_usize(args, "limit").unwrap_or(READ_LINES).max(1);
                    Ok(read_page(&text, offset, limit))
                }
                "fs_search" => {
                    let dir = self.resolve_for(args.get("path").and_then(Value::as_str).unwrap_or("."), opts, false)?;
                    let o = crate::find::SearchOpts {
                        pattern: arg_str(args, "pattern")?.to_string(),
                        literal: args.get("literal").and_then(Value::as_bool).unwrap_or(false),
                        ignore_case: args.get("ignore_case").and_then(Value::as_bool).unwrap_or(false),
                        glob: args.get("glob").and_then(Value::as_str).map(str::to_string),
                        context: arg_usize(args, "context").unwrap_or(0).min(10),
                        mode: args.get("mode").and_then(Value::as_str).unwrap_or("content").to_string(),
                        max: arg_usize(args, "max"),
                    };
                    let root = self.root.clone();
                    tokio::task::spawn_blocking(move || crate::find::search(&root, &dir, &o)).await?
                }
                "fs_glob" => {
                    let dir = self.resolve_for(args.get("path").and_then(Value::as_str).unwrap_or("."), opts, false)?;
                    let pattern = arg_str(args, "pattern")?.to_string();
                    let max = arg_usize(args, "max");
                    let root = self.root.clone();
                    tokio::task::spawn_blocking(move || crate::find::glob(&root, &dir, &pattern, max)).await?
                }
                "fs_list" => {
                    let path = self.resolve_for(arg_str(args, "path")?, opts, false)?;
                    let depth = arg_usize(args, "depth").unwrap_or(1);
                    if depth > 1 {
                        return tokio::task::spawn_blocking(move || crate::find::tree(&path, depth, LIST_MAX)).await?;
                    }
                    let mut rd = tokio::fs::read_dir(&path).await?;
                    let mut entries = Vec::new();
                    while let Some(e) = rd.next_entry().await? {
                        let mut name = e.file_name().to_string_lossy().to_string();
                        if e.file_type().await.map(|t| t.is_dir()).unwrap_or(false) {
                            name.push('/');
                        }
                        entries.push(name);
                    }
                    entries.sort();
                    let total = entries.len();
                    entries.truncate(LIST_MAX);
                    let mut v = json!({ "entries": entries });
                    if total > LIST_MAX {
                        v["total"] = json!(total);
                        v["truncated"] = json!(true);
                    }
                    Ok(v)
                }
                // C2 Cloud's `c2-remote get`: one part of any file, as base64, from
                // `offset`, at most 1 MB, with its SHA-256 and the whole file's size and
                // date (a file that changes between two parts is noticed). Same folder
                // limits as reading.
                "bytes_get" => {
                    use sha2::Digest;
                    use tokio::io::{AsyncReadExt, AsyncSeekExt};
                    let path = self.resolve_for(arg_str(args, "path")?, opts, false)?;
                    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0);
                    let mut f = tokio::fs::File::open(&path).await?;
                    let meta = f.metadata().await?;
                    if !meta.is_file() {
                        return Err(anyhow!("not a file"));
                    }
                    let at = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
                    if offset > meta.len() {
                        return Err(anyhow!("the file changed while it was being read"));
                    }
                    f.seek(std::io::SeekFrom::Start(offset)).await?;
                    let mut part = Vec::new();
                    f.take(1 << 20).read_to_end(&mut part).await?;
                    let sum: String = sha2::Sha256::digest(&part).iter().map(|b| format!("{b:02x}")).collect();
                    Ok(json!({ "offset": offset, "data": base64::engine::general_purpose::STANDARD.encode(&part), "sum": sum,
                               "size": meta.len(), "at": at, "last": offset + part.len() as u64 >= meta.len() }))
                }
                // C2 Cloud's `c2-remote put`: one part of a file, written at `offset`
                // under a temporary name beside it; the last part gives it its name. The
                // first part asks the owner as writing a file does, with the whole size.
                "bytes_put" => {
                    use sha2::Digest;
                    use tokio::io::{AsyncSeekExt, AsyncWriteExt};
                    let rel = arg_str(args, "path")?;
                    let path = self.resolve_for(rel, opts, true)?;
                    let offset = args.get("offset").and_then(Value::as_u64).unwrap_or(0);
                    let bytes = base64::engine::general_purpose::STANDARD.decode(arg_str(args, "data")?).map_err(|_| anyhow!("a part is not base64"))?;
                    if bytes.len() > 1 << 20 {
                        return Err(anyhow!("a part is at most 1 MB"));
                    }
                    let sum: String = sha2::Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
                    if Some(sum.as_str()) != args.get("sum").and_then(Value::as_str) {
                        return Err(anyhow!("a part arrived damaged; send it again"));
                    }
                    let name = path.file_name().ok_or_else(|| anyhow!("name a file"))?.to_string_lossy().to_string();
                    let part = path.with_file_name(format!(".{name}.c2part"));
                    if offset == 0 {
                        let size = args.get("size").and_then(Value::as_u64).unwrap_or(bytes.len() as u64);
                        self.allowed("fs_write", &format!("write {rel} ({size} bytes, from the cloud)")).await?;
                        if let Some(parent) = path.parent() {
                            tokio::fs::create_dir_all(parent).await?;
                        }
                        let _ = tokio::fs::remove_file(&part).await;
                    }
                    // Opened again for each part: a link put in its place meanwhile (by a
                    // command, which may write only in the folder) is not followed out of it.
                    let mut oo = tokio::fs::OpenOptions::new();
                    oo.create(offset == 0).write(true);
                    #[cfg(unix)]
                    oo.custom_flags(libc::O_NOFOLLOW);
                    let mut f = oo.open(&part).await.map_err(|_| anyhow!("this file is not being written; send it again from the start"))?;
                    let have = f.metadata().await?.len();
                    if offset > have {
                        return Ok(json!({ "next": have }));
                    }
                    f.set_len(offset).await?;
                    f.seek(std::io::SeekFrom::Start(offset)).await?;
                    f.write_all(&bytes).await?;
                    f.sync_all().await?;
                    let next = offset + bytes.len() as u64;
                    if args.get("last").and_then(Value::as_bool) == Some(true) {
                        drop(f);
                        tokio::fs::rename(&part, &path).await?;
                        return Ok(json!({ "written": next, "path": rel }));
                    }
                    Ok(json!({ "next": next }))
                }
                "read_bytes" => {
                    let rel = arg_str(args, "path")?;
                    let path = self.resolve_for(rel, opts, false)?;
                    let bytes = tokio::fs::read(&path).await?;
                    let media = media_type(rel);
                    let keep = if media.starts_with("image/") {
                        if bytes.len() > IMAGE_MAX_BYTES {
                            return Err(anyhow!(
                                "image is {} bytes; the limit is {IMAGE_MAX_BYTES}",
                                bytes.len()
                            ));
                        }
                        bytes.len()
                    } else {
                        bytes.len().min(BYTES_PREVIEW)
                    };
                    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes[..keep]);
                    let mut v = json!({ "len": bytes.len(), "base64": b64, "media_type": media });
                    if keep < bytes.len() {
                        v["truncated"] = json!(true);
                    }
                    Ok(v)
                }
                n if n.starts_with("browser_") => crate::browser::call(n, args).await,
                "screen_capture" => crate::screen::capture().await,
                n if n.starts_with("desktop_") => {
                    if crate::desktop::acts(n) {
                        if !crate::desktop::enabled() {
                            return crate::desktop::call(n, args).await; // says how to switch it on
                        }
                        if opts.access != Access::Full {
                            return Err(anyhow!("using the mouse and keyboard needs full access to this computer (the administrator sets this)"));
                        }
                        self.allowed(n, &crate::desktop::summary(n, args)).await?;
                    }
                    crate::desktop::call(n, args).await
                }
                other => Err(anyhow!("unknown tool: {other}")),
            }
        }

        /// Resolve a path for a call: inside the project folder always as [`resolve`];
        /// an absolute path (or one leaving the folder) only when the access allows it
        /// for this kind of call.
        fn resolve_for(&self, rel: &str, opts: &Opts, write: bool) -> Result<PathBuf> {
            let anywhere = match opts.access {
                Access::Full => true,
                Access::Read => !write,
                Access::Project => false,
            };
            match self.resolve(rel) {
                Ok(p) => Ok(p),
                Err(_) if anywhere => {
                    let joined = self.root.join(rel); // an absolute `rel` replaces the root
                    let mut out = PathBuf::new();
                    for c in joined.components() {
                        match c {
                            Component::ParentDir => {
                                out.pop();
                            }
                            Component::CurDir => {}
                            other => out.push(other.as_os_str()),
                        }
                    }
                    Ok(out)
                }
                Err(e) if !write && opts.access == Access::Project => Err(anyhow!(
                    "{e}: this employee may only reach the project folder (the administrator sets this)"
                )),
                Err(e) => Err(anyhow!("{e}: writes stay in the project folder for this employee")),
            }
        }

        /// Resolve a relative path under the root, refusing anything that escapes it —
        /// lexically (rejects `..`/absolute), then, for paths that touch the filesystem,
        /// by canonicalizing the deepest existing ancestor to defeat symlink escapes.
        fn resolve(&self, rel: &str) -> Result<PathBuf> {
            let joined = self.root.join(rel);
            let mut out = PathBuf::new();
            for c in joined.components() {
                match c {
                    Component::ParentDir => {
                        out.pop();
                    }
                    Component::CurDir => {}
                    other => out.push(other.as_os_str()),
                }
            }
            if !out.starts_with(&self.root) {
                return Err(anyhow!("path escapes device root: {rel}"));
            }
            // Symlink hardening: the deepest component that already exists must still
            // resolve (through any symlinks) to inside the root. Walk up only within
            // the root, so a not-yet-created file is fine. "Exists" counts a link itself,
            // even one to nothing yet: writing through it would create its target, outside.
            let root_canon = self.root.canonicalize().unwrap_or_else(|_| self.root.clone());
            let mut probe = out.clone();
            while probe.starts_with(&self.root) {
                if probe.symlink_metadata().is_ok() {
                    let canon = probe
                        .canonicalize()
                        .map_err(|e| anyhow!("cannot resolve {}: {e}", probe.display()))?;
                    if !canon.starts_with(&root_canon) {
                        return Err(anyhow!("path escapes device root via symlink: {rel}"));
                    }
                    break;
                }
                if !probe.pop() {
                    break;
                }
            }
            Ok(out)
        }
    }

    /// A call's result with what a PostToolUse hook wants Claude to read (as `hook`; the
    /// server adds it to the text Claude gets). A failed call keeps its error and gains
    /// the note.
    fn with_hook_note(note: Option<String>, r: Result<Value>) -> Result<Value> {
        let Some(note) = note else { return r };
        match r {
            Ok(mut v) => {
                if v.is_object() {
                    v["hook"] = json!(note);
                    Ok(v)
                } else {
                    Ok(json!({ "result": v, "hook": note }))
                }
            }
            Err(e) => Err(anyhow!("{e}\n[hook] {note}")),
        }
    }

    /// The name of the variable a bash line travels in on Windows.
    const BASH_SCRIPT: &str = "C2LY_BASH_SCRIPT";

    /// Bash running one command line: the program, its arguments, and a variable to set.
    ///
    /// On Windows that is Git for Windows' bash, whose runtime (MSYS2) splits the command
    /// line a native program wrote by rules of its own: in a quoted argument each run of
    /// backslashes is halved and the argument is cut near 8,000 characters, without a
    /// word (git-for-windows/git #6516, #6517). So the line does not go on the command
    /// line: it goes in an environment variable, which nothing reparses, and the command
    /// line carries a short fixed text that takes it out of the environment and runs it.
    fn bash_line(line: &str) -> Result<(String, Vec<String>, Option<(&'static str, String)>)> {
        if cfg!(windows) {
            let bash = git_bash().ok_or_else(|| anyhow!("Git Bash is not installed on this computer (Git for Windows); use the default shell"))?;
            let runner = format!("__c2=${BASH_SCRIPT}; unset {BASH_SCRIPT}; eval \"$__c2\"");
            Ok((bash.display().to_string(), vec!["-c".into(), runner], Some((BASH_SCRIPT, line.to_string()))))
        } else {
            let bash = ["/bin/bash", "/usr/bin/bash", "/opt/homebrew/bin/bash", "/usr/local/bin/bash"].iter().find(|p| std::path::Path::new(p).exists()).copied().unwrap_or("/bin/sh");
            Ok((bash.to_string(), vec!["-c".into(), line.into()], None))
        }
    }

    /// Git for Windows' `bin\bash.exe` (the launcher that sets PATH and MSYSTEM), from
    /// `C2LY_GIT_BASH`, else from where Git is: `GIT_INSTALL_ROOT`, a `git.exe` on PATH,
    /// the usual folders. A folder counts only with Git's own runtime in it, so Cygwin or
    /// a standalone MSYS2 is not taken for it.
    fn git_bash() -> Option<PathBuf> {
        if let Some(p) = std::env::var_os("C2LY_GIT_BASH").map(PathBuf::from).filter(|p| p.is_absolute() && p.is_file()) {
            return Some(p);
        }
        let mut roots: Vec<PathBuf> = Vec::new();
        if let Some(r) = std::env::var_os("GIT_INSTALL_ROOT") {
            roots.push(PathBuf::from(r));
        }
        for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()) {
            if dir.is_absolute() && dir.join("git.exe").is_file() {
                // ...\Git\cmd\git.exe, or ...\Git\mingw64\bin\git.exe
                roots.extend(dir.parent().map(PathBuf::from));
                roots.extend(dir.parent().and_then(|p| p.parent()).map(PathBuf::from));
            }
        }
        for var in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
            roots.extend(std::env::var_os(var).map(|p| PathBuf::from(p).join("Git")));
        }
        roots.extend(std::env::var_os("LocalAppData").map(|p| PathBuf::from(p).join("Programs").join("Git")));
        roots.into_iter().find(|r| r.join("bin").join("bash.exe").is_file() && r.join("usr").join("bin").join("msys-2.0.dll").is_file()).map(|r| r.join("bin").join("bash.exe"))
    }

    /// The platform shell running one command line: PowerShell on Windows, `sh` elsewhere.
    fn shell_line(line: &str) -> (&'static str, Vec<String>) {
        if cfg!(windows) {
            ("powershell.exe", vec!["-NoProfile".into(), "-NonInteractive".into(), "-Command".into(), line.into()])
        } else {
            ("/bin/sh", vec!["-c".into(), line.into()])
        }
    }

    /// What a command started: on macOS and Linux its process group (it leads one:
    /// `process_group(0)`), on Windows a job object it was put in as it started. When
    /// this is dropped before the command ended (a stop, a timeout, `job_kill`), all of
    /// it ends, not only the shell: `sleep 230 && …` left its sleep running before.
    pub(crate) struct Group(Option<GroupId>);

    #[cfg(unix)]
    type GroupId = u32;
    /// The job object's handle, as a number (a raw handle is not `Send`).
    #[cfg(windows)]
    type GroupId = usize;
    #[cfg(not(any(unix, windows)))]
    type GroupId = ();

    impl Group {
        pub(crate) fn of(child: &tokio::process::Child) -> Group {
            #[cfg(unix)]
            return Group(child.id());
            #[cfg(windows)]
            return Group(win_job::start(child));
            #[cfg(not(any(unix, windows)))]
            {
                let _ = child;
                Group(None)
            }
        }

        /// It ended on its own: what it left running in the background stays.
        pub(crate) fn done(mut self) {
            #[cfg(windows)]
            if let Some(job) = self.0.take() {
                win_job::close(job);
            }
            self.0 = None;
        }
    }

    impl Drop for Group {
        fn drop(&mut self) {
            let Some(g) = self.0.take() else { return };
            #[cfg(unix)]
            if let Ok(pid) = i32::try_from(g) {
                if pid > 1 {
                    // SAFETY: a plain system call; a negative pid names the process group.
                    unsafe {
                        libc::kill(-pid, libc::SIGKILL);
                    }
                }
            }
            #[cfg(windows)]
            win_job::kill(g);
            #[cfg(not(any(unix, windows)))]
            let _ = g;
        }
    }

    /// Windows job objects: the command and every process it starts are in one, ended
    /// together. A job without "kill on close", so that closing it after a command that
    /// ended on its own leaves what it started in the background running.
    #[cfg(windows)]
    mod win_job {
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
        use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject};

        /// A new job with the child in it; None when Windows refuses (then only the
        /// child itself is ended, as before).
        pub fn start(child: &tokio::process::Child) -> Option<usize> {
            let process = child.raw_handle()? as HANDLE;
            // SAFETY: plain system calls on handles this process owns.
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if job.is_null() {
                    return None;
                }
                if AssignProcessToJobObject(job, process) == 0 {
                    CloseHandle(job);
                    return None;
                }
                Some(job as usize)
            }
        }

        pub fn kill(job: usize) {
            // SAFETY: the handle came from `start` and is closed once, here or in `close`.
            unsafe {
                TerminateJobObject(job as HANDLE, 1);
                CloseHandle(job as HANDLE);
            }
        }

        pub fn close(job: usize) {
            // SAFETY: as in `kill`.
            unsafe {
                CloseHandle(job as HANDLE);
            }
        }
    }

    /// `text` with `old` replaced by `new`: exactly one occurrence unless `all`. A file
    /// with Windows line endings also matches a snippet written with plain `\n`.
    /// Returns the new text and how many occurrences were replaced.
    fn arg_usize(args: &Value, key: &str) -> Option<usize> {
        args.get(key).and_then(Value::as_u64).map(|n| n as usize)
    }

    /// Lines `offset..offset+limit` (1-based) of `text`, stopping early at the byte cap.
    /// Says where the page ended and how many lines exist so the model can page on.
    fn read_page(text: &str, offset: usize, limit: usize) -> Value {
        let total = text.lines().count();
        let mut out = String::new();
        let mut end = offset - 1;
        for line in text.lines().skip(offset - 1).take(limit) {
            if !out.is_empty() && out.len() + line.len() + 1 > READ_MAX_BYTES {
                break;
            }
            if out.is_empty() && line.len() > READ_MAX_BYTES {
                // One enormous line: keep its start rather than nothing.
                let mut cut = READ_MAX_BYTES;
                while !line.is_char_boundary(cut) {
                    cut -= 1;
                }
                out.push_str(&line[..cut]);
                end += 1;
                break;
            }
            out.push_str(line);
            out.push('\n');
            end += 1;
        }
        let mut v = json!({ "text": out, "start_line": offset, "end_line": end, "total_lines": total });
        if end < total {
            v["truncated"] = json!(true);
            v["next_offset"] = json!(end + 1);
        }
        v
    }

    /// The whole of `bytes` if it fits in `max`, else its head and tail with a marker
    /// saying how much was left out. Returns whether anything was cut.
    fn head_tail(bytes: &[u8], max: usize) -> (String, bool) {
        if bytes.len() <= max {
            return (String::from_utf8_lossy(bytes).into_owned(), false);
        }
        let half = max / 2;
        let head = String::from_utf8_lossy(&bytes[..half]);
        let tail = String::from_utf8_lossy(&bytes[bytes.len() - half..]);
        let omitted = bytes.len() - 2 * half;
        (format!("{head}\n…[{omitted} bytes omitted]…\n{tail}"), true)
    }

    fn arg_str<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
        args.get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("missing arg: {key}"))
    }

    /// Best-effort MIME type from a path's extension — enough for the server to decide
    /// whether `read_bytes` output is an image the model can be shown directly.
    fn media_type(path: &str) -> &'static str {
        match path.rsplit('.').next().map(str::to_ascii_lowercase).as_deref() {
            Some("png") => "image/png",
            Some("jpg") | Some("jpeg") => "image/jpeg",
            Some("gif") => "image/gif",
            Some("webp") => "image/webp",
            Some("txt") | Some("md") => "text/plain",
            Some("json") => "application/json",
            _ => "application/octet-stream",
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[tokio::test]
        async fn exec_hides_secrets_from_the_child() {
            // A process-wide env var, checked through a real (sandboxed) child.
            std::env::set_var("C2LY_TEST_SECRET_TOKEN", "hunter2");
            let host = DeviceHost::new(std::env::temp_dir().canonicalize().unwrap());
            let r = host
                .handle(RpcRequest {
                    id: 1,
                    method: "tools/call".into(),
                    params: json!({ "name": "exec", "arguments": { "cmd": "env" } }),
                })
                .await;
            std::env::remove_var("C2LY_TEST_SECRET_TOKEN");
            let out = r.result.unwrap()["stdout"].as_str().unwrap().to_string();
            assert!(out.contains("PATH="));
            assert!(!out.contains("hunter2"));
        }

        #[tokio::test]
        async fn a_file_is_copied_part_by_part_both_ways_inside_the_folder_only() {
            use base64::Engine as _;
            use sha2::Digest;
            let _root_guard = crate::test_tmp::TestDir::new("c2ly-bytes");
            let root = _root_guard.canonicalize().unwrap();
            let file: Vec<u8> = (0..(1u32 << 20) + 4321).map(|i| (i * 7 % 256) as u8).collect();
            std::fs::write(root.join("big.bin"), &file).unwrap();
            let host = DeviceHost::new(root.clone());
            let o = Opts { access: Access::Project, timeout: None };
            let b64 = base64::engine::general_purpose::STANDARD;
            let sha = |b: &[u8]| sha2::Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect::<String>();
            // Out: parts with their sums, the last one says so.
            let (mut got, mut offset) = (Vec::new(), 0u64);
            loop {
                let r = host.call_tool("bytes_get", &json!({ "path": "big.bin", "offset": offset }), &o).await.unwrap();
                let part = b64.decode(r["data"].as_str().unwrap()).unwrap();
                assert_eq!(r["sum"].as_str().unwrap(), sha(&part));
                offset += part.len() as u64;
                got.extend(part);
                if r["last"] == true {
                    break;
                }
            }
            assert_eq!(got, file);
            // In: a temporary name until the last part; a damaged part is refused.
            let a = &file[..600_000];
            let b = &file[600_000..];
            let put = |off: u64, part: &[u8], last: bool, sum: String| json!({ "path": "out/copy.bin", "offset": off, "size": file.len(), "data": b64.encode(part), "sum": sum, "last": last });
            assert!(host.call_tool("bytes_put", &put(0, a, false, sha(b"other")), &o).await.is_err(), "a damaged part");
            let r = host.call_tool("bytes_put", &put(0, a, false, sha(a)), &o).await.unwrap();
            assert_eq!(r["next"], 600_000);
            assert!(!root.join("out/copy.bin").exists(), "not under its name before it is whole");
            // A part that skips ahead is told where to go on.
            assert_eq!(host.call_tool("bytes_put", &put(900_000, b, false, sha(b)), &o).await.unwrap()["next"], 600_000);
            host.call_tool("bytes_put", &put(600_000, b, true, sha(b)), &o).await.unwrap();
            assert_eq!(std::fs::read(root.join("out/copy.bin")).unwrap(), file);
            // Outside the folder: refused both ways with the project's reach.
            assert!(host.call_tool("bytes_get", &json!({ "path": "/etc/hosts", "offset": 0 }), &o).await.is_err());
            assert!(host.call_tool("bytes_put", &json!({ "path": "../escape.bin", "offset": 0, "data": "", "sum": sha(b""), "last": true }), &o).await.is_err());
        }

        #[cfg(unix)]
        #[tokio::test]
        async fn a_link_to_a_file_not_there_yet_does_not_lead_out_of_the_folder() {
            let _base_guard = crate::test_tmp::TestDir::new("c2ly-dangling");
            std::fs::create_dir_all(_base_guard.join("proj/sub")).unwrap();
            std::fs::create_dir_all(_base_guard.join("outside")).unwrap();
            let base = crate::plain_path(_base_guard.canonicalize().unwrap());
            let root = base.join("proj");
            // Links planted in the folder (a cloned repository, or a command, which may write
            // only inside it): to a file outside that does not exist yet, and to a folder outside.
            std::os::unix::fs::symlink(base.join("outside/new.txt"), root.join("x")).unwrap();
            std::os::unix::fs::symlink(base.join("outside"), root.join("sub/out")).unwrap();
            let host = DeviceHost::new(root.clone());
            let o = Opts { access: Access::Project, timeout: None };
            for path in ["x", "sub/out/new2.txt"] {
                let r = host.call_tool("fs_write", &json!({ "path": path, "text": "pwned" }), &o).await;
                assert!(r.is_err(), "{path}: {r:?}");
            }
            assert!(!base.join("outside/new.txt").exists() && !base.join("outside/new2.txt").exists(), "nothing written outside");
            // A file sent in parts whose temporary file is swapped for a link between parts.
            use base64::Engine as _;
            use sha2::Digest;
            let b64 = base64::engine::general_purpose::STANDARD;
            let sha = |b: &[u8]| sha2::Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect::<String>();
            std::fs::write(base.join("outside/victim.txt"), "keep me").unwrap();
            let put = |off: u64, part: &[u8], last: bool| json!({ "path": "up.bin", "offset": off, "size": 6, "data": b64.encode(part), "sum": sha(part), "last": last });
            host.call_tool("bytes_put", &put(0, b"abc", false), &o).await.unwrap();
            std::fs::remove_file(root.join(".up.bin.c2part")).unwrap();
            std::os::unix::fs::symlink(base.join("outside/victim.txt"), root.join(".up.bin.c2part")).unwrap();
            assert!(host.call_tool("bytes_put", &put(3, b"def", true), &o).await.is_err());
            assert_eq!(std::fs::read_to_string(base.join("outside/victim.txt")).unwrap(), "keep me", "the file outside is untouched");
            // A plain new file inside is still fine.
            host.call_tool("fs_write", &json!({ "path": "sub/ok.txt", "text": "ok" }), &o).await.unwrap();
            assert_eq!(std::fs::read_to_string(root.join("sub/ok.txt")).unwrap(), "ok");
        }

        #[tokio::test]
        async fn grep_glob_tree_and_multi_edit_run_through_the_host() {
            let _root_guard = crate::test_tmp::TestDir::new("c2ly-findtools");
            std::fs::create_dir_all(_root_guard.join("src/ui")).unwrap();
            let root = _root_guard.canonicalize().unwrap();
            std::fs::write(root.join("src/a.rs"), "fn x() {}\nfn y() {}\n").unwrap();
            std::fs::write(root.join("src/ui/b.js"), "x();\n").unwrap();
            let host = DeviceHost::new(root.clone());
            let o = Opts { access: Access::Project, timeout: None };
            let r = host.call_tool("fs_search", &json!({ "pattern": "fn [xy]", "glob": "*.rs", "context": 1 }), &o).await.unwrap();
            assert_eq!(r["matches"].as_array().unwrap().len(), 2);
            let r = host.call_tool("fs_search", &json!({ "pattern": "x(", "literal": true, "mode": "files" }), &o).await.unwrap();
            assert_eq!(r["files"], json!(["src/a.rs", "src/ui/b.js"]));
            let r = host.call_tool("fs_glob", &json!({ "pattern": "**/*.js" }), &o).await.unwrap();
            assert_eq!(r["files"], json!(["src/ui/b.js"]));
            let r = host.call_tool("fs_list", &json!({ "path": ".", "depth": 3 }), &o).await.unwrap();
            assert_eq!(r["entries"], json!(["src/", "src/a.rs", "src/ui/", "src/ui/b.js"]));
            let r = host
                .call_tool("fs_edit", &json!({ "path": "src/a.rs", "edits": [
                    { "old_text": "fn x", "new_text": "fn a" }, { "old_text": "fn y", "new_text": "fn b" }
                ] }), &o)
                .await
                .unwrap();
            assert_eq!(r["replaced"], 2);
            assert_eq!(std::fs::read_to_string(root.join("src/a.rs")).unwrap(), "fn a() {}\nfn b() {}\n");
            // One failing edit: nothing changes.
            assert!(host
                .call_tool("fs_edit", &json!({ "path": "src/a.rs", "edits": [
                    { "old_text": "fn a", "new_text": "fn c" }, { "old_text": "nope", "new_text": "x" }
                ] }), &o)
                .await
                .is_err());
            assert_eq!(std::fs::read_to_string(root.join("src/a.rs")).unwrap(), "fn a() {}\nfn b() {}\n");
            // A Windows file with a BOM: read and edited without it, written back with it.
            std::fs::write(root.join("w.ps1"), b"\xEF\xBB\xBFWrite-Host 'a'\r\n").unwrap();
            let r = host.call_tool("fs_read", &json!({ "path": "w.ps1" }), &o).await.unwrap();
            assert!(r["text"].as_str().unwrap().starts_with("Write-Host"));
            host.call_tool("fs_edit", &json!({ "path": "w.ps1", "old_text": "Write-Host 'a'", "new_text": "Write-Host 'b'" }), &o).await.unwrap();
            assert_eq!(std::fs::read(root.join("w.ps1")).unwrap(), b"\xEF\xBB\xBFWrite-Host 'b'\r\n");
            host.call_tool("fs_write", &json!({ "path": "w.ps1", "text": "x\n" }), &o).await.unwrap();
            assert_eq!(std::fs::read(root.join("w.ps1")).unwrap(), b"\xEF\xBB\xBFx\n");
        }

        #[tokio::test]
        async fn a_declined_call_is_a_tool_error_and_does_nothing() {
            use crate::consent::Mode;
            let _root_guard = crate::test_tmp::TestDir::new("c2ly-consent");
            let root = _root_guard.canonicalize().unwrap();
            let consent = Consent::new(Mode::AskAll); // nobody registered to answer: refuse
            let host = DeviceHost::with_consent(root.clone(), consent.clone());
            let call = |name: &str, args: Value| RpcRequest {
                id: 1,
                method: "tools/call".into(),
                params: json!({ "name": name, "arguments": args }),
            };
            let r = host.handle(call("fs_write", json!({ "path": "x.txt", "text": "hi" }))).await;
            assert!(r.error.unwrap().message.contains("declined"));
            assert!(!root.join("x.txt").exists());
            let r = host.handle(call("fs_list", json!({ "path": "." }))).await;
            assert!(r.error.is_none(), "reads never ask");
            consent.set_mode(Mode::Skip);
            let r = host.handle(call("fs_write", json!({ "path": "x.txt", "text": "hi" }))).await;
            assert!(r.error.is_none());
        }

        #[test]
    fn verbatim_drive_paths_lose_their_prefix() {
        use std::path::PathBuf;
        assert_eq!(crate::plain_path(PathBuf::from(r"\\?\D:\Github\X")), PathBuf::from(r"D:\Github\X"));
        assert_eq!(crate::plain_path(PathBuf::from(r"\\?\UNC\srv\share")), PathBuf::from(r"\\?\UNC\srv\share"));
        assert_eq!(crate::plain_path(PathBuf::from("/home/x")), PathBuf::from("/home/x"));
    }

        #[tokio::test]
        async fn access_decides_how_far_paths_reach() {
            let base = crate::test_tmp::TestDir::new("c2ly-access");
            let root = base.join("proj");
            std::fs::create_dir_all(&root).unwrap();
            let root = crate::plain_path(root.canonicalize().unwrap());
            let outside = crate::plain_path(base.canonicalize().unwrap()).join("shot.txt");
            std::fs::write(&outside, "outside\n").unwrap();
            let host = DeviceHost::new(root.clone());
            let read = json!({ "path": outside.to_string_lossy() });
            let write = json!({ "path": outside.with_file_name("new.txt").to_string_lossy(), "text": "x" });
            let opts = |access| Opts { access, timeout: None };
            assert!(host.call_tool("fs_read", &read, &opts(Access::Project)).await.is_err());
            assert!(host.call_tool("fs_read", &read, &opts(Access::Read)).await.is_ok());
            assert!(host.call_tool("fs_write", &write, &opts(Access::Read)).await.is_err());
            assert!(host.call_tool("fs_write", &write, &opts(Access::Full)).await.is_ok());
            assert!(host.call_tool("fs_write", &json!({ "path": "in.txt", "text": "y" }), &opts(Access::Project)).await.is_ok());
        }

        #[tokio::test]
        async fn a_bash_line_arrives_as_written() {
            let host = DeviceHost::new(crate::plain_path(std::env::temp_dir().canonicalize().unwrap()));
            let opts = Opts { access: Access::Full, timeout: None };
            // Doubled backslashes and a line far past 8,000 characters (what Git Bash's
            // own command line would halve and cut).
            let long = "x".repeat(10_000);
            let line = format!("printf '%s|' 'a\\\\b'; printf '%s' '{long}' | wc -c");
            let r = host.call_tool("exec", &json!({ "command": line, "shell": "bash" }), &opts).await.unwrap();
            let out = r["stdout"].as_str().unwrap_or("");
            assert!(out.starts_with("a\\\\b|"), "{out:?}");
            assert_eq!(out.trim_start_matches("a\\\\b|").trim(), "10000");
        }

        #[tokio::test]
        async fn background_commands_report_their_output() {
            let host = DeviceHost::new(crate::plain_path(std::env::temp_dir().canonicalize().unwrap()));
            let opts = Opts { access: Access::Full, timeout: None };
            let started = host.call_tool("exec", &json!({ "command": "echo c2ly-bg-done", "background": true }), &opts).await.unwrap();
            let id = started["job"].clone();
            let mut last = Value::Null;
            for _ in 0..100 {
                last = host.call_tool("job_output", &json!({ "job": id }), &opts).await.unwrap();
                if last["running"] == false {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            assert_eq!(last["running"], false, "{last}");
            assert!(last["output"].as_str().unwrap().contains("c2ly-bg-done"), "{last}");
            assert!(last["seconds"].is_null(), "{last}");
            assert!(host.call_tool("job_kill", &json!({ "job": id }), &opts).await.is_ok());
            assert!(host.call_tool("job_output", &json!({ "job": id }), &opts).await.is_err());
        }

        /// What a Python script prints is there while it still runs, and for how long it has.
        #[cfg(unix)]
        #[tokio::test]
        async fn a_python_job_shows_its_progress_while_it_runs() {
            let host = DeviceHost::new(crate::plain_path(std::env::temp_dir().canonicalize().unwrap()));
            let opts = Opts { access: Access::Full, timeout: None };
            let script = "python3 -c 'import time; print(\"frame 1\"); time.sleep(60)'";
            let id = host.call_tool("exec", &json!({ "command": script, "background": true }), &opts).await.unwrap()["job"].clone();
            let mut last = Value::Null;
            for _ in 0..150 {
                last = host.call_tool("job_output", &json!({ "job": id }), &opts).await.unwrap();
                if last["output"] != "" && last["seconds"].as_u64() >= Some(1) {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            host.call_tool("job_kill", &json!({ "job": id }), &opts).await.unwrap();
            assert!(last["output"].as_str().unwrap().contains("frame 1") && last["running"] == true && last["seconds"].as_u64() >= Some(1), "{last}");
        }

        /// A stop drops the call: what the command line started ends with its shell
        /// (seen 2026-12-11: `sleep 230 && …` kept its sleep after a stop).
        #[cfg(unix)]
        #[tokio::test]
        async fn a_stopped_command_leaves_nothing_running() {
            let dir = crate::test_tmp::TestDir::new("c2ly-group");
            let host = DeviceHost::new(crate::plain_path(dir.canonicalize().unwrap()));
            let opts = Opts { access: Access::Full, timeout: None };
            let args = json!({ "command": "sleep 30 && echo late > late.txt & echo $! > child.pid; wait" });
            let call = host.call_tool("exec", &args, &opts);
            assert!(tokio::time::timeout(std::time::Duration::from_secs(2), call).await.is_err(), "still running when stopped");
            let pid: i32 = std::fs::read_to_string(dir.join("child.pid")).unwrap().trim().parse().unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            // SAFETY: signal 0 only asks whether the process is there.
            let alive = unsafe { libc::kill(pid, 0) } == 0;
            let _ = std::fs::remove_dir_all(&dir);
            assert!(!alive, "the command's child {pid} outlived the stop");
        }

        /// The same on Windows, where the command and what it starts share a job object.
        #[cfg(windows)]
        #[tokio::test]
        async fn a_stopped_command_leaves_nothing_running_on_windows() {
            let dir = crate::test_tmp::TestDir::new("c2ly-group");
            let host = DeviceHost::new(crate::plain_path(dir.canonicalize().unwrap()));
            let opts = Opts { access: Access::Full, timeout: None };
            let args = json!({ "command": "$p = Start-Process -PassThru -WindowStyle Hidden -FilePath ping -ArgumentList '-n','60','127.0.0.1'; Set-Content -Path child.pid -Value $p.Id; Wait-Process -Id $p.Id" });
            let call = host.call_tool("exec", &args, &opts);
            assert!(tokio::time::timeout(std::time::Duration::from_secs(8), call).await.is_err(), "still running when stopped");
            let pid = std::fs::read_to_string(dir.join("child.pid")).unwrap();
            let pid = pid.trim().trim_start_matches('\u{feff}').to_string();
            assert!(!pid.is_empty());
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            let list = std::process::Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]).output().unwrap();
            let alive = String::from_utf8_lossy(&list.stdout).contains(&pid);
            let _ = std::process::Command::new("taskkill").args(["/F", "/PID", &pid]).output();
            let _ = std::fs::remove_dir_all(&dir);
            assert!(!alive, "the command's child {pid} outlived the stop");
        }

        #[test]
        fn read_page_pages_by_lines_and_reports_the_rest() {
            let text: String = (1..=10).map(|i| format!("l{i}\n")).collect();
            let v = read_page(&text, 1, 4);
            assert_eq!(v["text"], "l1\nl2\nl3\nl4\n");
            assert_eq!(v["next_offset"], 5);
            assert_eq!(v["total_lines"], 10);
            let last = read_page(&text, 9, 4);
            assert_eq!(last["text"], "l9\nl10\n");
            assert!(last.get("truncated").is_none());
            let past = read_page(&text, 50, 4);
            assert_eq!(past["text"], "");
        }

        #[test]
        fn read_page_stops_at_the_byte_cap() {
            let line = "x".repeat(1000);
            let text: String = (0..200).map(|_| format!("{line}\n")).collect();
            let v = read_page(&text, 1, 400);
            assert!(v["text"].as_str().unwrap().len() <= READ_MAX_BYTES);
            assert_eq!(v["truncated"], true);
            let huge = "é".repeat(READ_MAX_BYTES); // one multi-byte line over the cap
            let h = read_page(&huge, 1, 10);
            assert!(h["text"].as_str().unwrap().len() <= READ_MAX_BYTES);
        }

        #[test]
        fn head_tail_keeps_both_ends() {
            let (s, cut) = head_tail(b"short", 100);
            assert_eq!((s.as_str(), cut), ("short", false));
            let big: Vec<u8> = (0..1000).map(|i| b'a' + (i % 26) as u8).collect();
            let (s, cut) = head_tail(&big, 100);
            assert!(cut && s.starts_with("abc") && s.contains("900 bytes omitted"));
        }

        #[test]
        fn root_allowlist_refuses_escapes_and_allows_inside() {
            let host = DeviceHost::new(PathBuf::from("/srv/root"));
            assert!(host.resolve("a/b.txt").is_ok());
            assert!(host.resolve("./a/b.txt").is_ok());
            assert!(host.resolve(".").is_ok());
            assert!(host.resolve("../etc/passwd").is_err());
            assert!(host.resolve("a/../../escape").is_err());
            assert!(host.resolve("/etc/passwd").is_err());
        }
    }
}

#[cfg(test)]
pub(crate) mod test_tmp {
    use std::ops::Deref;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    /// RAII temporary directory under `std::env::temp_dir()` that is always deleted on drop
    /// (including panics), avoiding system disk exhaustion from leaked test directories.
    pub(crate) struct TestDir(PathBuf);

    impl TestDir {
        pub(crate) fn new(prefix: &str) -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let p = std::env::temp_dir().join(format!("{prefix}-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).expect("create test temp dir");
            Self(p)
        }

        pub(crate) fn to_path_buf(&self) -> PathBuf {
            self.0.clone()
        }
    }

    impl Deref for TestDir {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl AsRef<Path> for TestDir {
        fn as_ref(&self) -> &Path {
            &self.0
        }
    }

    #[cfg(unix)]
    fn make_writable_recursive(p: &Path) {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(md) = std::fs::symlink_metadata(p) {
            if md.file_type().is_dir() {
                let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o700));
                if let Ok(rd) = std::fs::read_dir(p) {
                    for ent in rd.flatten() {
                        make_writable_recursive(&ent.path());
                    }
                }
            }
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            if std::fs::remove_dir_all(&self.0).is_err() {
                #[cfg(unix)]
                make_writable_recursive(&self.0);
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }
}
