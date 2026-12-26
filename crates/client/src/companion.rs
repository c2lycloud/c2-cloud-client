//! Terminal companion subcommands: `c2ly-client pair` and `c2ly-client term`.
//!
//! - `c2ly-client pair <code-or-invite> [--url <url>] [--pin <sha256>] [--name <label>]`
//!   Pairs this terminal as a terminal-only companion device (`profile = "companion"`).
//!   The Ed25519 private key is kept in the OS keychain by default (or a `0600` file when
//!   `C2LY_KEY_FILE` is set — wider permissions or symlinks are refused).
//! - `c2ly-client term [conversation-or-term-id] [--list] [--url <url>] [--pin <sha256>]`
//!   Opens or reattaches to an interactive official Claude Code terminal running in the
//!   account's cloud container, with raw TTY mode, RAII terminal restoration on exit/error/
//!   signal, `SIGWINCH` resize forwarding, `Ctrl-]` then `d` detach, and a mandatory
//!   stateful ANSI/VT output filter (`term_filter::TermFilter`).

use crate::term_filter::TermFilter;
use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use c2ly_protocol::transport::recv_json;
use c2ly_protocol::{ClientMsg, ServerMsg, PLANE_CONTROL};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::PathBuf;

/// Non-secret companion endpoint configuration (never contains private keys or codes).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
struct CompanionConfig {
    url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    alt: Option<String>,
}

fn config_path() -> Result<PathBuf> {
    if let Ok(p) = std::env::var("C2LY_COMPANION_CONFIG") {
        if !p.trim().is_empty() {
            return Ok(PathBuf::from(p));
        }
    }
    // A test build (C2 Cloud Beta) has its own key, so also its own server written down.
    let name = match option_env!("C2LY_KEYCHAIN_SERVICE") {
        Some(service) => format!("companion-{service}.json"),
        None => "companion.json".to_string(),
    };
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return Ok(PathBuf::from(xdg).join("c2ly").join(name));
        }
    }
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .context("cannot determine home directory; set C2LY_COMPANION_CONFIG")?;
    Ok(PathBuf::from(home).join(".config").join("c2ly").join(name))
}

fn load_config(path: &std::path::Path) -> Result<Option<CompanionConfig>> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                bail!("refusing to read symlink companion config: {}", path.display());
            }
            if !meta.file_type().is_file() {
                bail!("companion config path is not a regular file: {}", path.display());
            }
            let text = std::fs::read_to_string(path).context("read companion config")?;
            let cfg: CompanionConfig = serde_json::from_str(&text).context("parse companion config")?;
            Ok(Some(cfg))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).context("stat companion config"),
    }
}

fn save_config(path: &std::path::Path, cfg: &CompanionConfig) -> Result<()> {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            bail!("refusing to write symlink companion config: {}", path.display());
        }
    }
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).context("create companion config directory")?;
    }
    let body = serde_json::to_string_pretty(cfg)?;
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .context("create temp companion config")?;
        f.write_all(body.as_bytes())?;
        f.sync_all()?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(&tmp, body.as_bytes())?;
    }
    std::fs::rename(&tmp, path).context("install companion config")?;
    Ok(())
}

/// Detach escape-key scanner: `Ctrl-]` (`0x1D`) followed by `d` or `D` detaches cleanly;
/// `Ctrl-]` followed by `Ctrl-]` forwards a literal `0x1D`; `Ctrl-]` followed by any
/// other byte `b` forwards `[0x1D, b]`.
#[derive(Debug, Default)]
pub(crate) struct DetachScanner {
    pending_esc: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ScanResult {
    pub forward: Vec<u8>,
    pub detach: bool,
}

impl DetachScanner {
    pub(crate) const ESC: u8 = 0x1D; // Ctrl-]

    pub(crate) fn new() -> Self {
        Self { pending_esc: false }
    }

    pub(crate) fn feed(&mut self, bytes: &[u8]) -> ScanResult {
        let mut forward = Vec::with_capacity(bytes.len());
        for &b in bytes {
            if self.pending_esc {
                self.pending_esc = false;
                match b {
                    b'd' | b'D' => {
                        return ScanResult { forward, detach: true };
                    }
                    Self::ESC => {
                        forward.push(Self::ESC);
                    }
                    other => {
                        forward.push(Self::ESC);
                        forward.push(other);
                    }
                }
            } else if b == Self::ESC {
                self.pending_esc = true;
            } else {
                forward.push(b);
            }
        }
        ScanResult { forward, detach: false }
    }
}

/// RAII raw-mode terminal guard on Unix: saves original `termios` and unconditionally
/// restores it when dropped (normal exit, detach, error, remote disconnect, or signal).
#[cfg(unix)]
struct RawTermGuard {
    fd: libc::c_int,
    saved: libc::termios,
    restored: bool,
}

#[cfg(unix)]
impl RawTermGuard {
    fn enter_if_tty() -> Result<Option<Self>> {
        let fd = libc::STDIN_FILENO;
        // SAFETY: `isatty` has no invariants beyond passing an fd integer.
        if unsafe { libc::isatty(fd) } != 1 {
            return Ok(None);
        }
        // SAFETY: `termios` is POD and initialized immediately by `tcgetattr`.
        let mut saved = unsafe { std::mem::zeroed::<libc::termios>() };
        if unsafe { libc::tcgetattr(fd, &mut saved) } != 0 {
            return Err(std::io::Error::last_os_error()).context("tcgetattr");
        }
        let mut raw = saved;
        // SAFETY: `cfmakeraw` configures `raw` for raw terminal I/O.
        unsafe { libc::cfmakeraw(&mut raw) };
        if unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &raw) } != 0 {
            return Err(std::io::Error::last_os_error()).context("tcsetattr raw");
        }
        Ok(Some(Self { fd, saved, restored: false }))
    }

    fn restore(&mut self) {
        if !self.restored {
            self.restored = true;
            // SAFETY: restores the exact `termios` saved from `self.fd`.
            unsafe {
                libc::tcsetattr(self.fd, libc::TCSAFLUSH, &self.saved);
            }
        }
    }
}

#[cfg(unix)]
impl Drop for RawTermGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

#[cfg(windows)]
use crate::wincon::RawTermGuard;

#[cfg(not(any(unix, windows)))]
struct RawTermGuard;

#[cfg(not(any(unix, windows)))]
impl RawTermGuard {
    fn enter_if_tty() -> Result<Option<Self>> {
        Ok(None)
    }
    fn restore(&mut self) {}
}

/// Query the current local terminal window dimensions `(cols, rows)`, falling back to 80x24.
fn terminal_size() -> (u16, u16) {
    #[cfg(unix)]
    {
        // SAFETY: `winsize` is POD and populated by `ioctl(TIOCGWINSZ)`.
        let mut ws = unsafe { std::mem::zeroed::<libc::winsize>() };
        for fd in [libc::STDOUT_FILENO, libc::STDIN_FILENO] {
            if unsafe { libc::ioctl(fd, libc::TIOCGWINSZ, &mut ws) } == 0
                && ws.ws_col > 0
                && ws.ws_row > 0
            {
                return (ws.ws_col, ws.ws_row);
            }
        }
    }
    #[cfg(windows)]
    if let Some(size) = crate::wincon::size() {
        return size;
    }
    (80, 24)
}

/// How to run this program again from the shell it was started in: the installed app gives
/// its whole path, which is on no PATH.
pub(crate) fn me() -> String {
    c2ly_core::typed(&std::env::args().next().unwrap_or_default(), cfg!(windows))
}

/// What the terminal draws, written out at once.
#[derive(Default)]
struct Screen {
    /// The start of a character whose rest is still to come. A Windows console takes whole
    /// characters only, and drops what holds a broken one.
    #[cfg(windows)]
    pending: Vec<u8>,
}

impl Screen {
    fn draw(&mut self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let mut out = std::io::stdout();
        #[cfg(windows)]
        {
            self.pending.extend_from_slice(bytes);
            let _ = out.write_all(take_valid_utf8_prefix(&mut self.pending).as_bytes());
        }
        #[cfg(not(windows))]
        let _ = out.write_all(bytes);
        let _ = out.flush();
    }
}

fn parse_flag_value<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str> {
    *i += 1;
    args.get(*i)
        .map(String::as_str)
        .ok_or_else(|| anyhow!("missing value for {flag}"))
}

/// The server to go to, its certificate and its second way in: as said on the line (address,
/// certificate, second way), else by the environment, the invite, and what was paired before;
/// that last one's certificate and second way are only good for its own address.
fn server(
    given: [Option<String>; 3],
    invite: Option<&c2ly_core::Invite>,
    saved: Option<CompanionConfig>,
) -> Option<CompanionConfig> {
    let env = |name| std::env::var(name).ok().filter(|s| !s.is_empty());
    let [url, pin, alt] = given;
    let url = url
        .or_else(|| env("C2LY_URL"))
        .or_else(|| invite.map(|i| i.url.clone()))
        .or_else(|| saved.as_ref().map(|c| c.url.clone()))?;
    let saved = saved.filter(|c| c.url == url);
    let pin = pin
        .or_else(|| env("C2LY_CERT_SHA256"))
        .or_else(|| invite.and_then(|i| i.pin.clone()))
        .or_else(|| saved.as_ref().and_then(|c| c.pin.clone()));
    let alt = alt.or_else(|| env("C2LY_ALT_URL"))
        .or_else(|| invite.and_then(|i| i.alt.clone()))
        .or_else(|| saved.and_then(|c| c.alt));
    Some(CompanionConfig { url, pin, alt })
}

/// `c2ly-client pair <code-or-invite> [--url <url>] [--pin <sha256>] [--name <label>]`
pub async fn cmd_pair(args: &[String]) -> Result<()> {
    let mut code_arg: Option<String> = None;
    let mut url_arg: Option<String> = None;
    let mut pin_arg: Option<String> = None;
    let mut alt_arg: Option<String> = None;
    let mut name_arg: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--url" => url_arg = Some(parse_flag_value(args, &mut i, "--url")?.to_string()),
            "--pin" => pin_arg = Some(parse_flag_value(args, &mut i, "--pin")?.to_string()),
            "--alt" => alt_arg = Some(parse_flag_value(args, &mut i, "--alt")?.to_string()),
            "--name" => name_arg = Some(parse_flag_value(args, &mut i, "--name")?.to_string()),
            "-h" | "--help" => {
                println!(
                    "Usage: c2ly-client pair <code-or-invite> [--url <ws-or-wss-url>] [--pin <cert-sha256>] [--name <label>]"
                );
                return Ok(());
            }
            s if s.starts_with('-') => bail!("unknown flag: {s}"),
            s => {
                if code_arg.is_some() {
                    bail!("unexpected extra argument: {s}");
                }
                code_arg = Some(s.to_string());
            }
        }
        i += 1;
    }

    let raw_code = code_arg.ok_or_else(|| {
        anyhow!("usage: c2ly-client pair <code-or-invite> [--url <url>] [--pin <sha256>] [--name <label>]")
    })?;

    // Use a dedicated keychain/file profile isolated from the desktop app identity.
    c2ly_core::identity::set_profile("companion");

    let cfg_path = config_path()?;
    let existing_cfg = load_config(&cfg_path)?;

    let from_invite = c2ly_core::invite_parts(&raw_code);
    let CompanionConfig { url, pin, alt } = server([url_arg, pin_arg, alt_arg], from_invite.as_ref(), existing_cfg)
        .ok_or_else(|| anyhow!("server URL not specified: pass a full c2ly1. invite or --url <ws(s)://...>"))?;

    c2ly_core::tls::set_pin(pin.clone());
    c2ly_core::set_alt(alt.clone());

    let code = from_invite.map(|i| i.code).unwrap_or(raw_code);
    let session = c2ly_core::connect_control(&url, Some(code), name_arg).await?;

    save_config(&cfg_path, &CompanionConfig { url: url.clone(), pin, alt })?;

    let who = session
        .member
        .as_deref()
        .map(|m| format!(" (account: {m})"))
        .unwrap_or_default();
    println!(
        "Paired terminal companion {} with {}{}.",
        &session.device_id[..12.min(session.device_id.len())],
        session.server,
        who
    );
    println!("To open Claude Code in your terminal, run:\n  {} term", me());
    Ok(())
}

/// `c2ly-client term [conversation-or-term-id] [--list] [--url <url>] [--pin <sha256>]`
pub async fn cmd_term(args: &[String]) -> Result<()> {
    let mut target: Option<String> = None;
    let mut list_only = false;
    let mut url_arg: Option<String> = None;
    let mut pin_arg: Option<String> = None;
    let mut alt_arg: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--list" | "-l" => list_only = true,
            "--url" => url_arg = Some(parse_flag_value(args, &mut i, "--url")?.to_string()),
            "--pin" => pin_arg = Some(parse_flag_value(args, &mut i, "--pin")?.to_string()),
            "--alt" => alt_arg = Some(parse_flag_value(args, &mut i, "--alt")?.to_string()),
            "-h" | "--help" => {
                println!(
                    "Usage: c2ly-client term [conversation-or-term-id] [--list] [--url <url>] [--pin <sha256>]\n\
                     Detach key: Ctrl-] then d (leaves Claude Code running on the server)."
                );
                return Ok(());
            }
            s if s.starts_with('-') => bail!("unknown flag: {s}"),
            s => {
                if target.is_some() {
                    bail!("unexpected extra argument: {s}");
                }
                target = Some(s.to_string());
            }
        }
        i += 1;
    }

    c2ly_core::identity::set_profile("companion");

    let cfg_path = config_path()?;
    let saved = load_config(&cfg_path)?;
    let CompanionConfig { url, pin, alt } = server([url_arg, pin_arg, alt_arg], None, saved)
        .ok_or_else(|| anyhow!("not paired yet: in the C2 Cloud app, Settings > Account > Add terminal device gives the command to run first"))?;

    c2ly_core::tls::set_pin(pin);
    c2ly_core::set_alt(alt);

    let mut session = c2ly_core::connect_control(&url, None, None).await?;

    // Query currently running terminals (used both for `--list` and to tell whether
    // `target` is an existing terminal id to reattach vs a conversation id to open).
    session.tx.send_json(PLANE_CONTROL, &ClientMsg::TermList).await?;
    let running_terms = recv_term_list(&mut session.control).await?;

    if list_only {
        if running_terms.is_empty() {
            println!("No running terminals.");
        } else {
            for t in &running_terms {
                let id = t["term"].as_str().unwrap_or("");
                let sess = t["session"].as_str().unwrap_or("");
                let attached = t["attached"].as_bool().unwrap_or(false);
                if sess.is_empty() {
                    println!("{id}\t{}", if attached { "attached" } else { "detached" });
                } else {
                    println!("{id}\tsession={sess}\t{}", if attached { "attached" } else { "detached" });
                }
            }
        }
        return Ok(());
    }

    let (attach_term, open_session) = match target {
        Some(arg) => {
            let is_existing_term = running_terms
                .iter()
                .any(|t| t["term"].as_str() == Some(arg.as_str()));
            if is_existing_term {
                (arg, String::new())
            } else {
                (String::new(), arg)
            }
        }
        None => (String::new(), String::new()),
    };

    let (cols, rows) = terminal_size();
    let req_id = format!("cli-{}", std::process::id());
    session
        .tx
        .send_json(
            PLANE_CONTROL,
            &ClientMsg::TermOpen {
                id: req_id.clone(),
                term: attach_term,
                session: open_session,
                cols,
                rows,
            },
        )
        .await?;

    // Wait for `term_opened` (or error).
    let (term_id, mut buffered_out) = wait_term_opened(&mut session.control, &req_id).await?;

    // Install catchable termination & resize signal handlers BEFORE entering raw mode
    // so there is zero race window where HUP/TERM/QUIT/INT could terminate the process
    // without restoring local `termios`. (Note: in raw mode `cfmakeraw` clears ISIG, so
    // keyboard Ctrl-C sends raw byte 0x03 to Claude Code on stdin, whereas external
    // `kill -INT` / `SIGHUP` / `SIGTERM` / `SIGQUIT` are caught here and restore termios.)
    #[cfg(unix)]
    let mut winch = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::window_change())?;
    #[cfg(unix)]
    let mut sighup = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup())?;
    #[cfg(unix)]
    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    #[cfg(unix)]
    let mut sigquit = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::quit())?;
    #[cfg(unix)]
    let mut sigint = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;

    // Enter raw mode with explicit + RAII restore guarantee.
    let mut raw_guard = RawTermGuard::enter_if_tty()?;
    let mut filter = TermFilter::new();
    let mut screen = Screen::default();

    // Flush any early `term_out` chunks that arrived right alongside `term_opened`.
    for raw in buffered_out.drain(..) {
        screen.draw(&filter.feed(&raw));
    }

    // Dedicated stdin reader thread (non-blocking w.r.t. the tokio runtime).
    #[cfg(windows)]
    let at_console = raw_guard.is_some();
    let (stdin_tx, mut stdin_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(64);
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin();
        let mut buf = [0u8; 4096];
        loop {
            match stdin.read(&mut buf) {
                // Windows takes a lone Ctrl-Z for the end of the input: at a console it is a key.
                #[cfg(windows)]
                Ok(0) if at_console => {
                    if stdin_tx.blocking_send(vec![0x1A]).is_err() {
                        break;
                    }
                }
                Ok(0) => break,
                Ok(n) => {
                    if stdin_tx.blocking_send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    });

    // Windows tells nobody that the window changed its size: it is looked at twice a second.
    #[cfg(not(unix))]
    let (mut look, mut size_now) = (tokio::time::interval(std::time::Duration::from_millis(500)), (cols, rows));

    let mut detach_scanner = DetachScanner::new();
    let mut utf8_in_pending: Vec<u8> = Vec::new();
    let mut detached = false;
    let mut terminated_by_signal: Option<&'static str> = None;
    let mut exit_err: Option<String> = None;

    loop {
        #[cfg(unix)]
        let winch_fut = winch.recv();
        #[cfg(not(unix))]
        let winch_fut = async {
            loop {
                look.tick().await;
                let size = terminal_size();
                if size != size_now {
                    size_now = size;
                    return;
                }
            }
        };

        #[cfg(unix)]
        let hup_fut = sighup.recv();
        #[cfg(not(unix))]
        let hup_fut = std::future::pending::<Option<()>>();

        #[cfg(unix)]
        let term_fut = sigterm.recv();
        #[cfg(not(unix))]
        let term_fut = std::future::pending::<Option<()>>();

        #[cfg(unix)]
        let quit_fut = sigquit.recv();
        #[cfg(not(unix))]
        let quit_fut = std::future::pending::<Option<()>>();

        #[cfg(unix)]
        let int_fut = sigint.recv();
        #[cfg(not(unix))]
        let int_fut = tokio::signal::ctrl_c();

        tokio::select! {
            _ = winch_fut => {
                let (c, r) = terminal_size();
                if session.tx.send_json(PLANE_CONTROL, &ClientMsg::TermResize {
                    term: term_id.clone(),
                    cols: c,
                    rows: r,
                }).await.is_err() {
                    break;
                }
            }
            _ = hup_fut => {
                terminated_by_signal = Some("SIGHUP");
                detached = true;
                break;
            }
            _ = term_fut => {
                terminated_by_signal = Some("SIGTERM");
                detached = true;
                break;
            }
            _ = quit_fut => {
                terminated_by_signal = Some("SIGQUIT");
                detached = true;
                break;
            }
            _ = int_fut => {
                terminated_by_signal = Some("SIGINT");
                detached = true;
                break;
            }
            maybe_in = stdin_rx.recv() => {
                let Some(bytes) = maybe_in else {
                    // Stdin EOF: detach locally without closing the server terminal.
                    detached = true;
                    break;
                };
                let scan = detach_scanner.feed(&bytes);
                if !scan.forward.is_empty() {
                    utf8_in_pending.extend_from_slice(&scan.forward);
                    let to_send = take_valid_utf8_prefix(&mut utf8_in_pending);
                    if !to_send.is_empty()
                        && session
                            .tx
                            .send_json(
                                PLANE_CONTROL,
                                &ClientMsg::TermInput {
                                    term: term_id.clone(),
                                    data: to_send,
                                },
                            )
                            .await
                            .is_err()
                    {
                        break;
                    }
                }
                if scan.detach {
                    detached = true;
                    break;
                }
            }
            frame = session.control.recv() => {
                let Some(buf) = frame else {
                    exit_err = Some("connection to server closed".to_string());
                    break;
                };
                let Ok(msg) = c2ly_protocol::decode::<ServerMsg>(&buf) else {
                    continue;
                };
                match msg {
                    ServerMsg::ChatEvent { kind, text, .. } => {
                        match kind.as_str() {
                            "term_out" => {
                                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                                    if v["term"].as_str() == Some(term_id.as_str()) {
                                        if let Some(b64) = v["data"].as_str() {
                                            if let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(b64) {
                                                screen.draw(&filter.feed(&raw));
                                            }
                                        }
                                    }
                                }
                            }
                            // Taken by another window of the account: nothing typed here goes to it any more.
                            "term_moved" => {
                                let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                                if v["term"].as_str() == Some(term_id.as_str()) {
                                    exit_err = Some(format!("this terminal is open in another window now; take it back with: {} term {term_id}", me()));
                                    break;
                                }
                            }
                            "term_exit" => {
                                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                                    if v["term"].as_str() == Some(term_id.as_str()) {
                                        if let Some(err) = v["error"].as_str().filter(|s| !s.is_empty()) {
                                            exit_err = Some(err.to_string());
                                        }
                                        break;
                                    }
                                }
                            }
                            "term_error" => {
                                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                                    exit_err = Some(v["error"].as_str().unwrap_or(&text).to_string());
                                } else {
                                    exit_err = Some(text);
                                }
                                break;
                            }
                            _ => {}
                        }
                    }
                    ServerMsg::Error { message } => {
                        exit_err = Some(message);
                        break;
                    }
                    _ => {}
                }
            }
        }
    }

    // Explicitly restore terminal settings BEFORE printing post-session messages or exiting.
    if let Some(ref mut g) = raw_guard {
        g.restore();
    }
    drop(raw_guard);

    if detached {
        if let Some(sig) = terminated_by_signal {
            eprintln!(
                "\n[exited on {sig}, detached from terminal {term_id}; reattach with: {} term {term_id}]",
                me()
            );
        } else {
            eprintln!(
                "\n[detached from terminal {term_id}; reattach with: {} term {term_id}]",
                me()
            );
        }
        return Ok(());
    }
    if let Some(err) = exit_err {
        bail!("{err}");
    }
    Ok(())
}

/// Extract the longest valid UTF-8 prefix from `buf`, leaving any trailing incomplete
/// multi-byte UTF-8 sequence in `buf` for the next stdin read (invalid bytes are skipped).
fn take_valid_utf8_prefix(buf: &mut Vec<u8>) -> String {
    let mut out = String::new();
    let mut pos = 0;
    while pos < buf.len() {
        match std::str::from_utf8(&buf[pos..]) {
            Ok(valid) => {
                out.push_str(valid);
                pos = buf.len();
                break;
            }
            Err(err) => {
                let good = err.valid_up_to();
                if good > 0 {
                    out.push_str(std::str::from_utf8(&buf[pos..pos + good]).unwrap());
                    pos += good;
                }
                if let Some(bad_len) = err.error_len() {
                    pos += bad_len;
                } else {
                    // Incomplete multi-byte UTF-8 at end of buffer: keep for next read.
                    break;
                }
            }
        }
    }
    buf.drain(..pos);
    out
}

async fn recv_term_list(control: &mut tokio::sync::mpsc::Receiver<Vec<u8>>) -> Result<Vec<serde_json::Value>> {
    loop {
        let msg: ServerMsg = recv_json(control).await?;
        match msg {
            ServerMsg::ChatEvent { kind, text, .. } if kind == "term_list" => {
                let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                return Ok(v["terms"].as_array().cloned().unwrap_or_default());
            }
            ServerMsg::ChatEvent { kind, text, .. } if kind == "term_error" => {
                let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                bail!("{}", v["error"].as_str().unwrap_or(&text));
            }
            ServerMsg::Error { message } => bail!("{message}"),
            _ => {}
        }
    }
}

async fn wait_term_opened(
    control: &mut tokio::sync::mpsc::Receiver<Vec<u8>>,
    req_id: &str,
) -> Result<(String, Vec<Vec<u8>>)> {
    let mut buffered = Vec::new();
    loop {
        let msg: ServerMsg = recv_json(control).await?;
        match msg {
            ServerMsg::ChatEvent { kind, text, .. } => match kind.as_str() {
                "term_opened" => {
                    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                    if v["id"].as_str() == Some(req_id) || v["id"].is_null() {
                        let term = v["term"]
                            .as_str()
                            .ok_or_else(|| anyhow!("server returned term_opened without term id"))?
                            .to_string();
                        return Ok((term, buffered));
                    }
                }
                "term_out" => {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                        if let Some(b64) = v["data"].as_str() {
                            if let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(b64) {
                                buffered.push(raw);
                            }
                        }
                    }
                }
                "term_error" => {
                    let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                    bail!("{}", v["error"].as_str().unwrap_or(&text));
                }
                _ => {}
            },
            ServerMsg::Error { message } => bail!("{message}"),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detach_scanner_handles_detach_escape_and_split_reads() {
        let mut s = DetachScanner::new();
        // Normal bytes and Ctrl-C pass through untouched.
        assert_eq!(
            s.feed(b"hello\x03"),
            ScanResult { forward: b"hello\x03".to_vec(), detach: false }
        );
        // Split Ctrl-] then 'd' across two reads detaches cleanly.
        assert_eq!(
            s.feed(&[DetachScanner::ESC]),
            ScanResult { forward: vec![], detach: false }
        );
        assert_eq!(
            s.feed(b"d"),
            ScanResult { forward: vec![], detach: true }
        );
        // Ctrl-] followed by Ctrl-] forwards one literal 0x1D.
        assert_eq!(
            s.feed(&[DetachScanner::ESC, DetachScanner::ESC]),
            ScanResult { forward: vec![DetachScanner::ESC], detach: false }
        );
        // Ctrl-] followed by another key forwards both bytes.
        assert_eq!(
            s.feed(&[DetachScanner::ESC, b'x']),
            ScanResult { forward: vec![DetachScanner::ESC, b'x'], detach: false }
        );
        // Bytes before Ctrl-] + 'd' in the same chunk are flushed before detaching.
        assert_eq!(
            s.feed(b"abc\x1ddignored"),
            ScanResult { forward: b"abc".to_vec(), detach: true }
        );
    }

    #[test]
    fn the_app_s_line_leads_to_its_own_server_whatever_was_paired_before() {
        // The very text the window makes of a bare code (apps/desktop/tests/terminal.test.mjs).
        let made = "c2ly1.eyJ1Ijoid3NzOi8vYi5leGFtcGxlLmludmFsaWQ6ODQ0MyIsInAiOiJlZjk5IiwiYyI6IlRFUk0tQUFBQUEtQkJCQkIifQ";
        let invite = c2ly_core::invite_parts(made).unwrap();
        assert_eq!(invite.code, "TERM-AAAAA-BBBBB");
        let cfg = |url: &str, pin: Option<&str>, alt: Option<&str>| CompanionConfig { url: url.into(), pin: pin.map(Into::into), alt: alt.map(Into::into) };
        let (b, other) = ("wss://b.example.invalid:8443", cfg("wss://a.example.invalid", Some("aa"), Some("wss://a.example.invalid/link")));
        let none = || [None, None, None];
        for saved in [None, Some(other.clone())] {
            assert_eq!(server(none(), Some(&invite), saved.clone()), Some(cfg(b, Some("ef99"), None)));
            assert_eq!(server([None, None, Some("wss://b/link".into())], Some(&invite), saved), Some(cfg(b, Some("ef99"), Some("wss://b/link"))));
        }
        assert_eq!(server(none(), None, Some(other.clone())), Some(other.clone()));
        assert_eq!(server([Some(b.into()), None, None], None, Some(other)), Some(cfg(b, None, None)));
        assert_eq!(server(none(), None, None), None);
    }

    #[test]
    fn the_second_way_in_comes_with_the_invite_and_stays_for_the_terminal() {
        // It was left out of a whole invite, or another server's took its place. (The
        // very text of apps/desktop/tests/terminal.test.mjs, with a query in the address.)
        let made = "c2ly1.eyJ1Ijoid3NzOi8vYi5leGFtcGxlLmludmFsaWQ6ODQ0MyIsInAiOiJlZjk5IiwiYyI6IlRFUk0tQUFBQUEtQkJCQkIiLCJhIjoid3NzOi8vYi5leGFtcGxlLmludmFsaWQvbGluaz9yZWdpb249aGsifQ";
        let invite = c2ly_core::invite_parts(made).unwrap();
        let (b, alt) = ("wss://b.example.invalid:8443", "wss://b.example.invalid/link?region=hk");
        assert_eq!(invite, c2ly_core::Invite { url: b.into(), pin: Some("ef99".into()), code: "TERM-AAAAA-BBBBB".into(), alt: Some(alt.into()) });
        let cfg = |url: &str, alt: &str| CompanionConfig { url: url.into(), pin: Some("ef99".into()), alt: Some(alt.into()) };
        for saved in [None, Some(cfg("wss://a.example.invalid", "wss://a.example.invalid/link")), Some(cfg(b, "wss://b.example.invalid/before"))] {
            let paired = server([None, None, None], Some(&invite), saved);
            assert_eq!(paired, Some(cfg(b, alt)));
            assert_eq!(server([None, None, None], None, paired), Some(cfg(b, alt)), "and `term` goes the same way");
        }
        // An invite that names none: what is known of the same server, and nothing of another.
        let bare = c2ly_core::Invite { alt: None, ..invite.clone() };
        assert_eq!(server([None, None, None], Some(&bare), Some(cfg(b, alt))), Some(cfg(b, alt)));
        assert_eq!(server([None, None, None], Some(&bare), Some(cfg("wss://a.example.invalid", alt))).unwrap().alt, None);
        assert_eq!(server([None, None, Some("wss://said".into())], Some(&invite), None), Some(cfg(b, "wss://said")));
    }

    #[cfg(unix)]
    #[test]
    fn companion_config_roundtrip_0600_and_symlink_refusal() {
        use std::os::unix::fs::PermissionsExt;
        struct DirGuard(std::path::PathBuf);
        impl Drop for DirGuard {
            fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
        }
        let dir_guard = DirGuard(std::env::temp_dir().join(format!("c2ly-comp-cfg-{}", std::process::id())));
        let dir = &dir_guard.0;
        let _ = std::fs::remove_dir_all(dir);
        std::fs::create_dir_all(dir).unwrap();

        let p = dir.join("companion.json");
        let cfg = CompanionConfig {
            url: "wss://example.test:8799".into(),
            pin: Some("abc123".into()),
            alt: None,
        };
        save_config(&p, &cfg).unwrap();
        let mode = std::fs::symlink_metadata(&p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(load_config(&p).unwrap(), Some(cfg.clone()));

        let link = dir.join("link.json");
        std::os::unix::fs::symlink(&p, &link).unwrap();
        assert!(load_config(&link).is_err());
        assert!(save_config(&link, &cfg).is_err());
    }
}
