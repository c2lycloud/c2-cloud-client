//! MCP servers on the employee's computer, offered to Claude through the tunnel (M8.5).
//!
//! The owner lists them in the app (or `C2LY_MCP` for the CLI): each is either a command
//! line that speaks MCP over stdio (`uvx …`, `npx …`, `python server.py`), or a local
//! HTTP endpoint (`http://127.0.0.1:8080/mcp`). Their tools reach the server as
//! `<server>__<tool>`; a call goes back here and on to the server that has the tool.
//! These are the owner's own tools, so they run without asking and outside the command
//! sandbox.
//!
//! As in Claude's own apps, every server is started as soon as it is configured (all at
//! once, in the background) and kept running; one that fails or stops is tried again
//! later on its own. A conversation never waits for a server that is down: it gets the
//! tools of the servers that are up, and the settings show each server's state.

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{oneshot, Mutex};

/// One configured server: a stdio `command` (with extra `env`), or a local `url`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ServerConfig {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub env: HashMap<String, String>,
}

const CALL_TIMEOUT: Duration = Duration::from_secs(600);
/// A server that has not finished its handshake in this long has failed to start.
const START_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a new conversation waits for servers that are still starting (the app has
/// just opened): never for one that is down.
const LIST_WAIT: Duration = Duration::from_secs(3);
/// A server that failed is tried again after 30 s, then 1, 2, 4… min, at most this.
const RETRY_MAX: Duration = Duration::from_secs(600);
const WATCH_EVERY: Duration = Duration::from_secs(10);

static CONFIG: std::sync::Mutex<Vec<ServerConfig>> = std::sync::Mutex::new(Vec::new());

/// What the owner sees of one server.
#[derive(Clone, Debug)]
struct Status {
    config: ServerConfig,
    state: &'static str, // "connecting" | "ready" | "failed"
    tools: Vec<Value>,
    error: Option<String>,
    since: u64,
    tries: u32,
    next_try: Option<Instant>,
}

fn statuses() -> &'static std::sync::Mutex<HashMap<String, Status>> {
    static S: std::sync::OnceLock<std::sync::Mutex<HashMap<String, Status>>> = std::sync::OnceLock::new();
    S.get_or_init(Default::default)
}

fn clients() -> &'static Mutex<HashMap<String, Arc<Client>>> {
    static CLIENTS: std::sync::OnceLock<Mutex<HashMap<String, Arc<Client>>>> = std::sync::OnceLock::new();
    CLIENTS.get_or_init(Default::default)
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn configured() -> Vec<ServerConfig> {
    CONFIG.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn is_current(s: &ServerConfig) -> bool {
    CONFIG.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|c| c == s)
}

fn backoff(tries: u32) -> Duration {
    Duration::from_secs(30u64.saturating_mul(1 << tries.saturating_sub(1).min(10))).min(RETRY_MAX)
}

/// Replace the configured servers. Servers no longer listed, or changed, are stopped;
/// every listed server that is not running yet is started now, all at once.
pub async fn configure(list: Vec<ServerConfig>) {
    let list: Vec<ServerConfig> = list
        .into_iter()
        .map(|mut s| {
            s.name = tool_part(&s.name);
            // A row the owner added but never filled in is not a server.
            s.command = s.command.filter(|c| !c.trim().is_empty());
            s.url = s.url.filter(|u| !u.trim().is_empty());
            s
        })
        .filter(|s| !s.name.is_empty() && (s.command.is_some() || s.url.is_some()))
        .collect();
    clients().lock().await.retain(|name, c| list.iter().any(|s| &s.name == name && *s == c.config));
    *CONFIG.lock().unwrap_or_else(|e| e.into_inner()) = list.clone();
    let start: Vec<ServerConfig> = {
        let mut st = statuses().lock().unwrap_or_else(|e| e.into_inner());
        st.retain(|name, s| list.iter().any(|c| &c.name == name && *c == s.config));
        // A changed list is the owner fixing something: every server that is not up gets a fresh try.
        list.iter().filter(|c| st.get(&c.name).is_none_or(|s| s.state == "failed")).cloned().collect()
    };
    // Marked as starting before this returns, so a conversation begun right after waits for them.
    for s in start {
        if begin(&s) {
            tokio::spawn(run(s));
        }
    }
    watch();
}

/// Mark a server as starting; false when it already is.
fn begin(s: &ServerConfig) -> bool {
    let mut st = statuses().lock().unwrap_or_else(|e| e.into_inner());
    let tries = match st.get(&s.name) {
        Some(old) if old.state == "connecting" && old.config == *s => return false, // already on it
        Some(old) if old.config == *s => old.tries,
        _ => 0,
    };
    st.insert(s.name.clone(), Status { config: s.clone(), state: "connecting", tools: vec![], error: None, since: unix_now(), tries, next_try: None });
    true
}

/// Start (or start again) one server and read its tools; the outcome goes to its status.
async fn connect(s: ServerConfig) {
    if begin(&s) {
        run(s).await;
    }
}

async fn run(s: ServerConfig) {
    let started = async {
        let c = Arc::new(Client::start(s.clone()).await?);
        let tools = c.request("tools/list", json!({})).await?;
        Ok::<_, anyhow::Error>((c, tools["tools"].as_array().cloned().unwrap_or_default()))
    }
    .await;
    if !is_current(&s) {
        return; // the owner changed the list meanwhile
    }
    let tools = match started {
        Ok((c, tools)) => {
            clients().lock().await.insert(s.name.clone(), c);
            Ok(tools)
        }
        Err(e) => Err(e),
    };
    let mut st = statuses().lock().unwrap_or_else(|e| e.into_inner());
    let Some(status) = st.get_mut(&s.name) else { return };
    status.since = unix_now();
    match tools {
        Ok(tools) => {
            status.state = "ready";
            status.tools = tools;
            status.error = None;
            status.tries = 0;
        }
        Err(e) => {
            status.state = "failed";
            status.error = Some(e.to_string());
            status.tries += 1;
            status.next_try = Some(Instant::now() + backoff(status.tries));
        }
    }
}

/// Once per run: every few seconds, notice servers that stopped and try failed ones again.
fn watch() {
    static ON: AtomicBool = AtomicBool::new(false);
    if ON.swap(true, Ordering::SeqCst) {
        return;
    }
    tokio::spawn(async {
        loop {
            tokio::time::sleep(WATCH_EVERY).await;
            let mut dead = Vec::new();
            {
                let mut all = clients().lock().await;
                for (name, c) in all.iter() {
                    if !c.alive().await {
                        dead.push(name.clone());
                    }
                }
                for name in &dead {
                    all.remove(name);
                }
            }
            let now = Instant::now();
            let again: Vec<ServerConfig> = {
                let mut st = statuses().lock().unwrap_or_else(|e| e.into_inner());
                for name in &dead {
                    if let Some(s) = st.get_mut(name) {
                        s.state = "failed";
                        s.error = Some(format!("{name} stopped"));
                        s.since = unix_now();
                        s.next_try = Some(now); // a crash is retried at once
                    }
                }
                st.values().filter(|s| s.state == "failed" && s.next_try.is_some_and(|t| t <= now)).map(|s| s.config.clone()).collect()
            };
            for s in again {
                tokio::spawn(connect(s));
            }
        }
    });
}

/// The configured servers (for the CLI's `C2LY_MCP`).
pub fn from_env() -> Vec<ServerConfig> {
    std::env::var("C2LY_MCP").ok().and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default()
}

/// A name part a tool name may hold: letters, digits, `_` and `-`.
fn tool_part(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').take(24).collect()
}

/// The tools of every server that is up, as `<server>__<tool>`. Servers still starting
/// get a short moment; servers that are down are left out without a word (their state
/// is in the settings), so a conversation is never held up or cluttered by them.
pub async fn list() -> Value {
    let deadline = Instant::now() + LIST_WAIT;
    while Instant::now() < deadline && statuses().lock().unwrap_or_else(|e| e.into_inner()).values().any(|s| s.state == "connecting") {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // A server may have changed its tools since it started: ask again, briefly.
    let ready: Vec<(String, Arc<Client>)> = clients().lock().await.iter().map(|(n, c)| (n.clone(), c.clone())).collect();
    let fresh = futures_util::future::join_all(ready.into_iter().map(|(name, c)| async move {
        let r = tokio::time::timeout(Duration::from_secs(2), c.request("tools/list", json!({}))).await;
        (name, r.ok().and_then(|r| r.ok()).and_then(|v| v["tools"].as_array().cloned()))
    }))
    .await;
    let mut st = statuses().lock().unwrap_or_else(|e| e.into_inner());
    for (name, tools) in fresh {
        if let (Some(tools), Some(s)) = (tools, st.get_mut(&name)) {
            s.tools = tools;
        }
    }
    let mut tools = Vec::new();
    for c in configured() {
        let Some(s) = st.get(&c.name).filter(|s| s.state == "ready") else { continue };
        for t in &s.tools {
            let Some(tool) = t["name"].as_str() else { continue };
            let name: String = format!("{}__{}", c.name, tool_part(tool)).chars().take(64).collect();
            let desc = format!("[{} on the user's computer] {}", c.name, t["description"].as_str().unwrap_or(""));
            let schema = if t["inputSchema"].is_object() { t["inputSchema"].clone() } else { json!({ "type": "object" }) };
            tools.push(json!({ "name": name, "description": desc, "inputSchema": schema, "original": tool }));
        }
    }
    json!({ "tools": tools, "errors": [] })
}

/// Each configured server's state for the settings: name, state, tools, error, since.
pub fn status() -> Value {
    let st = statuses().lock().unwrap_or_else(|e| e.into_inner());
    let list: Vec<Value> = configured()
        .iter()
        .map(|c| match st.get(&c.name) {
            Some(s) => json!({
                "name": c.name, "state": s.state, "since": s.since, "error": s.error,
                "tools": s.tools.iter().filter_map(|t| t["name"].as_str()).collect::<Vec<_>>(),
            }),
            None => json!({ "name": c.name, "state": "connecting", "tools": [] }),
        })
        .collect();
    json!(list)
}

/// Stop one server and start it again now (the owner's "reconnect"); its state after.
pub async fn reconnect(name: &str) -> Value {
    let Some(s) = configured().into_iter().find(|s| s.name == name) else { return status() };
    clients().lock().await.remove(name);
    if let Some(st) = statuses().lock().unwrap_or_else(|e| e.into_inner()).get_mut(name) {
        st.state = "failed"; // so connect() does not take it for one already starting
        st.tries = 0;
    }
    connect(s).await;
    status()
}

/// Call `<server>__<tool>` with `arguments`; the result is the MCP server's own
/// (`content`, `isError`). A server that is not up is given one try to start first.
pub async fn call(name: &str, tool: Option<&str>, arguments: Value) -> Result<Value> {
    let (server, rest) = name.split_once("__").ok_or_else(|| anyhow!("not an MCP tool: {name}"))?;
    let s = configured().into_iter().find(|s| s.name == server).ok_or_else(|| anyhow!("no MCP server named {server} on this computer"))?;
    let up = clients().lock().await.get(server).cloned();
    let c = match up {
        Some(c) if c.alive().await => c,
        _ => {
            // On its own: a call that is stopped meanwhile does not leave it half started.
            let _ = tokio::spawn(connect(s)).await;
            match clients().lock().await.get(server).cloned() {
                Some(c) => c,
                None => {
                    let why = statuses().lock().unwrap_or_else(|e| e.into_inner()).get(server).and_then(|s| s.error.clone());
                    bail!("{}", why.unwrap_or_else(|| format!("{server} is not running")));
                }
            }
        }
    };
    c.request("tools/call", json!({ "name": tool.unwrap_or(rest), "arguments": arguments })).await
}

// ---- the servers already set up for Claude's own apps ---------------------------------

/// The servers in a Claude config (`mcpServers` of Claude Desktop's
/// claude_desktop_config.json or Claude Code's ~/.claude.json), and the names of those
/// this app cannot run (remote or SSE servers).
pub fn from_claude_config(v: &Value) -> (Vec<ServerConfig>, Vec<String>) {
    let (mut out, mut skipped) = (Vec::new(), Vec::new());
    let Some(all) = v["mcpServers"].as_object() else { return (out, skipped) };
    for (name, s) in all {
        let env: HashMap<String, String> =
            s["env"].as_object().map(|e| e.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect()).unwrap_or_default();
        if let Some(cmd) = s["command"].as_str() {
            let mut line = quote(cmd);
            for a in s["args"].as_array().into_iter().flatten().filter_map(|a| a.as_str()) {
                line.push(' ');
                line.push_str(&quote(a));
            }
            out.push(ServerConfig { name: name.clone(), command: Some(line), url: None, env });
        } else if let Some(url) = s["url"].as_str().filter(|u| is_local(u) && s["type"].as_str() != Some("sse")) {
            out.push(ServerConfig { name: name.clone(), command: None, url: Some(url.to_string()), env });
        } else {
            skipped.push(name.clone());
        }
    }
    (out, skipped)
}

/// One word of a command line, quoted for the shell it will run in when it needs it.
fn quote(s: &str) -> String {
    let plain = !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,\\".contains(c));
    if plain {
        s.to_string()
    } else if cfg!(windows) {
        format!("\"{}\"", s.replace('"', "\\\""))
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

fn is_local(url: &str) -> bool {
    url.starts_with("http://127.0.0.1") || url.starts_with("http://localhost") || url.starts_with("http://[::1]")
}

/// The servers set up in Claude Desktop and Claude Code on this computer, merged by
/// name: `{ servers, skipped, found }` (found: the config files read).
pub fn import_official() -> Value {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(std::path::PathBuf::from).unwrap_or_default();
    let desktop = if cfg!(windows) {
        std::env::var_os("APPDATA").map(std::path::PathBuf::from).unwrap_or_default().join("Claude")
    } else if cfg!(target_os = "macos") {
        home.join("Library/Application Support/Claude")
    } else {
        home.join(".config/Claude")
    }
    .join("claude_desktop_config.json");
    let (mut servers, mut skipped, mut found) = (Vec::<ServerConfig>::new(), Vec::new(), Vec::new());
    for path in [desktop, home.join(".claude.json")] {
        let Some(v) = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { continue };
        found.push(path.display().to_string());
        // Claude Code also keeps servers per project folder.
        let mut configs = vec![v.clone()];
        configs.extend(v["projects"].as_object().into_iter().flat_map(|p| p.values().cloned()));
        let (s, k) = configs.iter().map(from_claude_config).fold((vec![], vec![]), |(mut a, mut b), (s, k)| {
            a.extend(s);
            b.extend(k);
            (a, b)
        });
        for one in s {
            if !servers.iter().any(|x| x.name == one.name) {
                servers.push(one);
            }
        }
        for k in k {
            if !skipped.contains(&k) {
                skipped.push(k);
            }
        }
    }
    json!({ "servers": servers, "skipped": skipped, "found": found })
}

/// PATH with the usual install places of MCP launchers added (Homebrew, ~/.local/bin,
/// cargo, bun, volta).
#[cfg(not(windows))]
fn fuller_path() -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    let mut dirs: Vec<String> = std::env::var("PATH").unwrap_or_default().split(':').filter(|d| !d.is_empty()).map(String::from).collect();
    for d in ["/opt/homebrew/bin", "/usr/local/bin", "~/.local/bin", "~/.cargo/bin", "~/.bun/bin", "~/.volta/bin", "/usr/bin", "/bin"] {
        let d = d.replace('~', &home);
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    dirs.join(":")
}

#[allow(clippy::large_enum_variant)] // a handful, one per configured server
enum Transport {
    Stdio {
        stdin: Mutex<tokio::process::ChildStdin>,
        child: Mutex<tokio::process::Child>,
        waiting: Arc<std::sync::Mutex<HashMap<u64, oneshot::Sender<Value>>>>,
        errors: Arc<std::sync::Mutex<VecDeque<String>>>,
    },
    Http {
        url: String,
        session: Mutex<Option<String>>,
    },
}

struct Client {
    config: ServerConfig,
    transport: Transport,
    next: AtomicU64,
}

impl Client {
    async fn start(config: ServerConfig) -> Result<Client> {
        let transport = if let Some(line) = &config.command {
            #[cfg(windows)]
            let mut cmd = {
                // cmd.exe parses its own command line: hand it over as typed, without
                // the backslash-quote escaping that Rust applies to ordinary arguments.
                let mut c = tokio::process::Command::new("cmd");
                c.raw_arg(format!("/S /C \"{line}\""));
                c
            };
            #[cfg(not(windows))]
            let mut cmd = {
                let mut c = tokio::process::Command::new("sh");
                c.args(["-c", line]);
                // An app started from the Dock or Finder gets a bare PATH: add the
                // places npx, uvx and friends are usually installed.
                c.env("PATH", fuller_path());
                c
            };
            cmd.envs(&config.env);
            cmd.stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .kill_on_drop(true);
            #[cfg(windows)]
            {
                // No console window flashing up for the server process.
                cmd.creation_flags(crate::CREATE_NO_WINDOW);
            }
            let mut child = cmd.spawn().with_context(|| format!("starting MCP server {}", config.name))?;
            let stdin = child.stdin.take().context("no stdin")?;
            let stdout = child.stdout.take().context("no stdout")?;
            // The last lines the server wrote to stderr: why it failed to start.
            let errors: Arc<std::sync::Mutex<VecDeque<String>>> = Default::default();
            if let Some(stderr) = child.stderr.take() {
                let e = errors.clone();
                tokio::spawn(async move {
                    let mut lines = BufReader::new(stderr).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        let mut e = e.lock().unwrap_or_else(|e| e.into_inner());
                        e.push_back(line.chars().take(300).collect());
                        if e.len() > 8 {
                            e.pop_front();
                        }
                    }
                });
            }
            let waiting: Arc<std::sync::Mutex<HashMap<u64, oneshot::Sender<Value>>>> = Default::default();
            let w = waiting.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                    if let Some(id) = v["id"].as_u64() {
                        if v.get("method").is_none() {
                            if let Some(tx) = w.lock().unwrap_or_else(|e| e.into_inner()).remove(&id) {
                                let _ = tx.send(v);
                            }
                        }
                    }
                }
                // The server is gone: whoever waits for an answer hears so at once.
                w.lock().unwrap_or_else(|e| e.into_inner()).clear();
            });
            Transport::Stdio { stdin: Mutex::new(stdin), child: Mutex::new(child), waiting, errors }
        } else {
            let url = config.url.clone().unwrap_or_default();
            if !is_local(&url) {
                bail!("only local MCP endpoints (http://127.0.0.1…, http://localhost…) are supported");
            }
            Transport::Http { url, session: Mutex::new(None) }
        };
        let c = Client { config, transport, next: AtomicU64::new(1) };
        let hello = c.request(
            "initialize",
            json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "c2ly-device", "version": "1" } }),
        );
        let started = match tokio::time::timeout(START_TIMEOUT, hello).await {
            Ok(r) => r.map(|_| ()),
            Err(_) => Err(anyhow!("{} did not start in {} s", c.config.name, START_TIMEOUT.as_secs())),
        };
        if let Err(e) = started {
            if let Transport::Stdio { errors, .. } = &c.transport {
                tokio::time::sleep(Duration::from_millis(200)).await; // its last words
                let said: Vec<String> = errors.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect();
                if !said.is_empty() {
                    bail!("{e}\n{}", said.join("\n"));
                }
            }
            return Err(e);
        }
        c.notify("notifications/initialized").await?;
        Ok(c)
    }

    async fn alive(&self) -> bool {
        match &self.transport {
            Transport::Stdio { child, .. } => matches!(child.lock().await.try_wait(), Ok(None)),
            Transport::Http { .. } => true,
        }
    }

    async fn notify(&self, method: &str) -> Result<()> {
        let msg = json!({ "jsonrpc": "2.0", "method": method });
        match &self.transport {
            Transport::Stdio { stdin, .. } => {
                let mut s = stdin.lock().await;
                s.write_all(format!("{msg}\n").as_bytes()).await?;
                s.flush().await?;
            }
            Transport::Http { .. } => {
                let _ = self.http(&msg, None).await;
            }
        }
        Ok(())
    }

    /// A `tools/call` goes out only while the server that asked for it is there (see
    /// `kept::begin`): its turn may come long after it was asked for.
    async fn request(&self, method: &str, params: Value) -> Result<Value> {
        let acts = method == "tools/call";
        if acts {
            crate::kept::begin().await;
        }
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let msg = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let reply = match &self.transport {
            Transport::Stdio { stdin, waiting, .. } => {
                let (tx, rx) = oneshot::channel();
                waiting.lock().unwrap_or_else(|e| e.into_inner()).insert(id, tx);
                loop {
                    let mut s = stdin.lock().await;
                    if acts && !crate::kept::on_line() {
                        drop(s); // others may use the server while this one waits
                        crate::kept::begin().await;
                        continue;
                    }
                    s.write_all(format!("{msg}\n").as_bytes()).await?;
                    s.flush().await?;
                    break;
                }
                tokio::time::timeout(CALL_TIMEOUT, rx)
                    .await
                    .map_err(|_| anyhow!("{} did not answer {method} in time", self.config.name))?
                    .map_err(|_| anyhow!("{} stopped", self.config.name))?
            }
            Transport::Http { .. } => tokio::time::timeout(CALL_TIMEOUT, self.http(&msg, Some(id)))
                .await
                .map_err(|_| anyhow!("{} did not answer {method} in time", self.config.name))??,
        };
        if let Some(e) = reply.get("error") {
            bail!("{}: {}", self.config.name, e["message"].as_str().unwrap_or(&e.to_string()));
        }
        Ok(reply["result"].clone())
    }

    /// One POST to a local streamable-HTTP MCP endpoint; the answer comes as JSON or as
    /// server-sent events. Plain HTTP/1.1 on loopback, so no client library is needed.
    async fn http(&self, msg: &Value, id: Option<u64>) -> Result<Value> {
        let Transport::Http { url, session } = &self.transport else { unreachable!() };
        let rest = url.strip_prefix("http://").unwrap_or(url);
        let (host, path) = rest.split_once('/').map(|(h, p)| (h, format!("/{p}"))).unwrap_or((rest, "/".into()));
        let addr = if host.contains(':') && !host.ends_with(']') { host.to_string() } else { format!("{host}:80") };
        let (mut stream, sid) = loop {
            let stream = tokio::net::TcpStream::connect(&addr).await.with_context(|| format!("connecting to {url}"))?;
            let sid = session.lock().await.clone();
            if msg["method"] != "tools/call" || crate::kept::on_line() {
                break (stream, sid);
            }
            drop(stream); // it would be closed for idleness
            crate::kept::begin().await;
        };
        let body = msg.to_string();
        let mut req = format!(
            "POST {path} HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nMCP-Protocol-Version: 2025-06-18\r\nContent-Length: {}\r\nConnection: close\r\n",
            body.len()
        );
        if let Some(s) = sid {
            req.push_str(&format!("Mcp-Session-Id: {s}\r\n"));
        }
        req.push_str("\r\n");
        req.push_str(&body);
        stream.write_all(req.as_bytes()).await?;
        let mut reader = BufReader::new(stream);
        let mut status = String::new();
        reader.read_line(&mut status).await?;
        let code: u16 = status.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        let (mut chunked, mut length, mut sse) = (false, None::<usize>, false);
        loop {
            let mut h = String::new();
            if reader.read_line(&mut h).await? == 0 || h == "\r\n" {
                break;
            }
            let (k, v) = h.split_once(':').map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string())).unwrap_or_default();
            match k.as_str() {
                "transfer-encoding" => chunked = v.to_ascii_lowercase().contains("chunked"),
                "content-length" => length = v.parse().ok(),
                "content-type" => sse = v.contains("text/event-stream"),
                "mcp-session-id" => *session.lock().await = Some(v),
                _ => {}
            }
        }
        if id.is_none() {
            return Ok(Value::Null); // a notification: 202, nothing to read
        }
        if !(200..300).contains(&code) {
            bail!("{url} answered {}", status.trim());
        }
        // Read the body (chunks undone) until the answer to `id` shows up.
        let mut raw = Vec::new();
        let mut text = String::new();
        loop {
            if chunked {
                let mut size = String::new();
                if reader.read_line(&mut size).await? == 0 {
                    break;
                }
                let n = usize::from_str_radix(size.trim().split(';').next().unwrap_or("0"), 16).unwrap_or(0);
                if n == 0 {
                    break;
                }
                let mut chunk = vec![0; n + 2];
                reader.read_exact(&mut chunk).await?;
                raw.extend_from_slice(&chunk[..n]);
            } else if let Some(n) = length {
                let mut all = vec![0; n];
                reader.read_exact(&mut all).await?;
                raw = all;
                text = String::from_utf8_lossy(&raw).to_string();
                break;
            } else {
                let mut buf = [0u8; 8192];
                let n = reader.read(&mut buf).await?;
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&buf[..n]);
            }
            text = String::from_utf8_lossy(&raw).to_string();
            if sse && find_sse(&text, id).is_some() {
                break;
            }
        }
        if sse {
            find_sse(&text, id).ok_or_else(|| anyhow!("{url} sent no answer"))
        } else {
            Ok(serde_json::from_str(text.trim())?)
        }
    }
}

/// The JSON-RPC answer to `id` among server-sent events' `data:` lines.
fn find_sse(text: &str, id: Option<u64>) -> Option<Value> {
    text.lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
        .find(|v| v["id"].as_u64() == id && v.get("method").is_none())
}

#[cfg(test)]
mod tests {
    use super::*;

    // The configured list and the failure memory are global: tests that use them take turns.
    static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[test]
    fn sse_answers_are_found_by_id() {
        let t = "event: message\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}\n\ndata: {\"jsonrpc\":\"2.0\",\"id\":3,\"result\":{\"ok\":1}}\n\n";
        assert_eq!(find_sse(t, Some(3)).unwrap()["result"]["ok"], 1);
        assert!(find_sse(t, Some(4)).is_none());
        assert_eq!(tool_part("unity mcp!"), "unitymcp");
    }

    /// A stdio MCP server written in a few lines of Python: list, call, names.
    #[tokio::test]
    async fn stdio_servers_are_listed_and_called() {
        let _turn = TURN.lock().await;
        let py = if cfg!(windows) { "python" } else { "python3" };
        if std::process::Command::new(py).arg("--version").output().is_err() {
            return; // no Python here
        }
        let dir = crate::test_tmp::TestDir::new("c2ly-mcp");
        let script = dir.join("srv.py");
        std::fs::write(
            &script,
            r#"import sys, json
for line in sys.stdin:
    m = json.loads(line)
    if "id" not in m: continue
    if m["method"] == "initialize": r = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "t"}}
    elif m["method"] == "tools/list": r = {"tools": [{"name": "echo", "description": "Echo", "inputSchema": {"type": "object"}}]}
    elif m["method"] == "tools/call": r = {"content": [{"type": "text", "text": "got " + m["params"]["arguments"]["x"]}]}
    else: r = {}
    print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r}), flush=True)
"#,
        )
        .unwrap();
        configure(vec![ServerConfig { name: "unity".into(), command: Some(format!("{py} \"{}\"", script.display())), ..Default::default() }]).await;
        // A busy computer takes longer to start Python than a conversation waits for a server.
        for _ in 0..300 {
            if status()[0]["state"] != "connecting" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let l = list().await;
        assert_eq!(l["tools"][0]["name"], "unity__echo", "{l} {}", status());
        let r = call("unity__echo", Some("echo"), json!({ "x": "hi" })).await.unwrap();
        assert_eq!(r["content"][0]["text"], "got hi");
        configure(vec![]).await;
    }

    #[tokio::test]
    async fn a_server_that_is_down_never_holds_up_a_conversation() {
        let _turn = TURN.lock().await;
        let s = ServerConfig { name: "ghost".into(), command: Some("/definitely/not/a/program".into()), ..Default::default() };
        configure(vec![s.clone()]).await;
        let t = Instant::now();
        let l = list().await;
        assert!(t.elapsed() < LIST_WAIT + Duration::from_secs(1));
        assert_eq!(l["tools"].as_array().unwrap().len(), 0);
        assert_eq!(l["errors"].as_array().unwrap().len(), 0, "a down server is not reported into the conversation");
        let st = status();
        assert_eq!(st[0]["state"], "failed", "{st}");
        assert!(st[0]["error"].as_str().is_some_and(|e| !e.is_empty()), "{st}");
        assert!(call("ghost__x", None, json!({})).await.is_err());
        configure(vec![]).await;
        assert_eq!(status().as_array().unwrap().len(), 0);
    }

    /// An MCP server over stdio. It notes each `tools/call`, and answers `initialize` once
    /// the file `ready` is there.
    const NOTING: &str = r#"import sys, json, os, time
at = sys.argv[1]
for line in sys.stdin:
    m = json.loads(line)
    if "id" not in m: continue
    r = {}
    if m["method"] == "initialize":
        while not os.path.exists(at + "/ready"): time.sleep(0.02)
        r = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "t"}}
    elif m["method"] == "tools/list": r = {"tools": []}
    elif m["method"] == "tools/call": open(at + "/calls", "a").write(m["params"]["arguments"]["x"] + "\n")
    print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r}), flush=True)
"#;

    /// The same over HTTP; gives its address.
    async fn noting_over_http(dir: std::path::PathBuf) -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/mcp", l.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((s, _)) = l.accept().await {
                let dir = dir.clone();
                tokio::spawn(async move {
                    let (mut s, mut len) = (BufReader::new(s), 0);
                    loop {
                        let mut h = String::new();
                        if s.read_line(&mut h).await.unwrap() == 0 {
                            return;
                        }
                        if let Some(n) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                            len = n.trim().parse().unwrap();
                        }
                        if h == "\r\n" {
                            break;
                        }
                    }
                    let mut body = vec![0; len];
                    s.read_exact(&mut body).await.unwrap();
                    let m: Value = serde_json::from_slice(&body).unwrap();
                    while m["method"] == "initialize" && !dir.join("ready").exists() {
                        tokio::time::sleep(Duration::from_millis(20)).await;
                    }
                    if m["method"] == "tools/call" {
                        use std::io::Write;
                        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("calls")).unwrap();
                        writeln!(f, "{}", m["params"]["arguments"]["x"].as_str().unwrap()).unwrap();
                    }
                    let r = json!({ "jsonrpc": "2.0", "id": m["id"], "result": {} }).to_string();
                    let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{r}", r.len()).as_bytes()).await;
                });
            }
        });
        url
    }

    /// The line drops before the call is looked at, while its server starts, or while it
    /// queues for the server: nothing is handed over until the call is wanted again, and
    /// it is in nobody's way meanwhile.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_call_is_handed_over_only_while_somebody_waits_for_it() {
        let _turn = TURN.lock().await;
        let pause = |ms| tokio::time::sleep(Duration::from_millis(ms));
        for (over, dropped, then) in ["stdio", "http"].into_iter().flat_map(|over| {
            ["at once", "starting", "queued"].into_iter().flat_map(move |d| ["stopped", "left", "wanted"].map(move |t| (over, d, t)))
        }) {
            let how = format!("{over}, {dropped}, {then}");
            let dir = crate::test_tmp::TestDir::new("c2ly-mcp-line");
            let handed = |x: &str| std::fs::read_to_string(dir.join("calls")).unwrap_or_default().lines().filter(|l| *l == x).count();
            std::fs::write(dir.join("srv.py"), NOTING).unwrap();
            let mut config = ServerConfig { name: "unity".into(), ..Default::default() };
            match over {
                "stdio" => config.command = Some(format!("python3 \"{0}/srv.py\" \"{0}\"", dir.display())),
                _ => config.url = Some(noting_over_http(dir.to_path_buf()).await),
            }
            let ready = || std::fs::write(dir.join("ready"), "").unwrap();
            ready();
            configure(vec![config]).await;
            list().await; // it is up

            let kept = Arc::new(crate::kept::Kept::default());
            let host = Arc::new(crate::device::DeviceHost::new(dir.to_path_buf()));
            let req = c2ly_protocol::RpcRequest {
                id: 1,
                method: "mcp/call".into(),
                params: json!({ "name": "unity__do", "tool": "do", "arguments": { "x": "A" }, "call": "a", "tag": "a", "of": "s", "turn": "t" }),
            };
            match dropped {
                "at once" => {
                    kept.start(&host, req.clone());
                    kept.line_lost(); // before its task ran at all
                }
                "starting" => {
                    // It went away, and is slow to come back.
                    std::fs::remove_file(dir.join("ready")).unwrap();
                    clients().lock().await.remove("unity");
                    kept.start(&host, req.clone());
                    pause(300).await;
                    kept.line_lost();
                    ready();
                }
                _ => {
                    let c = clients().lock().await["unity"].clone();
                    match &c.transport {
                        Transport::Stdio { stdin, .. } => {
                            let _busy = stdin.lock().await;
                            kept.start(&host, req.clone());
                            pause(300).await;
                            kept.line_lost();
                        }
                        Transport::Http { session, .. } => {
                            let _busy = session.lock().await;
                            kept.start(&host, req.clone());
                            pause(300).await;
                            kept.line_lost();
                        }
                    }
                }
            }
            pause(300).await;
            let other = tokio::time::timeout(Duration::from_secs(8), call("unity__do", None, json!({ "x": "B" }))).await;
            other.unwrap_or_else(|_| panic!("{how}: another call was held up")).unwrap();
            pause(200).await;
            assert_eq!((handed("A"), handed("B")), (0, 1), "{how}: without a line");

            let sweep = tokio::spawn({
                let kept = kept.clone();
                async move { kept.sweep().await }
            });
            kept.line_up();
            match then {
                "stopped" => kept.stop(&["a"]),
                "left" => pause(crate::kept::UNASKED.as_millis() as u64 + 1000).await,
                _ => kept.start(&host, req),
            }
            let (answer, _) = kept.answer("a", 2).await;
            pause(300).await;
            match then {
                "stopped" => assert_eq!(answer.error.as_ref().map(|e| e.code), Some(-2), "{how}: {:?}", answer.error),
                "left" => assert_eq!(answer.error.map(|e| e.code), Some(c2ly_protocol::CALL_NOT_KEPT), "{how}"),
                _ => assert!(answer.error.is_none(), "{how}: {:?}", answer.error),
            }
            assert_eq!(handed("A"), usize::from(then == "wanted"), "{how}");
            sweep.abort();
            configure(vec![]).await;
        }
    }

    #[tokio::test]
    async fn an_empty_command_is_not_a_server() {
        let _turn = TURN.lock().await;
        configure(vec![ServerConfig { name: "unity".into(), command: Some("  ".into()), ..Default::default() }]).await;
        assert_eq!(status().as_array().unwrap().len(), 0);
        assert_eq!(list().await["tools"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn retries_slow_down_but_not_forever() {
        assert_eq!(backoff(1), Duration::from_secs(30));
        assert_eq!(backoff(2), Duration::from_secs(60));
        assert_eq!(backoff(30), RETRY_MAX);
    }

    #[test]
    fn claude_configs_are_read() {
        let v = json!({ "mcpServers": {
            "unity": { "command": "npx", "args": ["-y", "unity-mcp", "--project", "My Game"], "env": { "TOKEN": "x" } },
            "local": { "type": "http", "url": "http://127.0.0.1:8080/mcp" },
            "remote": { "type": "http", "url": "https://mcp.example.com/mcp" },
        }});
        let (s, skipped) = from_claude_config(&v);
        let unity = s.iter().find(|s| s.name == "unity").unwrap();
        let q = if cfg!(windows) { "\"My Game\"" } else { "'My Game'" };
        assert_eq!(unity.command.as_deref(), Some(format!("npx -y unity-mcp --project {q}").as_str()));
        assert_eq!(unity.env["TOKEN"], "x");
        assert_eq!(s.iter().find(|s| s.name == "local").unwrap().url.as_deref(), Some("http://127.0.0.1:8080/mcp"));
        assert_eq!(skipped, vec!["remote".to_string()]);
    }
}
