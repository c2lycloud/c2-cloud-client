//! Wire protocol + transport multiplexing shared by client and server.
//!
//! M1 scope: one WebSocket connection carries two independent logical planes —
//! a **control plane** (login/sessions/chat; here Hello/Welcome/Echo) and a
//! **device plane** (server → client reverse calls; here Ping/Pong). Each outgoing
//! WebSocket *binary* frame is `[plane: u8][json payload]`, so the single socket is
//! demultiplexed into per-plane channels. A hand-rolled minimal multiplexer keeps M1
//! dependency-light and legible; yamux or QUIC streams can replace it later without
//! touching the message types.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Wire protocol version. Client and server MUST agree (checked at `Hello`).
/// Same-commit builds on both ends are non-negotiable — see README.
/// v2 (M4): passkey-style challenge/response login replaces the bare `Hello`.
pub const PROTOCOL_VERSION: u16 = 2;

/// Plane id prefixed to every multiplexed frame.
pub const PLANE_CONTROL: u8 = 0;
pub const PLANE_DEVICE: u8 = 1;

// ---- Control plane -------------------------------------------------------------

fn is_zero(n: &u32) -> bool {
    *n == 0
}

fn is_none_or_empty(s: &Option<String>) -> bool {
    s.as_deref().map_or(true, str::is_empty)
}

fn deserialize_non_empty_opt<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(deserializer)?.filter(|s| !s.is_empty()))
}

/// Control-plane frames the client sends. M4 login is a challenge/response:
/// `Hello` (identity + optional invite) → server `Challenge` → client `Proof`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ClientMsg {
    Hello {
        proto: u16,
        /// Fingerprint of `public_key` (hex of the Ed25519 verifying key).
        device_id: String,
        /// Base64 Ed25519 public key this device authenticates with.
        public_key: String,
        /// Present only when redeeming an invite to register a new device.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        invite: Option<String>,
        /// The computer's name, so the console can tell devices apart.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        /// The owner connected by hand (not an automatic reconnect): if their employee
        /// is online on another computer, that one is signed out instead of this one
        /// being refused.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        takeover: bool,
        /// A new employee joining with a seat card: the name they go by.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        member_name: Option<String>,
        /// This client reads compressed frames (see `transport`); absent from older ones.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        zip: bool,
        /// A random value the server signs with its certificate's key (see
        /// `Challenge.proof`): the server proves who it is whatever way the link came
        /// (the second way, through 443, is verified by a public certificate only).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        server_nonce: Option<String>,
    },
    /// Base64 Ed25519 signature over the server's challenge nonce.
    Proof { signature: String },
    Echo { text: String },
    /// The device owner's message: to `session`, or to a new conversation when `None`.
    ChatSend {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<String>,
        text: String,
        /// Model for this conversation from now on (an alias such as `sonnet`, or a full
        /// id); `None`: the account's default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        /// low | medium | high | xhigh | max; `None`: the model's default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
        /// Images sent with the message (pasted or dropped screenshots).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        images: Vec<Attachment>,
        /// The project folder on this computer the conversation works in (for a new
        /// conversation, or to move one); `None`: as before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        folder: Option<String>,
        /// Plan mode from this message on: Claude only looks around, then presents a
        /// plan for approval before it changes anything. `None`: as before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plan: Option<bool>,
        /// C2 Cloud, for a new conversation: where it runs. `computer`: on this computer
        /// with its tools, as in C2 (it needs the computer on); anything else or `None`:
        /// in the owner's cloud container. Fixed once the conversation exists.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        place: Option<String>,
        /// C2 Cloud: from this message on, Claude asks the owner (a card: allow / deny)
        /// before anything that changes something in the container. `None`: as before.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ask: Option<bool>,
        /// C2 Cloud, for a new conversation in the cloud container: the assistant it runs
        /// with (`codex`); `None` or `claude`: Claude Code. Fixed once the conversation
        /// exists; refused when the server does not offer that assistant.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
        /// The app's own id for this message: the server answers a `ChatEvent` of kind
        /// `accepted` with it as soon as it has the message, and takes the same id only
        /// once (an app that did not hear the answer sends it again after reconnecting).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// Start again from one of the owner's own messages: a new conversation that
    /// remembers everything up to the mark `at` (the `mark` event before that message;
    /// `None`: from the very start) and begins with `text`. The old conversation stays.
    ChatRewind {
        session: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<String>,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effort: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        images: Vec<Attachment>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plan: Option<bool>,
    },
    /// The owner's answer to a question card or a plan Claude is waiting on (`id` from
    /// the `question` / `plan` event): `{"answers": {question: answer}}` for questions,
    /// `{"approve": bool, "feedback": text}` for a plan.
    ChatAnswer { session: String, id: String, answer: Value },
    /// A card key the owner entered to extend their account (answered with `CardResult`).
    RedeemCard { code: String },
    /// Turn one of the account's points into the next calendar month (answered with
    /// `CardResult`). One at a time: only once the current month has ended.
    RedeemMonth,
    /// Interrupt the running turn of a conversation.
    ChatStop { session: String },
    /// Restate the draft of a message so that Claude does it right the first time:
    /// a quick model, with the conversation's recent turns for context, fills in the
    /// goal, the scope and the wanted output, and nothing the owner did not say.
    /// Answered with a `ChatEvent` of kind `refined` whose text is a JSON object
    /// `{verdict, text}`: `clear` (the draft is fine as it is; `text` empty),
    /// `rewritten` (`text` is the restated draft), `missing` (`text` is the draft
    /// with `[…]` blanks for what the owner must still say) or `failed` (`text`
    /// says why). The owner sees the result and decides what to send.
    ChatRefine {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<String>,
        text: String,
    },
    /// This device's conversations (answered with `ChatSessions`).
    ChatList,
    /// A code that pairs a phone with this account, shown as a QR code;
    /// answered with a `mobile_pair` chat event.
    MobilePair,
    /// Move one of the owner's conversations to the archive, or back.
    ChatArchive { session: String, archived: bool },
    /// Give one of the owner's conversations a new title.
    ChatRename { session: String, title: String },
    /// Delete one of the owner's conversations and its transcript (not while it runs).
    ChatDelete { session: String },
    /// Move this account to a new computer (answered with a `ChatEvent` of kind
    /// `transfer_code`: JSON {code, text}); this computer is disabled once the new one
    /// signs in with it.
    TransferStart,
    /// A new sign-in code for this account, for when the old one may have leaked (answered
    /// with a `ChatEvent` of kind `login_code`: JSON {code, text}): the account's older
    /// codes stop working at once; this computer stays signed in.
    LoginCodeNew,
    /// The shop's plans and this employee's latest orders (answered with a `ChatEvent` of
    /// kind `shop`: JSON {plans, orders}).
    ShopGet,
    /// The free resets of the employee's Claude limits that Anthropic granted (answered
    /// with a `ChatEvent` of kind `limit_resets`: JSON status; `fresh` skips the cache).
    LimitResets {
        #[serde(default)]
        fresh: bool,
    },
    /// Use one of those resets (answered with a `ChatEvent` of kind `limit_resets`:
    /// JSON status with `used`: {result, reason, left}).
    LimitResetUse { grant_id: String },
    /// Multi-agent stage 1: the employee's tasks between assistants (hand-overs with
    /// `ask_agent` and assistants called by name), newest first; with `session`, only the
    /// ones that conversation started. Answered with a `ChatEvent` of kind `agent_tasks`:
    /// JSON `{session, tasks: [{id, kind, parent, child, agent, review, depth, state, said,
    /// error, started, ended}]}`; `state` is starting, running, done, failed, stopped or
    /// lost (cut off by a server restart).
    AgentTasks {
        #[serde(default)]
        session: Option<String>,
    },
    /// Take up again a task the server restart cut off (`lost`): the doer's own conversation is told to go on, under the same task id. Answered with a `ChatEvent` of kind `agent_task_resumed` (the task as JSON) or `error`.
    AgentTaskResume { id: String },
    /// V2-604 3b: the employee's own company quota, read only: balance, what running steps
    /// hold, pending-verification amounts, the latest statement lines and their setting
    /// (answered with a `ChatEvent` of kind `company_quota`: JSON `{proto: 2, request_id?,
    /// allowed, balance_micro, available_micro, held_micro, running_held_micro, unknown_micro,
    /// balance, available, held, running_held, unknown, holds, lines, …}` or, when turning off
    /// while disabled, `{proto: 2, request_id?, allowed: false, closed: true,
    /// company_quota_unavailable: true}`; or kind `company_quota_error`:
    /// JSON `{proto: 2, request_id?, message}`).
    CompanyQuotaGet {
        #[serde(
            default,
            skip_serializing_if = "is_none_or_empty",
            deserialize_with = "deserialize_non_empty_opt"
        )]
        request_id: Option<String>,
    },
    /// Their own setting "allow the company quota" (on by default); off, no new company-quota
    /// calls start (calls that have already started processing still settle). Answered like
    /// `CompanyQuotaGet` (including a `closed` reply when company quota is disabled and
    /// `allowed: false`, or `company_quota_error`: JSON `{proto: 2, request_id?, message}`).
    CompanyQuotaSet {
        allowed: bool,
        #[serde(
            default,
            skip_serializing_if = "is_none_or_empty",
            deserialize_with = "deserialize_non_empty_opt"
        )]
        request_id: Option<String>,
    },
    /// Window only. Accept one step's company quota offer.
    CompanyQuotaAccept {
        offer_id: String,
        #[serde(
            default,
            skip_serializing_if = "is_none_or_empty",
            deserialize_with = "deserialize_non_empty_opt"
        )]
        request_id: Option<String>,
    },
    /// Window only. Decline one step's company quota offer.
    CompanyQuotaDecline {
        offer_id: String,
        #[serde(
            default,
            skip_serializing_if = "is_none_or_empty",
            deserialize_with = "deserialize_non_empty_opt"
        )]
        request_id: Option<String>,
    },
    /// A backup of the employee's own conversations for this computer: sent back as
    /// `ChatEvent`s of kind `lbackup_chunk`, JSON {name, seq, data (base64), last, size},
    /// or one of kind `lbackup_error`.
    LocalBackup,
    /// That backup is now in the computer's backup folder (for the console).
    LocalBackupDone { name: String, size: u64 },
    /// C2 Cloud: all of the customer's own data in one file to keep (conversations,
    /// memory, instructions, settings; never the Claude sign-in): sent back as
    /// `ChatEvent`s of kind `export_chunk`, JSON {name, seq, data (base64), last, size},
    /// or one of kind `export_error`.
    ExportMine {
        /// With the work folder (`~/c2ly-work`), at most 1 GB.
        #[serde(default)]
        work: bool,
    },
    /// C2 Cloud: a part of an export file the customer brings back (from this app), in
    /// order; the last starts the import (answered with a `ChatEvent` of kind
    /// `import_done`, JSON of what was added, or `import_error`). Their data only: never
    /// a sign-in, nothing the administrator locked, their own instructions kept.
    ImportChunk { id: String, seq: u32, data: String, last: bool },
    /// A part of a backup from this computer, to put back the conversations of it that
    /// exist no more (the last part starts it; answered with a `ChatEvent` of kind
    /// `lrestore_done`: JSON {restored, present, transcripts}, or `lrestore_error`).
    LocalRestoreChunk { id: String, seq: u32, data: String, last: bool },
    /// Order a plan (answered with a `ChatEvent` of kind `shop` once placed).
    ShopOrder {
        plan: String,
        #[serde(default)]
        note: String,
    },
    /// A problem report from the owner: what happened, and the app's recent log
    /// (answered with a `ChatEvent` of kind `report_ok`, its number as the text).
    Report {
        text: String,
        #[serde(default)]
        log: String,
        #[serde(default)]
        version: String,
        #[serde(default)]
        os: String,
    },
    /// Conversations of the owner's whose messages contain `q` (answered with `ChatSearchHits`).
    ChatSearch { q: String },
    /// Delete every conversation of the owner's own (their right of erasure); those
    /// with a turn running are kept. Answered with a `ChatEvent` of kind `deleted_all`
    /// whose text is "<deleted> <kept>".
    ChatDeleteAll,
    /// A page of a conversation's stored transcript (answered with `ChatHistory`): the
    /// most recent entries, or those before entry `before`.
    ChatHistory {
        session: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<i64>,
    },
    /// The whole stored transcript of a conversation for an export: answered with every
    /// `ChatHistory` page at once, newest page first, without waiting to be asked for
    /// each (the last has `more: false`).
    ChatExport { session: String },
    /// A conversation's full record as Claude Code keeps it (its JSONL: thinking, tool
    /// inputs and results included), answered with `ChatTranscript` parts in order.
    ChatTranscript { session: String },
    /// The owner's Claude Code settings on the server (answered with `Settings`).
    SettingsGet,
    /// Change some of them: a key set to `null` goes back to the CLI's default.
    SettingsSet { values: Value },
    /// The owner's global instructions, their user CLAUDE.md (answered with `Instructions`).
    InstructionsGet,
    InstructionsSet { text: String },
    /// What Claude Code remembers in the customer's home (C2 Cloud): answered with `Memory`.
    /// A read-only link to one of the owner's conversations (`on`), or its end; answered
    /// with a `share` event whose text is the link ("" once ended).
    ChatShare { session: String, on: bool },
    MemoryGet,
    /// Rewrite one memory file, or remove it (`text` none).
    MemorySet { project: String, name: String, #[serde(default)] text: Option<String> },
    /// The owner's subscription sign-in on the server (answered with `Account`).
    AccountGet,
    /// Start signing in: the server answers with the authorization link.
    AccountLogin,
    /// The code the authorization page showed, to finish signing in.
    AccountCode { code: String },
    AccountLogout,
    /// Sign in with a long-lived token made on the server, in the owner's own home
    /// (`claude setup-token`): answered with the link, then finished by `AccountCode`.
    AccountTokenLogin,
    /// Sign in with a token the owner already has; it is kept only in their home.
    AccountToken { token: String },
    /// C2 Cloud: the other assistants this server offers and whether the owner is signed
    /// in to each (answered with `Agents`).
    AgentsGet,
    /// Start signing in to one, with the owner's own account: `Agents` comes back with a
    /// link and a one-time code for their own browser, and again once it is done. An
    /// assistant whose page shows the code instead (`login.paste`): sent again with it.
    AgentLogin { agent: String, #[serde(default, skip_serializing_if = "Option::is_none")] code: Option<String> },
    AgentLogout { agent: String },
    /// C2 Cloud: make (or start) this customer's own container on the server.
    CloudGet,
    /// C2 Cloud: the plugins installed in the owner's home, and those of Claude Code's
    /// official directory that match `q` (the first of them for no `q`).
    PluginsGet {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        q: String,
    },
    /// Install a plugin of the official directory (`name@anthropic-plugin-directory`).
    PluginInstall { id: String },
    PluginRemove { id: String },
    /// One part of a file for the owner's cloud container, in order (`seq` from 0), with
    /// the part's SHA-256 (`sum`, hex); `name` and `size` (of the whole file) come with
    /// the first part. Each part is answered with a `ChatEvent` of kind `file_part`
    /// (JSON {id, seq}), the last with `file_done` (JSON {id, name, path, size}), a refusal with `file_error` (JSON {id, error}); the next part is sent
    /// once the one before is answered.
    FilePut {
        id: String,
        seq: u32,
        data: String,
        sum: String,
        #[serde(default)]
        last: bool,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        name: String,
        #[serde(default)]
        size: u64,
    },
    /// Give up a file that is on its way.
    FileCancel { id: String },
    /// C2 Cloud: one of the owner's finished conversations moves to this computer. The
    /// server makes a package of it and marks it as on its way; answered with a
    /// `ChatEvent` of kind `conv_ready` (JSON {session, size, digest}: the package's size
    /// and SHA-256), or `conv_error` (JSON {session, error}). Not while a turn runs in it.
    ConvMove { session: String },
    /// One part of that package, from `offset`: answered with `conv_data` (JSON
    /// {session, offset, data, sum, last, size}), or `conv_error`.
    ConvGet {
        session: String,
        #[serde(default)]
        offset: u64,
    },
    /// This computer holds the package with this SHA-256, written to disk: the server
    /// compares it with the package it made and only then removes the conversation.
    /// Answered with `conv_cleared` (JSON {session}), or `conv_error`, in which case
    /// nothing was removed.
    ConvStored { session: String, digest: String },
    /// The move is given up: the conversation stays on the server.
    ConvCancel { session: String },
    /// One part of a package coming back, at `offset`, with the part's SHA-256. Only a
    /// conversation that left this server for this owner, and only the very package
    /// that left. Answered with `conv_part` (JSON {session, next}: where the next part
    /// starts), with `conv_back` (JSON {session}) once the conversation is on the server
    /// again, or with `conv_error`.
    ConvPut {
        session: String,
        #[serde(default)]
        offset: u64,
        data: String,
        sum: String,
        #[serde(default)]
        last: bool,
    },
    /// C2 Cloud: what is in a folder of the work folder of the owner's container (`path`
    /// beneath it, "" for the folder itself). Answered with a `ChatEvent` of kind
    /// `file_list` (JSON {id, path, entries: [{name, dir, size, at}], more}), or
    /// `file_error` (JSON {id, error}).
    FileList {
        id: String,
        #[serde(default)]
        path: String,
    },
    /// C2 Cloud: one part of a file of that work folder, from `offset`. Answered with a
    /// `ChatEvent` of kind `file_data` (JSON {id, offset, data, sum, last, size, at}:
    /// base64, the part's SHA-256, the whole file's size and when it was last written),
    /// or `file_error`. The app asks for the next part once it has this one, so nothing
    /// is kept here between two parts.
    FileGet {
        id: String,
        path: String,
        #[serde(default)]
        offset: u64,
    },
    /// C2 Cloud: remove a file of that work folder, or a folder with all in it (the
    /// customer asked for it in the files panel, after a confirmation). Answered with a
    /// `ChatEvent` of kind `file_removed` (JSON {id, path, dir}), or `file_error`.
    FileRemove {
        id: String,
        path: String,
    },
    /// C2 Cloud: a command the customer typed themself (`!` in the composer), run with a
    /// shell in their own container, in the work folder; two minutes at most, one at a
    /// time. Answered with a `ChatEvent` of kind `shell_done`: JSON {id, code, out,
    /// timed_out, cut} (both outputs together; the middle of a long one left out), or
    /// {id, error} when it never ran.
    /// C2 Cloud: undo one of Claude's file changes in a cloud conversation (`step`: the
    /// tool call's id): the file as it was before, or gone if the step made it. Answered
    /// with a `ChatEvent` of kind `undo_done` {id, step, path, done}, or `undo_error`
    /// {id, step, error}.
    CloudUndo { id: String, session: String, step: String },
    /// C2 Cloud: the account's subscription (answered with a `ChatEvent` of kind
    /// `sub_state`: JSON {expires_at, ends_on, days_left, can_renew, why_not, orders}).
    SubGet,
    /// C2 Cloud: a renewal link for the window to open (kind `sub_renew` {url}, or
    /// `sub_error` {error}). The link is the account's for 15 minutes: never logged.
    SubRenew {
        #[serde(default)]
        lang: String,
        /// The page lists only the plans bigger than the account's (an upgrade).
        #[serde(default)]
        up: bool,
    },
    /// C2 Cloud: a short-lived link to one of the account's invoices (kind `inv_open`
    /// {number, url}, or `sub_error`).
    InvoiceOpen { number: String },
    /// C2 Cloud support tickets: the account's list (kind `tk_list` {on, tickets}), one
    /// thread (kind `tk_thread` {ticket, msgs}), a new one with its first message, a
    /// reply, closing one. Errors come as kind `tk_error` {error}.
    TicketList,
    TicketGet { ticket: i64 },
    TicketNew { subject: String, text: String },
    TicketReply { ticket: i64, text: String },
    TicketClose { ticket: i64 },
    ShellRun {
        id: String,
        command: String,
    },
    /// C2 Cloud's terminal mode: the official Claude Code full screen, running in the
    /// account's container. Opens a new terminal (`term` empty; on the conversation
    /// `session`, if given) or attaches to one of the account's (`term`). Answered with
    /// `term_opened` {id, term, session} then `term_out` {term, data (base64)}, … and
    /// `term_exit` {term, code}; or `term_error` {id, error}.
    TermOpen {
        id: String,
        #[serde(default)]
        term: String,
        #[serde(default)]
        session: String,
        cols: u16,
        rows: u16,
    },
    /// Keys typed (as the terminal sends them).
    TermInput { term: String, data: String },
    TermResize { term: String, cols: u16, rows: u16 },
    /// End Claude Code in that terminal.
    TermClose { term: String },
    /// The account's terminals that are running (`term_list` {terms}).
    TermList,
    /// Issue a one-time short pairing code (10 min TTL) for a terminal-only companion
    /// device (`c2ly-client pair <code>`). Answered with a `ChatEvent` of kind
    /// `companion_pair`: JSON `{code, text?, until}`.
    CompanionPairStart,
    /// List this account's terminal companion devices (`companion_list`: JSON
    /// `{companions: [{device_id, label, created_at, last_seen, online}]}`).
    CompanionList,
    /// Revoke one of this account's terminal companion devices immediately (disconnects it
    /// and prevents further logins). Answered with updated `companion_list`.
    CompanionRevoke { device_id: String },
    /// C2 Cloud: one connection to a port of the account's own container (what the
    /// customer started there, listening on its loopback), for the app's listener on
    /// 127.0.0.1 of the customer's computer. Answered with `port_opened` {id, stream,
    /// port}, then `port_data` {stream, data (base64)}, … and `port_closed` {stream,
    /// error?}; or `port_error` {id, error}.
    PortOpen { id: String, port: u16 },
    /// Bytes for the port (base64). An unknown stream is answered with `port_closed`.
    PortData { stream: String, data: String },
    /// The app's side of the stream has closed.
    PortClose { stream: String },
    /// The button the administrator put on the account page was clicked: the
    /// administrators are told who (answered with a `ChatEvent` of kind `account_ask_ok`).
    AccountAsk,
    /// A server joining the control server as a node (M10): first with the one-time
    /// `join_token`, afterwards with the `secret` it was given.
    NodeHello {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        secret: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        join_token: Option<String>,
        version: String,
    },
    /// A node's answer to a `NodeRequest`.
    NodeResponse { id: u64, status: u16, body: String },
    /// A node's load, every half minute.
    NodeStats { stats: Value },
}

/// Control-plane frames the server sends.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ServerMsg {
    /// Nonce the client must sign with its device key to prove key possession.
    Challenge {
        nonce: String,
        /// The server's certificate (base64 DER): the one the device pins.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cert: Option<String>,
        /// Base64 signature, by that certificate's key, of `server_proof_message`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        proof: Option<String>,
    },
    Welcome {
        proto: u16,
        server: String,
        session_id: String,
        /// The employee this device signs in as, for the app to show.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        member: Option<String>,
        /// Both ends compress large frames from now on (the client asked with `zip`).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        zip: bool,
        /// When the challenge came early (`early=1`): the server's proof, as `Challenge`
        /// would have carried it, since the app's nonce came only with its Hello.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cert: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        proof: Option<String>,
    },
    Echo { text: String },
    Error { message: String },
    /// This device's own model spend, sent after login and after each session. Older
    /// clients ignore control frames once logged in, so adding it needs no version bump.
    Usage {
        /// The last 5 hours (newer servers).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        five_hours: Option<UsageSummary>,
        today: UsageSummary,
        week: UsageSummary,
        month: UsageSummary,
        /// This device's spending cap per rolling 24 h in USD, if one applies.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        budget_usd: Option<f64>,
        /// When the 5-hour window runs out at the pace of the last hour, if before it
        /// resets (unix seconds).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        forecast: Option<i64>,
        /// When the 5-hour window lasts until it resets at that pace: how full it is then
        /// (percent).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        forecast_pct: Option<f64>,
        /// Set while the whole service is locked: why, and when it reopens if known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        locked: Option<String>,
        /// This device's subscription windows as last reported, and when.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        quota: Vec<QuotaWindow>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        quota_at: Option<i64>,
        /// Until when the employee's account is valid (unix seconds); none: no end.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expires_at: Option<i64>,
        /// Months the employee still has to redeem (points), when the account has an end.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        points: Option<i64>,
        /// Whether the next month is taken from the points by itself when this one ends.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        auto_renew: Option<bool>,
        /// The account's permanent number, shown in the app.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        /// Conversations run in the owner's cloud container (C2 Cloud): files are sent
        /// there, not named by their path on this computer.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        cloud: bool,
        /// C2 Cloud: after how many idle minutes the app moves a finished conversation
        /// to this computer by itself (0: never by itself).
        #[serde(default, skip_serializing_if = "is_zero")]
        move_min: u32,
        /// The owner's id on this server: what the app keeps their conversations under
        /// on this computer, apart from another account's.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        me: String,
        /// The ids the owner had on another server before their account was brought
        /// here: conversations the app keeps under one of them are theirs here now.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        former: Vec<String>,
    },
    /// The answer to `RedeemCard`: whether it worked, why not, and the account's new end.
    CardResult {
        ok: bool,
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expires_at: Option<i64>,
    },
    /// A release notice relayed by the server: the manifest's exact JSON text and its
    /// detached Ed25519 signature by the release key. The client verifies it against the
    /// key compiled into it and never installs anything itself.
    Release { manifest: String, signature: String },
    /// One thing that happened in a conversation, as it happens. `kind` is `user`,
    /// `delta` (streamed reply text, not stored), `text` (a finished reply block),
    /// `tool_call`, `tool_result`, `tool_error`, `compaction`, `status` (`running` /
    /// `idle` in `text`), `created` (a new conversation's id) or `error`.
    ChatEvent { session: String, kind: String, text: String },
    ChatSessions { sessions: Vec<ChatSessionInfo> },
    /// The answer to `ChatSearch`: for each matching conversation, a snippet around the
    /// latest match.
    ChatSearchHits { q: String, hits: Vec<ChatHit> },
    Settings { values: Value },
    Instructions { text: String },
    /// The control server accepts a node; `secret` only on the first join, `public_url`
    /// when the control server gave the node a name.
    NodeWelcome {
        node_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        secret: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        public_url: Option<String>,
        /// The node's number among the company's servers (the control server is 1).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        no: Option<i64>,
    },
    /// The control server's console calling a node's admin API through the link.
    NodeRequest { id: u64, method: String, path: String, body: String },
    /// `logged_in`, `method`, `subscription`, `email`; `login_url` while a sign-in waits
    /// for its code; `notice` for what just happened.
    Account { state: Value },
    /// C2 Cloud: the customer's container (`on`, `container`, `running`, `folder`).
    Cloud { state: Value },
    /// C2 Cloud: the owner's plugins (`installed`, `found`, `total`, `q`, `notice`).
    Plugins { state: Value },
    /// C2 Cloud: the other assistants (`on`, `agents: [{id, name, signed_in, login?:
    /// {url, code, expires_at}, usage?: {windows: [{name, group?, used_pct, resets_at}],
    /// plan?, at}}]`): `usage` is what the customer's own account there has used.
    Agents { state: Value },
    /// Claude Code's memory files: `{files: [{project, name, size, modified, text}]}`.
    Memory { state: Value },
    /// `more`: older entries exist (ask again with `before` = the first entry's id);
    /// `before` echoes the request, so a page of older entries is told apart.
    ChatHistory {
        session: String,
        events: Vec<ChatRecord>,
        #[serde(default)]
        more: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        before: Option<i64>,
    },
    /// One part of a conversation's full record (`ChatTranscript`): the parts, joined in
    /// the order they come, are the JSONL; `done` marks the last.
    ChatTranscript { session: String, text: String, done: bool },
    /// What the administrator allows this device, sent after login and whenever it
    /// changes. `network: false` cuts the agent's commands off the network.
    Policy { network: bool },
    /// Where devices should reach this server (its public name) and the certificate
    /// to pin, sent after login; an app connected some other way (an old address
    /// forwarded here) saves it for its next connection.
    Endpoint {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pin: Option<String>,
        /// A second way in, through port 443 (wss://name/link), for networks that let
        /// nothing else out; verified by the name's public certificate (older apps ignore
        /// it).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        alt: Option<String>,
    },
}

/// One window of a subscription's quota: `five_hour`, `seven_day`, or a weekly window
/// per model; `utilization` in percent, `resets_at` in unix seconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QuotaWindow {
    pub name: String,
    pub utilization: f64,
    pub resets_at: i64,
}

/// An image attached to a message: `image/png|jpeg|gif|webp`, base64 data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    pub media_type: String,
    pub data: String,
}

/// A conversation in the device's list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatHit {
    pub session: String,
    pub snippet: String,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatSessionInfo {
    pub id: String,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
    /// A turn is in progress right now.
    pub running: bool,
    /// The computer it works on (its last message came from), as the console names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// The shared project it belongs to (name and id), if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    /// The project folder on the computer it works on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Put away in the archive by its owner.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    /// C2 Cloud: it runs on its owner's computer, not in their cloud container.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on_computer: bool,
    /// It waits for its owner: `question`, `plan` or `approve` (an action to allow).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<String>,
    /// C2 Cloud: the assistant it runs with when that is not Claude Code (`codex`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

/// One stored transcript entry (same kinds as `ChatEvent`, without the live ones).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatRecord {
    #[serde(default)]
    pub id: i64,
    pub at: i64,
    pub kind: String,
    pub text: String,
}

/// Token and cost totals over a span of model requests. `cost_usd` is an estimate from
/// list prices; requests on a model with no known price add tokens but no cost.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageSummary {
    pub requests: i64,
    pub input: i64,
    pub cache_write: i64,
    pub cache_read: i64,
    pub output: i64,
    pub compactions: i64,
    pub cost_usd: f64,
}

// ---- Device plane (reverse: server initiates) ----------------------------------

/// Device-plane calls the **server** makes down to the client. In M2 these grow into
/// exec / fs / image operations run on the user's machine; M1 proves the direction
/// with a ping.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum DeviceCall {
    Ping { nonce: u64 },
}

/// The client's replies on the device plane (M1 ping/pong; superseded by the RPC types
/// below from M2, kept for reference).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum DeviceReply {
    Pong { nonce: u64 },
}

// ---- Device-plane RPC (M2): an MCP-shaped tool server living on the client --------
//
// The server sends `RpcRequest`s down the device plane; the client runs them against
// the local machine and answers with `RpcResponse`. Methods mirror MCP core:
// `initialize`, `tools/list`, and `tools/call` (whose params are `{name, arguments}`).

/// A request the server makes to the client's device host. `id` correlates the reply.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcRequest {
    pub id: u64,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

/// The client's reply. Exactly one of `result` / `error` is set.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcResponse {
    pub id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

// ---- Transport multiplexer -----------------------------------------------------

pub mod transport {
    //! Splits one WebSocket into two plane channels. Each WS binary frame is
    //! `[plane][payload]`. A writer task drains an mpsc queue to the socket; a reader
    //! task routes incoming frames to the control or device channel by their plane
    //! byte.
    //!
    //! Heartbeat: the writer sends a WS ping every `interval`, and the reader gives up on
    //! the connection when nothing at all (frame, ping or pong) has arrived for `timeout`.
    //! Both plane channels then close, so whoever waits on them sees the peer as gone —
    //! a half-open TCP connection no longer holds a device's session slot forever. The
    //! peer needs no new code: WebSocket stacks answer pings on their own.
    //!
    //! Compression: once both ends have said they read it (Hello/Welcome `zip`), a frame
    //! of 1 KB or more is sent deflated when that makes it smaller, its plane byte
    //! carrying `ZIPPED`. The reader always understands such frames, so it never matters
    //! which end switches first; an older peer is simply never sent one. Inflating stops
    //! at `MAX_FRAME`, so a small frame cannot unpack into memory without end.
    //!
    //! Probe: `MuxSender::probe` (the network has just changed) pings at once and gives
    //! the peer `PROBE` to answer, instead of the heartbeat's whole timeout.

    use super::{PLANE_CONTROL, PLANE_DEVICE};
    use futures_util::{Sink, SinkExt, Stream, StreamExt};
    use serde::de::DeserializeOwned;
    use serde::Serialize;
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;
    use tokio::sync::{mpsc, Notify};
    use tokio_tungstenite::tungstenite::{Error as WsError, Message};

    /// The plane byte's flag for a deflated payload.
    pub const ZIPPED: u8 = 0x80;
    /// Smaller frames go as they are (compressing them gains next to nothing).
    const ZIP_FROM: usize = 1024;
    /// The most a compressed frame may unpack to.
    pub const MAX_FRAME: u64 = 64 * 1024 * 1024;
    /// How long a probed peer has to answer.
    pub const PROBE: Duration = Duration::from_secs(6);
    /// The largest frame a peer that has not logged in yet may send (a Hello with its
    /// invite and name is under 2 KB).
    pub const PRE_LOGIN_FRAME: usize = 64 * 1024;
    /// Frames of bulk transfers (backups, exports, file parts) waiting at once: they go
    /// only when nothing interactive is waiting, so typing never queues behind them.
    const BULK_QUEUE: usize = 2;

    fn deflate(data: &[u8]) -> Option<Vec<u8>> {
        let mut z = flate2::write::DeflateEncoder::new(Vec::with_capacity(data.len() / 3), flate2::Compression::fast());
        z.write_all(data).ok()?;
        z.finish().ok()
    }

    fn inflate(data: &[u8]) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        flate2::read::DeflateDecoder::new(data).take(MAX_FRAME + 1).read_to_end(&mut out).ok()?;
        (out.len() as u64 <= MAX_FRAME).then_some(out)
    }

    /// A frame as it goes on the wire: the plane byte, then the payload, deflated when
    /// `zip` is on, the payload large enough, and the result smaller.
    pub fn frame(plane: u8, payload: &[u8], zip: bool) -> Vec<u8> {
        if zip && payload.len() >= ZIP_FROM {
            if let Some(z) = deflate(payload).filter(|z| z.len() + 16 < payload.len()) {
                let mut f = Vec::with_capacity(1 + z.len());
                f.push(plane | ZIPPED);
                f.extend_from_slice(&z);
                return f;
            }
        }
        let mut f = Vec::with_capacity(1 + payload.len());
        f.push(plane);
        f.extend_from_slice(payload);
        f
    }

    /// (plane, payload) of a frame off the wire; None for a compressed one that does
    /// not unpack (or unpacks too large).
    pub fn unframe(buf: &[u8]) -> Option<(u8, Vec<u8>)> {
        let (&first, rest) = buf.split_first()?;
        if first & ZIPPED != 0 {
            Some((first & !ZIPPED, inflate(rest)?))
        } else {
            Some((first, rest.to_vec()))
        }
    }

    /// How often to ping, and how long silence may last before the peer counts as gone.
    #[derive(Clone, Copy, Debug)]
    pub struct Heartbeat {
        pub interval: Duration,
        pub timeout: Duration,
    }

    impl Default for Heartbeat {
        fn default() -> Self {
            Self { interval: Duration::from_secs(15), timeout: Duration::from_secs(45) }
        }
    }

    /// Clonable handle for sending on any plane.
    #[derive(Clone)]
    pub struct MuxSender {
        out: mpsc::Sender<(u8, Vec<u8>)>,
        bulk: mpsc::Sender<(u8, Vec<u8>)>,
        zip: Arc<AtomicBool>,
        probe: Arc<Notify>,
        authed: Arc<AtomicBool>,
    }

    impl MuxSender {
        /// Compress large frames from now on (both ends have said they read them).
        pub fn set_zip(&self, on: bool) {
            self.zip.store(on, Ordering::SeqCst);
        }
        /// Check the link now: ping, and count the peer as gone if nothing comes back
        /// within `PROBE`.
        pub fn probe(&self) {
            self.probe.notify_one();
        }

        /// The peer has logged in: lift the limits a stranger's frames are held to
        /// (see `mux_guarded`).
        pub fn set_authed(&self) {
            self.authed.store(true, Ordering::SeqCst);
        }
        /// Whether the link has ended (its writer is gone).
        pub fn is_closed(&self) -> bool {
            self.out.is_closed()
        }

        pub async fn send(&self, plane: u8, payload: Vec<u8>) -> anyhow::Result<()> {
            self.out
                .send((plane, payload))
                .await
                .map_err(|_| anyhow::anyhow!("mux writer closed"))
        }

        pub async fn send_json<T: Serialize>(&self, plane: u8, value: &T) -> anyhow::Result<()> {
            self.send(plane, serde_json::to_vec(value)?).await
        }

        /// A frame of a bulk transfer: sent only when no interactive frame is waiting,
        /// with at most `BULK_QUEUE` of them queued, so a backup or an export never
        /// delays typing, the terminal or the chat. Frames of one transfer keep their
        /// order (and an error that ends a transfer should go the same way, after its
        /// parts).
        pub async fn send_bulk(&self, plane: u8, payload: Vec<u8>) -> anyhow::Result<()> {
            self.bulk
                .send((plane, payload))
                .await
                .map_err(|_| anyhow::anyhow!("mux writer closed"))
        }

        pub async fn send_bulk_json<T: Serialize>(&self, plane: u8, value: &T) -> anyhow::Result<()> {
            self.send_bulk(plane, serde_json::to_vec(value)?).await
        }
    }

    /// The receiving half of one plane.
    pub type PlaneRx = mpsc::Receiver<Vec<u8>>;

    /// When bytes last came in on a link's socket: a peer sending one large frame slowly
    /// is alive the whole time, though no whole message has arrived yet.
    #[derive(Clone)]
    pub struct Activity {
        base: tokio::time::Instant,
        last_ms: Arc<std::sync::atomic::AtomicU64>,
        /// Whether the link has logged in (the mux's `set_authed`); until then the bytes
        /// read count against `pre_cap` (`watched_capped`), so a stranger cannot make the
        /// server take in one huge message before the frame checks can see it.
        open: Arc<AtomicBool>,
        pre_read: Arc<std::sync::atomic::AtomicU64>,
        pre_cap: u64,
    }

    impl Activity {
        fn mark(&self) {
            self.last_ms.store(self.base.elapsed().as_millis() as u64, Ordering::Relaxed);
        }
        fn last(&self) -> tokio::time::Instant {
            self.base + Duration::from_millis(self.last_ms.load(Ordering::Relaxed))
        }
    }

    /// A socket whose reads are noted (see `Activity`); wrap it before TLS.
    pub struct Watched<S> {
        inner: S,
        act: Activity,
    }

    /// Wrap a socket so that every byte read counts as the peer being alive.
    pub fn watched<S>(inner: S) -> (Watched<S>, Activity) {
        watched_capped(inner, u64::MAX)
    }

    /// `watched`, and until the link logs in at most `pre_cap` bytes are read from the
    /// socket: past that the read fails and the link ends (the server's listeners).
    pub fn watched_capped<S>(inner: S, pre_cap: u64) -> (Watched<S>, Activity) {
        let act = Activity {
            base: tokio::time::Instant::now(),
            last_ms: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            open: Arc::new(AtomicBool::new(false)),
            pre_read: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            pre_cap,
        };
        (Watched { inner, act: act.clone() }, act)
    }

    impl<S: tokio::io::AsyncRead + Unpin> tokio::io::AsyncRead for Watched<S> {
        fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
            let before = buf.filled().len();
            let r = std::pin::Pin::new(&mut self.inner).poll_read(cx, buf);
            if matches!(r, std::task::Poll::Ready(Ok(()))) && buf.filled().len() > before {
                self.act.mark();
                if !self.act.open.load(Ordering::SeqCst) {
                    let n = (buf.filled().len() - before) as u64;
                    if self.act.pre_read.fetch_add(n, Ordering::SeqCst) + n > self.act.pre_cap {
                        return std::task::Poll::Ready(Err(std::io::Error::other("too much data before logging in")));
                    }
                }
            }
            r
        }
    }

    impl<S: tokio::io::AsyncWrite + Unpin> tokio::io::AsyncWrite for Watched<S> {
        fn poll_write(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
            std::pin::Pin::new(&mut self.inner).poll_write(cx, buf)
        }
        fn poll_flush(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
            std::pin::Pin::new(&mut self.inner).poll_flush(cx)
        }
        fn poll_shutdown(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
            std::pin::Pin::new(&mut self.inner).poll_shutdown(cx)
        }
    }

    /// The largest binary message `WsBytes` sends (a TLS record is at most ~16.7 KB).
    pub const WS_BYTES_CHUNK: usize = 32 * 1024;

    /// A WebSocket used as a plain byte stream: each write goes out as binary messages,
    /// reads give the bytes of the binary messages in order (text, ping and pong are
    /// skipped; a close or the end is the end of the stream). The way through 443 runs
    /// the server's own pinned TLS over this, so whoever ends the outer TLS (Caddy, or
    /// anyone holding a public certificate for the name) sees only that TLS.
    pub struct WsBytes<S> {
        ws: S,
        pending: Vec<u8>,
        at: usize,
    }

    impl<S> WsBytes<S> {
        pub fn new(ws: S) -> Self {
            WsBytes { ws, pending: Vec::new(), at: 0 }
        }
    }

    fn io_err(e: WsError) -> std::io::Error {
        std::io::Error::new(std::io::ErrorKind::Other, e)
    }

    impl<S> tokio::io::AsyncRead for WsBytes<S>
    where
        S: Stream<Item = Result<Message, WsError>> + Sink<Message, Error = WsError> + Unpin,
    {
        fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
            use std::task::Poll;
            // Whatever is still waiting to go out goes first (a peer waiting for it would
            // otherwise never answer).
            if let Poll::Ready(Err(e)) = std::pin::Pin::new(&mut self.ws).poll_flush(cx) {
                return Poll::Ready(Err(io_err(e)));
            }
            loop {
                if self.at < self.pending.len() {
                    let n = buf.remaining().min(self.pending.len() - self.at);
                    let at = self.at;
                    buf.put_slice(&self.pending[at..at + n]);
                    self.at += n;
                    return Poll::Ready(Ok(()));
                }
                match std::pin::Pin::new(&mut self.ws).poll_next(cx) {
                    Poll::Pending => return Poll::Pending,
                    Poll::Ready(None) | Poll::Ready(Some(Ok(Message::Close(_)))) => return Poll::Ready(Ok(())),
                    Poll::Ready(Some(Err(e))) => return Poll::Ready(Err(io_err(e))),
                    Poll::Ready(Some(Ok(Message::Binary(b)))) => {
                        self.pending = b;
                        self.at = 0;
                    }
                    Poll::Ready(Some(Ok(_))) => {}
                }
            }
        }
    }

    impl<S> tokio::io::AsyncWrite for WsBytes<S>
    where
        S: Sink<Message, Error = WsError> + Unpin,
    {
        fn poll_write(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buf: &[u8]) -> std::task::Poll<std::io::Result<usize>> {
            use std::task::Poll;
            if buf.is_empty() {
                return Poll::Ready(Ok(0));
            }
            match std::pin::Pin::new(&mut self.ws).poll_ready(cx) {
                Poll::Pending => return Poll::Pending,
                Poll::Ready(Err(e)) => return Poll::Ready(Err(io_err(e))),
                Poll::Ready(Ok(())) => {}
            }
            let n = buf.len().min(WS_BYTES_CHUNK);
            std::pin::Pin::new(&mut self.ws).start_send(Message::Binary(buf[..n].to_vec())).map_err(io_err)?;
            // Out at once: the layer above (TLS) does not always flush after writing (its
            // handshake's last flight, the request after it), and a message left in the
            // WebSocket's buffer would wait for ever. What the socket cannot take now
            // goes with the next write or read.
            if let Poll::Ready(Err(e)) = std::pin::Pin::new(&mut self.ws).poll_flush(cx) {
                return Poll::Ready(Err(io_err(e)));
            }
            Poll::Ready(Ok(n))
        }
        fn poll_flush(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
            std::pin::Pin::new(&mut self.ws).poll_flush(cx).map_err(io_err)
        }
        fn poll_shutdown(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
            std::pin::Pin::new(&mut self.ws).poll_close(cx).map_err(io_err)
        }
    }

    /// Wraps a WebSocket (`Stream + Sink` of `Message`) and returns a sender plus the
    /// control and device receive channels. Spawns a writer and a reader task.
    pub fn mux<S>(ws: S) -> (MuxSender, PlaneRx, PlaneRx)
    where
        S: Stream<Item = Result<Message, WsError>> + Sink<Message> + Unpin + Send + 'static,
    {
        mux_with(ws, Heartbeat::default())
    }

    /// `mux` for the accepting end of a link from someone not known yet (the server's
    /// listener): until `set_authed`, a compressed frame, a frame on the device plane
    /// or one over `PRE_LOGIN_FRAME` ends the link, so a stranger cannot make the server
    /// unpack or queue much before logging in.
    pub fn mux_guarded<S>(ws: S) -> (MuxSender, PlaneRx, PlaneRx)
    where
        S: Stream<Item = Result<Message, WsError>> + Sink<Message> + Unpin + Send + 'static,
    {
        mux_inner(ws, Heartbeat::default(), false, None)
    }

    /// `mux_guarded`, counting the peer alive by the bytes its socket gives (`watched`).
    pub fn mux_guarded_watched<S>(ws: S, act: Activity) -> (MuxSender, PlaneRx, PlaneRx)
    where
        S: Stream<Item = Result<Message, WsError>> + Sink<Message> + Unpin + Send + 'static,
    {
        mux_inner(ws, Heartbeat::default(), false, Some(act))
    }

    /// `mux`, counting the peer alive by the bytes its socket gives (`watched`).
    pub fn mux_watched<S>(ws: S, act: Activity) -> (MuxSender, PlaneRx, PlaneRx)
    where
        S: Stream<Item = Result<Message, WsError>> + Sink<Message> + Unpin + Send + 'static,
    {
        mux_inner(ws, Heartbeat::default(), true, Some(act))
    }

    /// `mux` with an explicit heartbeat.
    pub fn mux_with<S>(ws: S, hb: Heartbeat) -> (MuxSender, PlaneRx, PlaneRx)
    where
        S: Stream<Item = Result<Message, WsError>> + Sink<Message> + Unpin + Send + 'static,
    {
        mux_inner(ws, hb, true, None)
    }

    fn mux_inner<S>(ws: S, hb: Heartbeat, authed: bool, activity: Option<Activity>) -> (MuxSender, PlaneRx, PlaneRx)
    where
        S: Stream<Item = Result<Message, WsError>> + Sink<Message> + Unpin + Send + 'static,
    {
        let (mut sink, mut stream) = ws.split();
        let (out_tx, mut out_rx) = mpsc::channel::<(u8, Vec<u8>)>(64);
        let (bulk_tx, mut bulk_rx) = mpsc::channel::<(u8, Vec<u8>)>(BULK_QUEUE);
        let (ctl_tx, ctl_rx) = mpsc::channel::<Vec<u8>>(16);
        let (dev_tx, dev_rx) = mpsc::channel::<Vec<u8>>(32);
        let zip = Arc::new(AtomicBool::new(false));
        let probe = Arc::new(Notify::new());
        // With a watched socket the login state is the socket's too (its pre-login cap).
        let authed = match &activity {
            Some(a) => {
                a.open.store(authed, Ordering::SeqCst);
                a.open.clone()
            }
            None => Arc::new(AtomicBool::new(authed)),
        };
        // The writer tells the reader a probe ping went out (its answer is now due soon).
        let probing = Arc::new(Notify::new());
        // The reader tells the writer the link is dead: the writer stops at once, even in
        // the middle of a frame, and closes the socket, so nothing waits on a dead link.
        let dead = Arc::new(Notify::new());
        // And the other way: a writer that gave up (it could not send) ends the reader, so
        // the link is over at once at both ends.
        let gone = Arc::new(Notify::new());
        // When the last probe went out (ns since `base`) and whether any inbound frame
        // arrived after the probe started: an answer that came before the reader heard of
        // the probe still counts, without millisecond-truncation races at startup or bursts.
        let base = tokio::time::Instant::now();
        let probe_sent = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let probe_answered = Arc::new(AtomicBool::new(false));

        // Writer: queues -> socket, plus a ping every interval (and one per probe).
        // Interactive frames first; a bulk frame only when none is waiting.
        let (wzip, wprobe, wprobing, wdead, wgone, wsent, wanswered) = (zip.clone(), probe.clone(), probing.clone(), dead.clone(), gone.clone(), probe_sent.clone(), probe_answered.clone());
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(hb.interval);
            tick.tick().await; // the first tick is immediate; start pinging one interval in
            let mut bulk_open = true;
            loop {
                // A probe goes before anything queued: it asks whether the link is alive now.
                let (msg, probing_now) = tokio::select! {
                    biased;
                    _ = wdead.notified() => break,
                    _ = wprobe.notified() => (Message::Ping(b"probe".to_vec()), true),
                    next = out_rx.recv() => match next {
                        Some((plane, payload)) => (Message::Binary(frame(plane, &payload, wzip.load(Ordering::SeqCst))), false),
                        None => break,
                    },
                    _ = tick.tick() => (Message::Ping(Vec::new()), false),
                    next = bulk_rx.recv(), if bulk_open => match next {
                        Some((plane, payload)) => (Message::Binary(frame(plane, &payload, wzip.load(Ordering::SeqCst))), false),
                        None => { bulk_open = false; continue }
                    },
                };
                if probing_now {
                    wanswered.store(false, Ordering::SeqCst);
                    wsent.store(base.elapsed().as_nanos() as u64, Ordering::SeqCst);
                }
                let send = sink.send(msg);
                tokio::pin!(send);
                let sent = tokio::select! {
                    r = &mut send => r.is_ok(),
                    _ = wdead.notified() => false,
                    // Asked to probe while a frame will not go out: a link that cannot
                    // take a frame within a probe's time is as good as dead.
                    _ = async { wprobe.notified().await; tokio::time::sleep(PROBE).await } => false,
                };
                if !sent {
                    break;
                }
                // The answer is due from when the probe went out, not from when it was asked.
                if probing_now {
                    wprobing.notify_one();
                }
            }
            // Whatever waits to send on this link learns at once that it is gone.
            wgone.notify_one();
            out_rx.close();
            bulk_rx.close();
            let _ = tokio::time::timeout(Duration::from_secs(2), sink.close()).await;
        });

        // Reader: socket -> per-plane channel, until the socket ends or goes silent.
        let rauthed = authed.clone();
        let rprobe_sent = probe_sent.clone();
        tokio::spawn(async move {
            let mut deadline = tokio::time::Instant::now() + hb.timeout;
            // While a probe waits for its answer: when it went out.
            let mut probing_since: Option<tokio::time::Instant> = None;
            loop {
                let msg = tokio::select! {
                    m = stream.next() => match m {
                        Some(Ok(m)) => m,
                        _ => break,
                    },
                    _ = tokio::time::sleep_until(deadline) => {
                        // Silent past the timeout: gone, unless bytes are still coming
                        // (one large frame, slowly) — counted on the socket itself.
                        if let Some(a) = &activity {
                            let last = a.last();
                            match probing_since {
                                Some(p) if last > p => { probing_since = None; deadline = last + hb.timeout; continue; }
                                Some(_) => break,
                                None if last + hb.timeout > tokio::time::Instant::now() => { deadline = last + hb.timeout; continue; }
                                None => {}
                            }
                        }
                        break;
                    }
                    _ = gone.notified() => break, // the writer could not send: the link is over
                    _ = probing.notified() => {
                        // Already answered (something came after the probe went out): alive.
                        if !probe_answered.load(Ordering::SeqCst) {
                            let sent = rprobe_sent.load(Ordering::SeqCst);
                            deadline = deadline.min(tokio::time::Instant::now() + PROBE);
                            probing_since = Some(base + Duration::from_nanos(sent));
                        }
                        continue;
                    }
                };
                deadline = tokio::time::Instant::now() + hb.timeout;
                probing_since = None;
                probe_answered.store(true, Ordering::SeqCst);
                match msg {
                    Message::Binary(buf) if !buf.is_empty() => {
                        // Before login: small, plain, control-plane frames only.
                        if !rauthed.load(Ordering::SeqCst) && (buf.len() > PRE_LOGIN_FRAME || buf[0] & ZIPPED != 0 || buf[0] != PLANE_CONTROL) {
                            break;
                        }
                        let Some((plane, payload)) = unframe(&buf) else { break }; // not ours: end the link
                        let tx = match plane {
                            PLANE_CONTROL => &ctl_tx,
                            PLANE_DEVICE => &dev_tx,
                            _ => continue, // unknown plane: ignore
                        };
                        if tx.send(payload).await.is_err() {
                            break;
                        }
                    }
                    Message::Close(_) => break,
                    _ => {} // ping/pong/text: arriving at all is what keeps the link alive
                }
            }
            dead.notify_one();
        });

        (MuxSender { out: out_tx, bulk: bulk_tx, zip, probe, authed }, ctl_rx, dev_rx)
    }

    /// Awaits and decodes the next JSON frame on a plane.
    pub async fn recv_json<T: DeserializeOwned>(rx: &mut PlaneRx) -> anyhow::Result<T> {
        let buf = rx
            .recv()
            .await
            .ok_or_else(|| anyhow::anyhow!("plane closed before a frame arrived"))?;
        Ok(serde_json::from_slice(&buf)?)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use tokio_tungstenite::{accept_async, client_async};

        fn fast() -> Heartbeat {
            Heartbeat { interval: Duration::from_millis(40), timeout: Duration::from_millis(150) }
        }

        #[tokio::test]
        async fn a_silent_peer_is_dropped_and_a_live_one_kept() {
            // Live: both ends run the mux, so pings are answered and the link survives
            // many timeouts' worth of idle time.
            let (a, b) = tokio::io::duplex(64 * 1024);
            let (srv, cli) = tokio::join!(accept_async(a), client_async("ws://t/", b));
            let (_stx, mut sctl, _sdev) = mux_with(srv.unwrap(), fast());
            let (_ctx, _cctl, _cdev) = mux_with(cli.unwrap().0, fast());
            let idle = tokio::time::timeout(Duration::from_millis(600), sctl.recv()).await;
            assert!(idle.is_err(), "live connection was dropped");

            // Silent: the client's socket is held but never read, so nothing comes back.
            let (a, b) = tokio::io::duplex(64 * 1024);
            let (srv, cli) = tokio::join!(accept_async(a), client_async("ws://t/", b));
            let (_stx, mut sctl, _sdev) = mux_with(srv.unwrap(), fast());
            let _held = cli.unwrap().0;
            let gone = tokio::time::timeout(Duration::from_millis(600), sctl.recv()).await;
            assert_eq!(gone, Ok(None), "silent peer was not detected");
        }

        #[test]
        fn large_frames_are_deflated_and_come_back_the_same() {
            let text = "fn main() { println!(\"hello\"); }\n".repeat(400).into_bytes();
            let f = frame(PLANE_DEVICE, &text, true);
            assert_eq!(f[0], PLANE_DEVICE | ZIPPED);
            assert!(f.len() * 5 < text.len(), "{} -> {}", text.len(), f.len());
            assert_eq!(unframe(&f), Some((PLANE_DEVICE, text.clone())));
            // Off, small, or not smaller: sent as it is.
            assert_eq!(frame(PLANE_DEVICE, &text, false)[0], PLANE_DEVICE);
            assert_eq!(frame(PLANE_CONTROL, b"{\"t\":\"x\"}", true), [&[PLANE_CONTROL][..], b"{\"t\":\"x\"}"].concat());
            let mut x = 0x9E37_79B9_7F4A_7C15u64;
            let noise: Vec<u8> = (0..4096).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x >> 24) as u8 }).collect();
            assert_eq!(frame(PLANE_DEVICE, &noise, true)[0], PLANE_DEVICE);
            // A frame that does not unpack, or unpacks past the cap, is refused.
            assert_eq!(unframe(&[PLANE_DEVICE | ZIPPED, 1, 2, 3]), None);
            let bomb = deflate(&vec![0u8; (MAX_FRAME + 10) as usize]).unwrap();
            assert_eq!(unframe(&[&[PLANE_DEVICE | ZIPPED][..], &bomb].concat()), None);
        }

        #[tokio::test]
        async fn compressed_frames_cross_a_link_whichever_end_switches_first() {
            let (a, b) = tokio::io::duplex(1 << 20);
            let (srv, cli) = tokio::join!(accept_async(a), client_async("ws://t/", b));
            let (stx, _sctl, mut sdev) = mux(srv.unwrap());
            let (ctx, _cctl, mut cdev) = mux(cli.unwrap().0);
            ctx.set_zip(true); // only the client compresses: the server reads it all the same
            let big = "line of output\n".repeat(5000).into_bytes();
            ctx.send(PLANE_DEVICE, big.clone()).await.unwrap();
            assert_eq!(sdev.recv().await.unwrap(), big);
            stx.send(PLANE_DEVICE, big.clone()).await.unwrap();
            assert_eq!(cdev.recv().await.unwrap(), big);
        }

        #[tokio::test(start_paused = true)]
        async fn a_probe_drops_a_dead_link_long_before_the_timeout() {
            let slow = Heartbeat { interval: Duration::from_secs(60), timeout: Duration::from_secs(120) };
            let (a, b) = tokio::io::duplex(64 * 1024);
            let (srv, cli) = tokio::join!(accept_async(a), client_async("ws://t/", b));
            let (stx, mut sctl, _sdev) = mux_with(srv.unwrap(), slow);
            let _held = cli.unwrap().0; // never read: no answer to the probe
            let t = tokio::time::Instant::now();
            stx.probe();
            let gone = tokio::time::timeout(PROBE + Duration::from_secs(3), sctl.recv()).await;
            assert_eq!(gone, Ok(None), "the probe did not end a dead link");
            assert!(t.elapsed() < PROBE + Duration::from_secs(2));
            // A live peer answers the probe and stays.
            let (a, b) = tokio::io::duplex(64 * 1024);
            let (srv, cli) = tokio::join!(accept_async(a), client_async("ws://t/", b));
            let (stx, mut sctl, _sdev) = mux_with(srv.unwrap(), slow);
            let (_ctx, _cctl, _cdev) = mux_with(cli.unwrap().0, slow);
            stx.probe();
            assert!(tokio::time::timeout(PROBE + Duration::from_secs(1), sctl.recv()).await.is_err(), "a live link was dropped");
        }

        #[tokio::test]
        async fn before_login_only_small_plain_control_frames_are_taken() {
            use futures_util::SinkExt;
            for bad in [
                frame(PLANE_CONTROL, &vec![b'a'; 8 * 1024], true),               // compressed
                [&[PLANE_DEVICE][..], b"{}"].concat(),                         // device plane
                [&[PLANE_CONTROL][..], &vec![b' '; PRE_LOGIN_FRAME + 1]].concat(), // too large
            ] {
                let (a, b) = tokio::io::duplex(1 << 20);
                let (srv, cli) = tokio::join!(accept_async(a), client_async("ws://t/", b));
                let (_stx, mut sctl, _sdev) = mux_guarded(srv.unwrap());
                let mut cli = cli.unwrap().0;
                cli.send(Message::Binary(bad)).await.unwrap();
                let got = tokio::time::timeout(Duration::from_secs(2), sctl.recv()).await;
                assert_eq!(got, Ok(None), "a stranger's frame was taken");
            }
            // A small plain control frame passes; after set_authed so do the others.
            let (a, b) = tokio::io::duplex(1 << 20);
            let (srv, cli) = tokio::join!(accept_async(a), client_async("ws://t/", b));
            let (stx, mut sctl, mut sdev) = mux_guarded(srv.unwrap());
            let (ctx, _cctl, _cdev) = mux(cli.unwrap().0);
            ctx.send(PLANE_CONTROL, b"{\"t\":\"hello\"}".to_vec()).await.unwrap();
            assert_eq!(sctl.recv().await.unwrap(), b"{\"t\":\"hello\"}");
            stx.set_authed();
            ctx.set_zip(true);
            let big = "line of output\n".repeat(5000).into_bytes();
            ctx.send(PLANE_DEVICE, big.clone()).await.unwrap();
            assert_eq!(sdev.recv().await.unwrap(), big);
        }

        #[tokio::test]
        async fn a_write_arrives_without_a_flush() {
            // TLS writes its handshake and what follows without always flushing.
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let (a, b) = tokio::io::duplex(64 * 1024);
            let (srv, cli) = tokio::join!(accept_async(a), client_async("ws://t/", b));
            let mut srv = WsBytes::new(srv.unwrap());
            let mut cli = WsBytes::new(cli.unwrap().0);
            cli.write_all(b"GET / HTTP/1.1\r\n\r\n").await.unwrap();
            let mut got = [0u8; 18];
            tokio::time::timeout(Duration::from_secs(2), srv.read_exact(&mut got)).await.expect("stuck in the buffer").unwrap();
            assert_eq!(&got, b"GET / HTTP/1.1\r\n\r\n");
            srv.write_all(b"ok").await.unwrap();
            let mut back = [0u8; 2];
            tokio::time::timeout(Duration::from_secs(2), cli.read_exact(&mut back)).await.expect("stuck in the buffer").unwrap();
            assert_eq!(&back, b"ok");
        }

        #[tokio::test]
        async fn bytes_cross_a_websocket_whole_and_in_order() {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let (a, b) = tokio::io::duplex(64 * 1024);
            let (srv, cli) = tokio::join!(accept_async(a), client_async("ws://t/", b));
            let mut srv = WsBytes::new(srv.unwrap());
            let mut cli = WsBytes::new(cli.unwrap().0);
            let data: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
            let sent = data.clone();
            let writer = tokio::spawn(async move {
                cli.write_all(&sent).await.unwrap();
                cli.flush().await.unwrap();
                cli.shutdown().await.unwrap();
                cli
            });
            let mut got = Vec::new();
            srv.read_to_end(&mut got).await.unwrap();
            assert_eq!(got, data);
            writer.await.unwrap();
        }

        #[tokio::test]
        async fn interactive_frames_overtake_a_bulk_transfer() {
            // The client does not read yet: the bulk parts fill the pipe and the writer
            // stops on one of them; then one interactive frame is queued behind them.
            let (a, b) = tokio::io::duplex(64 * 1024);
            let (srv, cli) = tokio::join!(accept_async(a), client_async("ws://t/", b));
            let (stx, _sctl, _sdev) = mux(srv.unwrap());
            let cli = cli.unwrap().0;
            let part = vec![b'x'; 256 * 1024];
            let sender = stx.clone();
            let bulk = tokio::spawn(async move {
                for _ in 0..12 {
                    if sender.send_bulk(PLANE_CONTROL, part.clone()).await.is_err() {
                        return;
                    }
                }
            });
            tokio::time::sleep(Duration::from_millis(100)).await;
            stx.send(PLANE_CONTROL, b"key".to_vec()).await.unwrap();
            // Now the client reads: the key comes after at most the part being written.
            let (_ctx, mut cctl, _cdev) = mux(cli);
            let mut before = 0;
            loop {
                let f = tokio::time::timeout(Duration::from_secs(5), cctl.recv()).await.unwrap().unwrap();
                if f == b"key" {
                    break;
                }
                before += 1;
            }
            assert!(before <= 1, "the interactive frame waited behind {before} bulk parts");
            bulk.abort();
        }

        #[tokio::test]
        async fn a_writer_stuck_on_a_dead_link_lets_go() {
            // The client never reads: the writer's socket fills and sending blocks. Once
            // the reader counts the peer gone, sending must fail at once.
            let (a, b) = tokio::io::duplex(16 * 1024);
            let (srv, cli) = tokio::join!(accept_async(a), client_async("ws://t/", b));
            let (stx, mut sctl, _sdev) = mux_with(srv.unwrap(), fast());
            let _held = cli.unwrap().0;
            let sender = stx.clone();
            let flood = tokio::spawn(async move {
                loop {
                    if sender.send(PLANE_CONTROL, vec![b'y'; 64 * 1024]).await.is_err() {
                        return;
                    }
                }
            });
            assert_eq!(tokio::time::timeout(Duration::from_secs(2), sctl.recv()).await, Ok(None));
            tokio::time::timeout(Duration::from_secs(2), flood).await.expect("the sender was released").unwrap();
            assert!(stx.is_closed());
        }
    }
}

/// What the server signs to prove who it is: its device's nonce, and the device.
pub fn server_proof_message(server_nonce: &str, device_id: &str) -> Vec<u8> {
    format!("c2ly server proof v1\0{server_nonce}\0{device_id}").into_bytes()
}

/// What a device signs at login (v2): the server's nonce bound to the certificate the
/// device pinned and to the device itself. A server that relays another server's nonce
/// gets a signature that names its own certificate, which the other server refuses.
pub fn login_message(nonce: &str, device_id: &str, pin: &str) -> Vec<u8> {
    format!("c2ly login v2\0{}\0{nonce}\0{device_id}", clean_pin(pin)).into_bytes()
}

fn clean_pin(pin: &str) -> String {
    pin.trim().chars().filter(|c| *c != ':').collect::<String>().to_ascii_lowercase()
}

/// The header of the WebSocket's upgrade request that carries a quick login: the Hello
/// and a proof made without a challenge, so the server can answer the upgrade with
/// Welcome at once (login in no round trip of its own). See [`QuickLogin`].
pub const QUICK_LOGIN_HEADER: &str = "x-c2ly-login";

/// A login sent with the upgrade request (header [`QUICK_LOGIN_HEADER`], base64url of
/// this as JSON). The device signs [`quick_login_message`]: a nonce of its own and the
/// time, bound to the certificate it pinned. The server takes it only within a few
/// minutes of its own clock and only once per nonce; otherwise it challenges as usual,
/// and the app answers the challenge (the Hello goes as a frame as well).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuickLogin {
    pub hello: ClientMsg,
    pub nonce: String,
    /// Unix seconds when it was signed.
    pub at: u64,
    pub signature: String,
}

/// What a device signs for a quick login (login v3).
pub fn quick_login_message(nonce: &str, at: u64, device_id: &str, pin: &str) -> Vec<u8> {
    format!("c2ly login v3\0{}\0{nonce}\0{at}\0{device_id}", clean_pin(pin)).into_bytes()
}

impl QuickLogin {
    pub fn to_header(&self) -> String {
        use base64::Engine as _;
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(serde_json::to_vec(self).unwrap_or_default())
    }

    pub fn from_header(h: &str) -> Option<Self> {
        use base64::Engine as _;
        if h.len() > 8192 {
            return None;
        }
        let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(h.trim()).ok()?;
        serde_json::from_slice(&bytes).ok()
    }
}

/// Decode a plane payload into a typed message.
pub fn decode<T: DeserializeOwned>(buf: &[u8]) -> anyhow::Result<T> {
    Ok(serde_json::from_slice(buf)?)
}

/// Encode a typed message to a plane payload.
pub fn encode<T: Serialize>(value: &T) -> anyhow::Result<Vec<u8>> {
    Ok(serde_json::to_vec(value)?)
}

// ---- Device identity crypto (M4) -----------------------------------------------

pub mod crypto {
    //! Ed25519 device identity, shared by both ends: the client holds a [`DeviceKey`]
    //! (private half stored in the OS keychain), the server only ever sees the public
    //! key and verifies signatures. The device id is the public key's hex fingerprint,
    //! so it is self-certifying — a client cannot claim an id it has no key for.

    use base64::Engine;
    use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
    use rand::rngs::OsRng;
    use rand::RngCore;

    fn b64() -> base64::engine::general_purpose::GeneralPurpose {
        base64::engine::general_purpose::STANDARD
    }

    fn to_hex(bytes: &[u8]) -> String {
        let mut s = String::with_capacity(bytes.len() * 2);
        for b in bytes {
            use std::fmt::Write;
            let _ = write!(s, "{b:02x}");
        }
        s
    }

    /// A device's Ed25519 keypair. The 32-byte seed is what gets persisted.
    #[derive(Clone)]
    pub struct DeviceKey {
        signing: SigningKey,
    }

    impl DeviceKey {
        pub fn generate() -> Self {
            Self { signing: SigningKey::generate(&mut OsRng) }
        }

        pub fn from_seed(seed: &[u8; 32]) -> Self {
            Self { signing: SigningKey::from_bytes(seed) }
        }

        /// The 32-byte private seed, for keychain storage. Never leaves the client.
        pub fn to_seed(&self) -> [u8; 32] {
            self.signing.to_bytes()
        }

        pub fn public_b64(&self) -> String {
            b64().encode(self.signing.verifying_key().to_bytes())
        }

        /// Self-certifying id: hex of the public key.
        pub fn device_id(&self) -> String {
            to_hex(&self.signing.verifying_key().to_bytes())
        }

        pub fn sign_b64(&self, msg: &[u8]) -> String {
            b64().encode(self.signing.sign(msg).to_bytes())
        }
    }

    /// Verify a base64 signature over `msg` against a base64 public key. Never panics —
    /// any malformed input is simply an invalid signature.
    pub fn verify_b64(public_b64: &str, msg: &[u8], sig_b64: &str) -> bool {
        let inner = || -> Option<()> {
            let pk: [u8; 32] = b64().decode(public_b64).ok()?.as_slice().try_into().ok()?;
            let vk = VerifyingKey::from_bytes(&pk).ok()?;
            let sig: [u8; 64] = b64().decode(sig_b64).ok()?.as_slice().try_into().ok()?;
            vk.verify(msg, &Signature::from_bytes(&sig)).ok()
        };
        inner().is_some()
    }

    /// The device id implied by a base64 public key, or `None` if it is malformed.
    pub fn device_id_from_public_b64(public_b64: &str) -> Option<String> {
        let pk: [u8; 32] = b64().decode(public_b64).ok()?.as_slice().try_into().ok()?;
        Some(to_hex(&pk))
    }

    /// A fresh random challenge nonce (base64 of 32 random bytes).
    pub fn random_nonce() -> String {
        let mut b = [0u8; 32];
        OsRng.fill_bytes(&mut b);
        b64().encode(b)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn sign_verify_roundtrip_and_tamper() {
            let k = DeviceKey::generate();
            let nonce = random_nonce();
            let sig = k.sign_b64(nonce.as_bytes());
            assert!(verify_b64(&k.public_b64(), nonce.as_bytes(), &sig));
            // Wrong message, wrong key, and garbage all fail — never panic.
            assert!(!verify_b64(&k.public_b64(), b"other", &sig));
            assert!(!verify_b64(&DeviceKey::generate().public_b64(), nonce.as_bytes(), &sig));
            assert!(!verify_b64("not-base64!!", nonce.as_bytes(), &sig));
        }

        #[test]
        fn device_id_is_public_key_fingerprint() {
            let k = DeviceKey::generate();
            assert_eq!(Some(k.device_id()), device_id_from_public_b64(&k.public_b64()));
        }
    }
}

/// Minimum `proto` version required on `company_quota` / `company_quota_error` replies
/// (R-103: guarantees `request_id` correlation, split holds, and `closed` reply support).
pub const COMPANY_QUOTA_PROTO: u32 = 2;
/// `ChatEvent` kind for a company-quota reply (`{proto?, request_id?, allowed, …}`).
pub const COMPANY_QUOTA_EVENT: &str = "company_quota";
/// `ChatEvent` kind for a company-quota error (`{proto?, request_id?, message}`).
pub const COMPANY_QUOTA_ERROR_EVENT: &str = "company_quota_error";

pub const COMPANY_QUOTA_OFFER_EVENT: &str = "company_quota_offer";

/// Micro-euros per million tokens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanyQuotaPrice {
    pub input_per_m: i64,
    pub output_per_m: i64,
    pub cache_read_per_m: i64,
}

/// The same single-step offer is pushed in chat and listed in the member's snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanyQuotaOffer {
    pub proto: u32,
    pub offer_id: String,
    pub job_id: String,
    pub step: String,
    pub agent: String,
    pub provider: String,
    pub model: String,
    pub personal_reset_at: Option<i64>,
    pub price: CompanyQuotaPrice,
    pub max_hold_micro: i64,
    pub available_micro: i64,
    pub expires_at: i64,
}

/// Payload of a `ChatEvent` of kind [`COMPANY_QUOTA_EVENT`].
///
/// Covers normal snapshots, disabled-mode `closed` replies (no balance fields), and legacy
/// replies that omit `proto`, `request_id`, or split hold fields.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CompanyQuotaReply {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offers: Option<Vec<CompanyQuotaOffer>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proto: Option<u32>,
    #[serde(
        default,
        skip_serializing_if = "is_none_or_empty",
        deserialize_with = "deserialize_non_empty_opt"
    )]
    pub request_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allowed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub company_quota_unavailable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running_held_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unknown_micro: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub available: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running_held: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unknown: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holds: Option<Vec<serde_json::Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<Vec<serde_json::Value>>,
}

/// Payload of a `ChatEvent` of kind [`COMPANY_QUOTA_ERROR_EVENT`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanyQuotaError {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proto: Option<u32>,
    #[serde(
        default,
        skip_serializing_if = "is_none_or_empty",
        deserialize_with = "deserialize_non_empty_opt"
    )]
    pub request_id: Option<String>,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The desktop page sends `{t: "agent_tasks", session}` through the bridge, which
    /// parses it as a ClientMsg: with or without the session, and back the same.
    #[test]
    fn agent_tasks_from_the_page() {
        let one: ClientMsg = serde_json::from_value(json!({"t": "agent_tasks", "session": "s1"})).unwrap();
        assert!(matches!(&one, ClientMsg::AgentTasks { session: Some(s) } if s == "s1"));
        assert_eq!(serde_json::to_value(&one).unwrap(), json!({"t": "agent_tasks", "session": "s1"}));
        let all: ClientMsg = serde_json::from_value(json!({"t": "agent_tasks"})).unwrap();
        assert!(matches!(all, ClientMsg::AgentTasks { session: None }));
    }

    #[test]
    fn agent_task_resume_round_trip() {
        let wire = json!({"t": "agent_task_resume", "id": "task-1"});
        let msg: ClientMsg = serde_json::from_value(wire.clone()).unwrap();
        assert!(matches!(&msg, ClientMsg::AgentTaskResume { id } if id == "task-1"));
        assert_eq!(serde_json::to_value(&msg).unwrap(), wire);
        assert!(serde_json::from_value::<ClientMsg>(json!({"t": "agent_task_resume"})).is_err());
    }

    #[test]
    fn company_quota_offer_and_decisions_round_trip() {
        let id = "0123456789abcdef0123456789abcdef";
        let offer = json!({
            "proto": 2, "offer_id": id, "job_id": "j", "step": "build",
            "agent": "codex", "provider": "openai", "model": "gpt-5.5",
            "personal_reset_at": null, "expires_at": 1767000900,
            "price": {"input_per_m": 1, "output_per_m": 2, "cache_read_per_m": 0},
            "max_hold_micro": 300, "available_micro": 400
        });
        let snapshot = json!({"proto": 2, "offers": [offer]});
        let reply: CompanyQuotaReply = serde_json::from_value(snapshot.clone()).unwrap();
        assert_eq!(serde_json::to_value(reply).unwrap(), snapshot);
        for t in ["company_quota_accept", "company_quota_decline"] {
            let bare = json!({"t": t, "offer_id": id});
            for req in [json!(null), json!(""), json!("req")] {
                let wire = json!({"t": t, "offer_id": id, "request_id": req});
                let msg: ClientMsg = serde_json::from_value(wire.clone()).unwrap();
                let expected = if req == "req" { wire } else { bare.clone() };
                assert_eq!(serde_json::to_value(msg).unwrap(), expected);
            }
            let msg: ClientMsg = serde_json::from_value(bare.clone()).unwrap();
            assert_eq!(serde_json::to_value(msg).unwrap(), bare);
            assert!(serde_json::from_value::<ClientMsg>(json!({"t": t})).is_err());
        }
        let error = json!({"proto": 2, "message": "expired", "code": "offer_expired"});
        let parsed: CompanyQuotaError = serde_json::from_value(error.clone()).unwrap();
        assert_eq!(serde_json::to_value(parsed).unwrap(), error);
    }

    #[test]
    fn company_quota_msgs_serialize_and_deserialize() {
        // Missing key, empty string, and null all deserialize to None and omit request_id when re-serialized.
        for wire in [
            json!({ "t": "company_quota_get" }),
            json!({ "t": "company_quota_get", "request_id": "" }),
            json!({ "t": "company_quota_get", "request_id": null }),
        ] {
            let decoded: ClientMsg = serde_json::from_value(wire.clone()).unwrap();
            match &decoded {
                ClientMsg::CompanyQuotaGet { request_id } => assert_eq!(request_id, &None, "{wire}"),
                other => panic!("expected CompanyQuotaGet, got {other:?}"),
            }
            assert_eq!(serde_json::to_value(&decoded).unwrap(), json!({ "t": "company_quota_get" }));
        }

        // Serializing None or Some("") omits request_id and round-trips to None.
        for req in [None, Some(String::new())] {
            let msg = ClientMsg::CompanyQuotaGet { request_id: req };
            assert_eq!(serde_json::to_value(&msg).unwrap(), json!({ "t": "company_quota_get" }));
            match decode::<ClientMsg>(&encode(&msg).unwrap()).unwrap() {
                ClientMsg::CompanyQuotaGet { request_id } => assert_eq!(request_id, None),
                other => panic!("expected CompanyQuotaGet, got {other:?}"),
            }
        }

        // Non-empty request_id round-trips in both directions.
        let get_req = ClientMsg::CompanyQuotaGet { request_id: Some("cq-1".into()) };
        let v = serde_json::to_value(&get_req).unwrap();
        assert_eq!(v, json!({ "t": "company_quota_get", "request_id": "cq-1" }));
        match decode::<ClientMsg>(&encode(&get_req).unwrap()).unwrap() {
            ClientMsg::CompanyQuotaGet { request_id } => assert_eq!(request_id.as_deref(), Some("cq-1")),
            other => panic!("expected CompanyQuotaGet, got {other:?}"),
        }
        match serde_json::from_value::<ClientMsg>(v).unwrap() {
            ClientMsg::CompanyQuotaGet { request_id } => assert_eq!(request_id.as_deref(), Some("cq-1")),
            other => panic!("expected CompanyQuotaGet, got {other:?}"),
        }

        for allowed in [true, false] {
            for wire in [
                json!({ "t": "company_quota_set", "allowed": allowed }),
                json!({ "t": "company_quota_set", "allowed": allowed, "request_id": "" }),
                json!({ "t": "company_quota_set", "allowed": allowed, "request_id": null }),
            ] {
                let decoded: ClientMsg = serde_json::from_value(wire.clone()).unwrap();
                match &decoded {
                    ClientMsg::CompanyQuotaSet { allowed: got, request_id } => {
                        assert_eq!(*got, allowed);
                        assert_eq!(request_id, &None, "{wire}");
                    }
                    other => panic!("expected CompanyQuotaSet, got {other:?}"),
                }
                assert_eq!(
                    serde_json::to_value(&decoded).unwrap(),
                    json!({ "t": "company_quota_set", "allowed": allowed }),
                );
            }

            for req in [None, Some(String::new())] {
                let msg = ClientMsg::CompanyQuotaSet { allowed, request_id: req };
                assert_eq!(
                    serde_json::to_value(&msg).unwrap(),
                    json!({ "t": "company_quota_set", "allowed": allowed }),
                );
                match decode::<ClientMsg>(&encode(&msg).unwrap()).unwrap() {
                    ClientMsg::CompanyQuotaSet { allowed: got, request_id } => {
                        assert_eq!(got, allowed);
                        assert_eq!(request_id, None);
                    }
                    other => panic!("expected CompanyQuotaSet, got {other:?}"),
                }
            }

            let set_req = ClientMsg::CompanyQuotaSet { allowed, request_id: Some("cq-2".into()) };
            let v = serde_json::to_value(&set_req).unwrap();
            assert_eq!(v, json!({ "t": "company_quota_set", "allowed": allowed, "request_id": "cq-2" }));
            match decode::<ClientMsg>(&encode(&set_req).unwrap()).unwrap() {
                ClientMsg::CompanyQuotaSet { allowed: got, request_id } => {
                    assert_eq!(got, allowed);
                    assert_eq!(request_id.as_deref(), Some("cq-2"));
                }
                other => panic!("expected CompanyQuotaSet, got {other:?}"),
            }
            match serde_json::from_value::<ClientMsg>(v).unwrap() {
                ClientMsg::CompanyQuotaSet { allowed: got, request_id } => {
                    assert_eq!(got, allowed);
                    assert_eq!(request_id.as_deref(), Some("cq-2"));
                }
                other => panic!("expected CompanyQuotaSet, got {other:?}"),
            }
        }

        // `allowed` is required for CompanyQuotaSet; non-string request_id is rejected.
        assert!(serde_json::from_value::<ClientMsg>(json!({ "t": "company_quota_set" })).is_err());
        assert!(serde_json::from_value::<ClientMsg>(json!({ "t": "company_quota_set", "request_id": "cq-3" })).is_err());
        assert!(serde_json::from_value::<ClientMsg>(json!({ "t": "company_quota_get", "request_id": 123 })).is_err());
        assert!(serde_json::from_value::<ClientMsg>(json!({ "t": "company_quota_set", "allowed": true, "request_id": 123 })).is_err());
    }

    #[test]
    fn company_quota_error_event_round_trips() {
        // Proto 2 with non-empty request_id round-trips in both directions.
        let payload = CompanyQuotaError {
            code: None,
            proto: Some(COMPANY_QUOTA_PROTO),
            request_id: Some("cq-9".into()),
            message: "company quota unavailable".into(),
        };
        let v = serde_json::to_value(&payload).unwrap();
        assert_eq!(v, json!({ "proto": 2, "request_id": "cq-9", "message": "company quota unavailable" }));
        let decoded: CompanyQuotaError = serde_json::from_value(v).unwrap();
        assert_eq!(decoded, payload);

        // Legacy replies without proto (or with proto: null / proto: 1) remain parseable;
        // missing key, empty string, and null request_id all normalize to None and omit on serialize.
        for wire in [
            json!({ "message": "failed" }),
            json!({ "proto": null, "request_id": "", "message": "failed" }),
            json!({ "request_id": null, "message": "failed" }),
        ] {
            let decoded: CompanyQuotaError = serde_json::from_value(wire.clone()).unwrap();
            assert_eq!(
                decoded,
                CompanyQuotaError { code: None, proto: None, request_id: None, message: "failed".into() },
                "{wire}"
            );
            assert_eq!(serde_json::to_value(&decoded).unwrap(), json!({ "message": "failed" }));
        }

        // Legacy proto < 2 parses with its numeric proto intact.
        let legacy_v1: CompanyQuotaError =
            serde_json::from_value(json!({ "proto": 1, "message": "old err" })).unwrap();
        assert_eq!(
            legacy_v1,
            CompanyQuotaError { code: None, proto: Some(1), request_id: None, message: "old err".into() }
        );

        // Serializing None or Some("") omits request_id and round-trips to None.
        for req in [None, Some(String::new())] {
            let err = CompanyQuotaError { code: None, proto: Some(2), request_id: req, message: "failed".into() };
            let v = serde_json::to_value(&err).unwrap();
            assert_eq!(v, json!({ "proto": 2, "message": "failed" }));
            let decoded: CompanyQuotaError = serde_json::from_value(v).unwrap();
            assert_eq!(decoded, CompanyQuotaError { code: None, proto: Some(2), request_id: None, message: "failed".into() });
        }

        // Non-string request_id and non-integer proto are rejected.
        assert!(serde_json::from_value::<CompanyQuotaError>(json!({ "request_id": 42, "message": "failed" })).is_err());
        assert!(serde_json::from_value::<CompanyQuotaError>(json!({ "proto": "2", "message": "failed" })).is_err());

        // Round-trip inside ServerMsg::ChatEvent with kind `company_quota_error` (with and without proto/request_id, including server null).
        for (raw_text, expected) in [
            (serde_json::to_string(&payload).unwrap(), payload.clone()),
            (
                json!({ "request_id": null, "message": "no employee" }).to_string(),
                CompanyQuotaError { code: None, proto: None, request_id: None, message: "no employee".into() },
            ),
            (
                serde_json::to_string(&CompanyQuotaError { code: None, proto: Some(2), request_id: None, message: "no employee".into() }).unwrap(),
                CompanyQuotaError { code: None, proto: Some(2), request_id: None, message: "no employee".into() },
            ),
        ] {
            let ev = ServerMsg::ChatEvent {
                session: String::new(),
                kind: COMPANY_QUOTA_ERROR_EVENT.into(),
                text: raw_text,
            };
            match decode::<ServerMsg>(&encode(&ev).unwrap()).unwrap() {
                ServerMsg::ChatEvent { session, kind, text } => {
                    assert!(session.is_empty());
                    assert_eq!(kind, "company_quota_error");
                    let parsed: CompanyQuotaError = serde_json::from_str(&text).unwrap();
                    assert_eq!(parsed, expected);
                }
                other => panic!("expected ChatEvent, got {other:?}"),
            }
        }
    }

    #[test]
    fn company_quota_reply_parses_normal_closed_and_legacy_payloads() {
        // 1. Proto 2 normal snapshot reply with split holds and request_id.
        let normal_wire = json!({
            "proto": 2,
            "request_id": "cq-10",
            "allowed": true,
            "balance_micro": 5_000_000,
            "available_micro": 4_200_000,
            "held_micro": 800_000,
            "running_held_micro": 500_000,
            "unknown_micro": 300_000,
            "balance": "5.00 €",
            "available": "4.20 €",
            "held": "0.80 €",
            "running_held": "0.50 €",
            "unknown": "0.30 €",
            "holds": [{ "reference": "job-1", "amount": 500_000, "spent": 100_000 }],
            "lines": [{ "kind": "grant", "delta": 5_000_000 }]
        });
        let normal: CompanyQuotaReply = serde_json::from_value(normal_wire.clone()).unwrap();
        assert_eq!(normal.proto, Some(2));
        assert_eq!(normal.request_id.as_deref(), Some("cq-10"));
        assert_eq!(normal.allowed, Some(true));
        assert_eq!(normal.closed, None);
        assert_eq!(normal.company_quota_unavailable, None);
        assert_eq!(normal.balance_micro, Some(5_000_000));
        assert_eq!(normal.running_held_micro, Some(500_000));
        assert_eq!(normal.unknown_micro, Some(300_000));
        assert_eq!(serde_json::to_value(&normal).unwrap(), normal_wire);

        // 2. Proto 2 disabled-mode closed reply without balance fields.
        let closed_wire = json!({
            "proto": 2,
            "request_id": "cq-off",
            "allowed": false,
            "closed": true,
            "company_quota_unavailable": true
        });
        let closed: CompanyQuotaReply = serde_json::from_value(closed_wire.clone()).unwrap();
        assert_eq!(closed.proto, Some(2));
        assert_eq!(closed.request_id.as_deref(), Some("cq-off"));
        assert_eq!(closed.allowed, Some(false));
        assert_eq!(closed.closed, Some(true));
        assert_eq!(closed.company_quota_unavailable, Some(true));
        assert_eq!(closed.balance_micro, None);
        assert_eq!(closed.available_micro, None);
        assert_eq!(closed.held_micro, None);
        assert_eq!(closed.running_held_micro, None);
        assert_eq!(closed.unknown_micro, None);
        assert_eq!(closed.balance, None);
        assert_eq!(closed.holds, None);
        assert_eq!(closed.lines, None);
        assert_eq!(serde_json::to_value(&closed).unwrap(), closed_wire);

        // 3. Legacy reply without proto, request_id, closed, or split hold fields still parses.
        let legacy_wire = json!({
            "allowed": true,
            "balance_micro": 1_000_000,
            "available_micro": 1_000_000,
            "held_micro": 0,
            "balance": "1.00 €",
            "available": "1.00 €",
            "held": "0.00 €",
            "holds": [],
            "lines": []
        });
        let legacy: CompanyQuotaReply = serde_json::from_value(legacy_wire).unwrap();
        assert_eq!(legacy.proto, None);
        assert_eq!(legacy.request_id, None);
        assert_eq!(legacy.allowed, Some(true));
        assert_eq!(legacy.closed, None);
        assert_eq!(legacy.balance_micro, Some(1_000_000));
        assert_eq!(legacy.running_held_micro, None);
        assert_eq!(legacy.unknown_micro, None);

        // 4. Legacy proto: 1 reply and empty/null request_id normalization.
        let legacy_v1: CompanyQuotaReply = serde_json::from_value(json!({
            "proto": 1,
            "request_id": "",
            "allowed": false
        })).unwrap();
        assert_eq!(legacy_v1.proto, Some(1));
        assert_eq!(legacy_v1.request_id, None);
        assert_eq!(legacy_v1.allowed, Some(false));

        // 5. Round-trip closed reply inside ServerMsg::ChatEvent.
        let ev = ServerMsg::ChatEvent {
            session: String::new(),
            kind: COMPANY_QUOTA_EVENT.into(),
            text: serde_json::to_string(&closed).unwrap(),
        };
        match decode::<ServerMsg>(&encode(&ev).unwrap()).unwrap() {
            ServerMsg::ChatEvent { session, kind, text } => {
                assert!(session.is_empty());
                assert_eq!(kind, COMPANY_QUOTA_EVENT);
                let parsed: CompanyQuotaReply = serde_json::from_str(&text).unwrap();
                assert_eq!(parsed, closed);
            }
            other => panic!("expected ChatEvent, got {other:?}"),
        }
    }

    #[test]
    fn company_quota_reply_distinguishes_missing_null_string_only_and_invalid_fields() {
        // Missing amounts and details stay None (never silently defaulted to 0 or empty arrays).
        let minimal: CompanyQuotaReply = serde_json::from_value(json!({
            "proto": 2,
            "request_id": "cq-min",
            "allowed": true
        })).unwrap();
        assert_eq!(minimal.proto, Some(2));
        assert_eq!(minimal.allowed, Some(true));
        assert_eq!(minimal.balance_micro, None);
        assert_eq!(minimal.available_micro, None);
        assert_eq!(minimal.held_micro, None);
        assert_eq!(minimal.running_held_micro, None);
        assert_eq!(minimal.unknown_micro, None);
        assert_eq!(minimal.holds, None);
        assert_eq!(minimal.lines, None);

        // Explicit nulls and formatted-string-only payloads leave *_micro fields as None.
        let string_only: CompanyQuotaReply = serde_json::from_value(json!({
            "proto": 2,
            "request_id": "cq-str",
            "allowed": true,
            "balance_micro": null,
            "available_micro": null,
            "balance": "12.00 €",
            "available": "12.00 €",
            "held": "0.00 €",
            "holds": [],
            "lines": []
        })).unwrap();
        assert_eq!(string_only.balance_micro, None);
        assert_eq!(string_only.available_micro, None);
        assert_eq!(string_only.held_micro, None);
        assert_eq!(string_only.balance.as_deref(), Some("12.00 €"));

        // Unavailable without `allowed` leaves `allowed` as None (must not default to true).
        let unavail_no_allowed: CompanyQuotaReply = serde_json::from_value(json!({
            "proto": 2,
            "request_id": "cq-unavail",
            "company_quota_unavailable": true
        })).unwrap();
        assert_eq!(unavail_no_allowed.allowed, None);
        assert_eq!(unavail_no_allowed.closed, None);
        assert_eq!(unavail_no_allowed.company_quota_unavailable, Some(true));

        // Real all-zero complete snapshot has explicit Some(0) and Some(vec![]).
        let all_zero: CompanyQuotaReply = serde_json::from_value(json!({
            "proto": 2,
            "request_id": "cq-zero",
            "allowed": true,
            "balance_micro": 0,
            "available_micro": 0,
            "held_micro": 0,
            "running_held_micro": 0,
            "unknown_micro": 0,
            "holds": [],
            "lines": []
        })).unwrap();
        assert_eq!(all_zero.balance_micro, Some(0));
        assert_eq!(all_zero.available_micro, Some(0));
        assert_eq!(all_zero.held_micro, Some(0));
        assert_eq!(all_zero.running_held_micro, Some(0));
        assert_eq!(all_zero.unknown_micro, Some(0));
        assert_eq!(all_zero.holds.as_deref(), Some(&[][..]));
        assert_eq!(all_zero.lines.as_deref(), Some(&[][..]));

        // Non-numeric *_micro and non-boolean allowed are rejected by typed deserialization.
        assert!(serde_json::from_value::<CompanyQuotaReply>(json!({
            "proto": 2,
            "allowed": true,
            "balance_micro": "0"
        })).is_err());
        assert!(serde_json::from_value::<CompanyQuotaReply>(json!({
            "proto": 2,
            "allowed": "true"
        })).is_err());
    }
}
