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
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return Ok(PathBuf::from(xdg).join("c2ly").join("companion.json"));
        }
    }
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .context("cannot determine home directory; set C2LY_COMPANION_CONFIG")?;
    Ok(PathBuf::from(home).join(".config").join("c2ly").join("companion.json"))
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

#[cfg(not(unix))]
struct RawTermGuard;

#[cfg(not(unix))]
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
    (80, 24)
}

fn parse_flag_value<'a>(args: &'a [String], i: &mut usize, flag: &str) -> Result<&'a str> {
    *i += 1;
    args.get(*i)
        .map(String::as_str)
        .ok_or_else(|| anyhow!("missing value for {flag}"))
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
    let url = url_arg
        .or_else(|| std::env::var("C2LY_URL").ok().filter(|s| !s.is_empty()))
        .or_else(|| from_invite.as_ref().map(|(u, _, _)| u.clone()))
        .or_else(|| existing_cfg.as_ref().map(|c| c.url.clone()))
        .ok_or_else(|| {
            anyhow!("server URL not specified: pass a full c2ly1. invite or --url <ws(s)://...>")
        })?;
    let pin = pin_arg
        .or_else(|| std::env::var("C2LY_CERT_SHA256").ok().filter(|s| !s.is_empty()))
        .or_else(|| from_invite.as_ref().and_then(|(_, p, _)| p.clone()))
        .or_else(|| existing_cfg.as_ref().and_then(|c| c.pin.clone()));
    let alt = alt_arg
        .or_else(|| std::env::var("C2LY_ALT_URL").ok().filter(|s| !s.is_empty()))
        .or_else(|| existing_cfg.as_ref().and_then(|c| c.alt.clone()));

    c2ly_core::tls::set_pin(pin.clone());
    c2ly_core::set_alt(alt.clone());

    let code = from_invite.map(|(_, _, c)| c).unwrap_or(raw_code);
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
    println!("Run `c2ly-client term` to open Claude Code in your terminal.");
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
    let url = url_arg
        .or_else(|| std::env::var("C2LY_URL").ok().filter(|s| !s.is_empty()))
        .or_else(|| saved.as_ref().map(|c| c.url.clone()))
        .ok_or_else(|| {
            anyhow!("not paired yet: run `c2ly-client pair <code-or-invite>` first (or pass --url)")
        })?;
    let pin = pin_arg
        .or_else(|| std::env::var("C2LY_CERT_SHA256").ok().filter(|s| !s.is_empty()))
        .or_else(|| saved.as_ref().and_then(|c| c.pin.clone()));
    let alt = alt_arg
        .or_else(|| std::env::var("C2LY_ALT_URL").ok().filter(|s| !s.is_empty()))
        .or_else(|| saved.as_ref().and_then(|c| c.alt.clone()));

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
    let mut stdout = std::io::stdout();

    // Flush any early `term_out` chunks that arrived right alongside `term_opened`.
    for raw in buffered_out.drain(..) {
        let safe = filter.feed(&raw);
        if !safe.is_empty() {
            let _ = stdout.write_all(&safe);
        }
    }
    let _ = stdout.flush();

    // Dedicated stdin reader thread (non-blocking w.r.t. the tokio runtime).
    let (stdin_tx, mut stdin_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(64);
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin();
        let mut buf = [0u8; 4096];
        loop {
            match stdin.read(&mut buf) {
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

    let mut detach_scanner = DetachScanner::new();
    let mut utf8_in_pending: Vec<u8> = Vec::new();
    let mut detached = false;
    let mut terminated_by_signal: Option<&'static str> = None;
    let mut exit_err: Option<String> = None;

    loop {
        #[cfg(unix)]
        let winch_fut = winch.recv();
        #[cfg(not(unix))]
        let winch_fut = std::future::pending::<Option<()>>();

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
                                                let safe = filter.feed(&raw);
                                                if !safe.is_empty() {
                                                    let _ = stdout.write_all(&safe);
                                                    let _ = stdout.flush();
                                                }
                                            }
                                        }
                                    }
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
                "\n[exited on {sig}, detached from terminal {term_id}; reattach with: c2ly-client term {term_id}]"
            );
        } else {
            eprintln!(
                "\n[detached from terminal {term_id}; reattach with: c2ly-client term {term_id}]"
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

    #[cfg(unix)]
    #[test]
    fn companion_config_roundtrip_0600_and_symlink_refusal() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("c2ly-comp-cfg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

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

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
