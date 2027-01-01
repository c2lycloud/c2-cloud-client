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

/// Sent before all that a terminal kept, when an app has drawn some of it already: whatever it was
/// in the middle of ends, and its screen is empty, at its beginning, with nothing set. Made of what
/// each app and command line lets through (its filter, `term_filter.rs`, drops the full reset, `ESC c`),
/// also those that know nothing of this. The lines that scrolled away stay: they may be the user's own.
pub const TERM_WIPE: &[u8] = b"\x18\x1b\\\x1b[?1049l\x1b[?1;1000;1002;1003;1004;1005;1006;1015;2004;2026l\x1b[?7;25h\x1b>\x1b(B\x1b[m\x1b[r\x1b[H\x1b[2J";

// ---- Control plane -------------------------------------------------------------

fn is_zero<T: Default + PartialEq>(n: &T) -> bool {
    *n == T::default()
}

fn is_none_or_empty(v: &Option<String>) -> bool {
    v.as_deref().is_none_or(str::is_empty)
}

fn de_opt_nonempty_string<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    let opt = Option::<String>::deserialize(d)?;
    Ok(opt.filter(|s| !s.is_empty()))
}

/// See `ClientMsg::Vault`. The keys are derived in the app from the customer's own, which
/// never leaves it; `version` is that of the recovery code they are derived for.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum VaultAsk {
    Get,
    /// Encrypt all there is, with a first recovery code (version 1).
    Encrypt { disk: vault::Secret, backup: vault::Secret },
    /// `older`: which backup a disk that was lost may be made again from, when it is not sure
    /// that there was none newer; the customer was asked. As the server named it.
    Unlock {
        version: u32,
        disk: vault::Secret,
        backup: vault::Secret,
        #[serde(default)]
        older: String,
        /// Asked by the app, not by the customer: only for this lock (`gen`), and only when it is
        /// not one that somebody asked for.
        #[serde(default)]
        auto: Option<i64>,
    },
    /// Unlocked already: this computer has the key too, and the server may need it again.
    Prove { version: u32, disk: vault::Secret, backup: vault::Secret },
    Lock {
        #[serde(default)]
        without_backup: bool,
    },
    /// A new recovery code: kept beside the old one, looked at by the app, then the only one.
    CodeBegin { version: u32, ring: String, disk_old: vault::Secret, disk: vault::Secret, backup: vault::Secret },
    CodeCommit { version: u32 },
    CodeCancel,
    /// Not encrypted any more, with the key once again.
    Off { disk: vault::Secret },
    /// Let a phone or a terminal in, or shut any other device out.
    Allow { id: String, yes: bool },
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
        /// This client says of which turn a `ChatStop` is (its turn, or its messages). A stop of
        /// one that does not is for whatever runs as it arrives, so its owner's turns are not
        /// carried over to another server process.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        stops: bool,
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
        /// The app's own id for this message, as in `ChatSend`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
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
    /// Interrupt the running turn of a conversation. `turn`: the one that is meant (as the
    /// calls and `ChatEvent` named it), for a stop that could not be said at once; any other
    /// turn is left alone, and the server answers with `ChatStopped`. None: the present one.
    ChatStop {
        session: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn: Option<String>,
        /// The messages this computer sent to the conversation before the stop (`ChatSend::id`),
        /// the latest ones: what became of each only the server knows. It ends the turn they went
        /// into, takes back those that still wait, and does not take one that comes later.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        ids: Vec<String>,
    },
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
    /// Make a category of the customer's own; with `session`, that conversation goes into
    /// it. Like the messages below, only for a server whose `ChatSessions` carries
    /// `organize`: an older one does not know them.
    CategoryNew {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        session: Option<String>,
    },
    CategoryRename { id: String, name: String },
    /// The category goes; the conversations in it stay, in no category.
    CategoryDelete { id: String },
    /// Put one of the owner's conversations, on the server or moved to a computer, into
    /// one of their categories, or into none.
    ChatCategorize {
        session: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        category: Option<String>,
    },
    /// What this computer calls the conversations that moved to it, so that the owner's
    /// phone can list them. Kept in the server's memory only.
    ChatLocalTitles { chats: Vec<LocalTitle> },
    /// The copy of `size` bytes on this computer was deleted by its owner: what the server
    /// kept for it (a new title, its category) goes too.
    ChatLocalGone { session: String, size: u64 },
    /// Move this account to a new computer (answered with a `ChatEvent` of kind
    /// `transfer_code`: JSON {code, text}); this computer is disabled once the new one
    /// signs in with it.
    TransferStart,
    /// A new sign-in code for this account, for when the old one may have leaked (answered
    /// with a `ChatEvent` of kind `login_code`: JSON {code, text}): the account's older
    /// codes stop working at once; this computer stays signed in.
    LoginCodeNew,
    /// The customer's own encryption of what they have on the server:
    /// answered with a `ChatEvent` of kind `vault` (JSON: how it stands) or `vault_error`
    /// {id, error}. `id`: the same when it is asked again after a lost answer.
    Vault {
        #[serde(default)]
        id: String,
        ask: VaultAsk,
    },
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
    /// A backup of the employee's own conversations for this computer: sent back as
    /// `ChatEvent`s of kind `lbackup_chunk`, JSON {name, seq, data (base64), last, size},
    /// or one of kind `lbackup_error`, or `lbackup_empty`. With an `id` each of them carries it
    /// (an error is then JSON {id, error}): what still comes of an earlier one is told apart.
    LocalBackup {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// That backup is now in the computer's backup folder (for the console).
    LocalBackupDone { name: String, size: u64 },
    /// C2 Cloud: all of the customer's own data in one file to keep (conversations,
    /// memory, instructions, settings; never the Claude sign-in): sent back as
    /// `ChatEvent`s of kind `export_chunk`, JSON {name, seq, data (base64), last, size},
    /// or one of kind `export_error`. `id`: as for `LocalBackup`.
    ExportMine {
        /// With the work folder (`~/c2ly-work`), at most 1 GB.
        #[serde(default)]
        work: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// C2 Cloud: a part of an export file the customer brings back (from this app), in
    /// order; the last starts the import (answered with a `ChatEvent` of kind
    /// `import_done`, JSON of what was added, or `import_error`). Their data only: never
    /// a sign-in, nothing the administrator locked, their own instructions kept.
    ImportChunk { id: String, seq: u32, data: String, last: bool },
    /// A part of a backup from this computer, to put back the conversations of it that
    /// exist no more (the last part starts it; answered with a `ChatEvent` of kind
    /// `lrestore_done`: JSON {id, restored, present, transcripts}, or `lrestore_error`; `named`:
    /// that one is JSON {id, error} too, else its words alone).
    LocalRestoreChunk {
        id: String,
        seq: u32,
        data: String,
        last: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        named: bool,
    },
    /// What became of the restore sent as `id`, when the line broke before its answer
    /// (answered with a `ChatEvent` of kind `lrestore_state`: JSON {id, running: true},
    /// {id, done}, {id, error}, or only {id} when the server has nothing of it).
    LocalRestoreState { id: String },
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
        /// A page to show (echoed), never one of an export going on (`ChatExport`). The most
        /// recent one comes in its place among the conversation's events.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        live: bool,
    },
    /// The whole stored transcript of a conversation for an export: answered with every
    /// `ChatHistory` page at once, newest page first, without waiting to be asked for
    /// each (the last has `more: false`). With an `id`, a `ChatEvent` of kind `chat_export_on`
    /// (JSON {id}) goes first and a failure is one of kind `chat_export_error` (JSON
    /// {id, error}), so that no other error of the conversation is taken for it.
    ChatExport {
        session: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// A conversation's full record as Claude Code keeps it (its JSONL: thinking, tool
    /// inputs and results included), answered with `ChatTranscript` parts in order. `id`: as for
    /// `ChatExport`.
    ChatTranscript {
        session: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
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
    /// C2 Cloud: the skills and commands the owner may type after "/" in a cloud conversation:
    /// their home's, their work folder's and those of their plugins. Answered with a `ChatEvent`
    /// of kind `skill_list` (JSON {id, skills: [{name, desc, kind: "skill"|"cmd", from:
    /// "home"|"project"|"plugin"}]}), or `file_error`.
    SkillList { id: String },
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
    /// `term_exit` {term, code, why (if the server ended it)}; or `term_error` {id, error}.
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
    /// The tasks a main conversation handed out, for its task panel. Answered with a
    /// `ChatEvent` of kind `lead_tasks` (JSON) or `lead_tasks_error` on `session`, and sent
    /// again whenever they change, until `watch` is false or the computer goes away. Only for
    /// a server whose `ChatSessions` carries `lead`.
    LeadTasksGet {
        session: String,
        #[serde(default = "lead_watch_default")]
        watch: bool,
    },
    /// Stop one task a main conversation handed out; the others and the main conversation
    /// go on. (`ChatStop` on the main conversation stops them all.) Answered as `LeadTasksGet`.
    LeadTaskStop {
        session: String,
        job_id: String,
    },
    /// Whether the member's main conversations carry on by themselves when a task ends.
    /// The new list (`ChatSessions`) goes to all the member's devices.
    LeadAutoSet {
        on: bool,
    },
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
        /// This server reads what a `ChatStop` is for (its turn and messages) and answers it. One
        /// that does not say so would end whatever is there: a stop of before is not told it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        stops: bool,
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
        /// This server takes the id of a `ChatRewind`, and the same one only once: the app may
        /// send it again when it heard nothing. Not said by one that would do it twice.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        rewind_ids: bool,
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
    ChatEvent {
        session: String,
        kind: String,
        text: String,
        /// With `status` `running`: which turn it is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn: Option<String>,
    },
    /// The stop of that very turn was dealt with (it was stopped, or is over): it need not be
    /// said again. Only to a `ChatStop` that named a turn or messages, with the same.
    ChatStopped {
        session: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        ids: Vec<String>,
    },
    /// The turn a conversation is at from now on: when a message of any of the owner's devices
    /// is taken, before the assistant gets to it, and for each at work when a computer comes on.
    /// An older app does not read it.
    ChatTurn { session: String, turn: String },
    ChatSessions {
        sessions: Vec<ChatSessionInfo>,
        /// The customer's categories, and what they changed of conversations that moved to
        /// a computer. Its being there says that this server knows the messages for it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        organize: Option<Organize>,
        /// Which conversations are steps of a task, and whether main conversations carry on
        /// by themselves. Its being there says that this server hands out tasks and knows
        /// the messages for them (`LeadTasksGet`, `LeadTaskStop`, `LeadAutoSet`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lead: Option<Lead>,
    },
    /// These conversations of the owner's were deleted, as asked over this line: what was written in
    /// them there and not sent goes too. Said before anything else that answers. An older app does
    /// not read it.
    ChatDeleted { sessions: Vec<String> },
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
        /// Echoes the request. The most recent page (`before`: none) has in it every event of the
        /// conversation that came before it, and none of those that come after it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        live: bool,
        /// With the most recent page: what was streamed of the block being written, which is not
        /// stored yet. What follows of it comes as `delta`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        so_far: Option<SoFar>,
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

fn lead_watch_default() -> bool {
    true
}

/// The tasks main conversations handed out, as the list of conversations needs them (part of
/// `ChatSessions`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Lead {
    /// Main conversations carry on by themselves when a task ends.
    pub auto: bool,
    /// The conversation of a step -> the main conversation that handed its task out.
    #[serde(default)]
    pub steps: std::collections::BTreeMap<String, String>,
    /// No new ones: not switched on for this customer. The tasks there are stay.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
}

/// How the customer sorts their conversations (part of `ChatSessions`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Organize {
    #[serde(default)]
    pub categories: Vec<Category>,
    /// Conversations on a computer of the customer. A computer is told of those with a
    /// change it has to show; the phone also of those the computers named.
    #[serde(default)]
    pub moved: Vec<MovedChat>,
    /// This computer has not said yet what its conversations are called (`ChatLocalTitles`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ask_titles: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Category {
    pub id: String,
    pub name: String,
}

/// A conversation that moved to the customer's computer, as the server knows it. Its
/// package never changes: what was changed since is laid over it when it is shown, and
/// applied when it comes back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MovedChat {
    pub id: String,
    /// The title given since it moved; empty: the title made from its first message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Archived or restored since it moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// What its computer says of it (phone only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local: Option<LocalTitle>,
    pub moved_at: i64,
}

/// A conversation on the customer's computer, as its package names it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LocalTitle {
    pub id: String,
    pub title: String,
    /// The title made from its first message, when the package has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived: bool,
    pub updated_at: i64,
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
    /// The category its owner put it in; told to nobody else in a shared project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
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

/// The beginning of a reply and of its thinking, while they are being written; before that, what
/// the assistant is to be given once it has started.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SoFar {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub thinking: String,
    /// The assistant is starting.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starting: bool,
    /// The owner's words that wait for it to start: in no history yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting: Vec<String>,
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

/// The code of the answer to `call/result` when the computer does not have the call asked
/// for: it never arrived, or was ended there.
pub const CALL_NOT_KEPT: i64 = -3;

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

pub mod vault;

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
    //! the peer `PROBE` to answer, instead of the heartbeat's whole timeout. An app gives more
    //! while much of what it sent may still be on its way on a slow line (`Activity::on_its_way`).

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
    /// A slow line an app still has to work on (bytes a second).
    const SLOW_LINE: u64 = 64 * 1024;
    /// After this much an app's ping asks how far it got: its answer says that all before it did.
    const MARK_EVERY: u64 = 256 * 1024;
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

    /// Something let go once the frame it goes with has left.
    pub type Held = Option<Box<dyn std::any::Any + Send>>;

    /// Clonable handle for sending on any plane.
    #[derive(Clone)]
    pub struct MuxSender {
        out: mpsc::Sender<(u8, Vec<u8>, Held)>,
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
            self.send_held(plane, payload, None).await
        }

        /// `send`, and `held` is let go once the frame was written, or the link has ended: for
        /// who bounds how much of it may wait here.
        pub async fn send_held(&self, plane: u8, payload: Vec<u8>, held: Held) -> anyhow::Result<()> {
            self.out
                .send((plane, payload, held))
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
        /// How many times bytes came in: which came first is told by this, not by the clock.
        reads: Arc<std::sync::atomic::AtomicU64>,
        /// What the socket took, and how far it got: it may wait on the way for a good while.
        sent: Arc<std::sync::Mutex<Sent>>,
        /// Whether the link has logged in (the mux's `set_authed`); until then the bytes
        /// read count against `pre_cap` (`watched_capped`), so a stranger cannot make the
        /// server take in one huge message before the frame checks can see it.
        open: Arc<AtomicBool>,
        pre_read: Arc<std::sync::atomic::AtomicU64>,
        pre_cap: u64,
    }

    /// What a socket took.
    #[derive(Default)]
    struct Sent {
        /// When it last took any (none yet).
        at: Option<tokio::time::Instant>,
        /// How long what is on its way needs on a line of `SLOW_LINE`, counted from `at`.
        needs: Duration,
        /// All the bytes it ever took, and how many of them are known to have arrived.
        total: u64,
        arrived: u64,
        /// The pings that are out: each one's number, and all that had been taken before it.
        marks: std::collections::VecDeque<(u64, u64)>,
        /// The last one's number, and what had been taken before it.
        last: (u64, u64),
    }

    impl Activity {
        fn sent(&self) -> std::sync::MutexGuard<'_, Sent> {
            self.sent.lock().unwrap_or_else(|e| e.into_inner())
        }
        fn mark(&self) {
            self.last_ms.store(self.base.elapsed().as_millis() as u64, Ordering::SeqCst);
            self.reads.fetch_add(1, Ordering::SeqCst);
        }
        fn reads(&self) -> u64 {
            self.reads.load(Ordering::SeqCst)
        }
        /// When bytes last came in.
        pub fn last(&self) -> tokio::time::Instant {
            self.base + Duration::from_millis(self.last_ms.load(Ordering::SeqCst))
        }
        /// How long so many bytes need on a slow line.
        fn slowly(n: u64) -> Duration {
            Duration::from_micros(n.saturating_mul(1_000_000) / SLOW_LINE)
        }
        fn wrote(&self, n: usize) {
            let mut s = self.sent();
            let left = s.at.map_or(Duration::ZERO, |at| s.needs.saturating_sub(at.elapsed()));
            s.at = Some(tokio::time::Instant::now());
            s.needs = left + Self::slowly(n as u64);
            s.total += n as u64;
        }
        /// The words of the next ping. Every peer sends them back, once it has read all before it.
        fn ping(&self) -> Vec<u8> {
            let mut s = self.sent();
            s.last = (s.last.0 + 1, s.total);
            let mark = s.last;
            s.marks.push_back(mark);
            if s.marks.len() > 64 {
                s.marks.pop_front();
            }
            mark.0.to_string().into_bytes()
        }
        /// Whether much went out since the last one.
        fn ping_due(&self) -> bool {
            let s = self.sent();
            s.total - s.last.1 >= MARK_EVERY
        }
        /// A ping was answered: what went out before it is not on its way any more.
        fn answered(&self, words: &[u8]) {
            let Some(no) = std::str::from_utf8(words).ok().and_then(|w| w.parse::<u64>().ok()) else { return };
            let mut s = self.sent();
            let Some(&(_, before)) = s.marks.iter().find(|m| m.0 == no) else { return };
            s.marks.retain(|m| m.0 > no);
            s.arrived = s.arrived.max(before);
            if let Some(at) = s.at {
                s.needs = s.needs.min(at.elapsed() + Self::slowly(s.total - s.arrived));
            }
        }
        /// Until when the socket may take nothing more of a frame before the link counts as dead:
        /// what lies between here and the peer (a proxy may take a megabyte at a time) has to be
        /// carried on first. That long only while something still comes in; what comes in alone
        /// does not make it longer; and never longer than a silent link has.
        fn stuck_after(&self, hb: Heartbeat) -> Option<tokio::time::Instant> {
            let s = self.sent();
            let (at, heard) = (s.at?, self.last() + hb.interval + PROBE);
            Some((at + (s.needs + PROBE).min(hb.timeout)).min(heard.max(at + s.needs.min(hb.interval) + PROBE)))
        }
        /// How long what was sent may still need to get to the peer on a slow line.
        fn on_its_way(&self) -> Duration {
            let s = self.sent();
            s.at.map_or(Duration::ZERO, |at| s.needs.saturating_sub(at.elapsed()))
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
            reads: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            sent: Default::default(),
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
            let r = std::pin::Pin::new(&mut self.inner).poll_write(cx, buf);
            if let std::task::Poll::Ready(Ok(n @ 1..)) = r {
                self.act.wrote(n);
            }
            r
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
        mux_inner(ws, Heartbeat::default(), false, None, false)
    }

    /// `mux_guarded`, counting the peer alive by the bytes its socket gives (`watched`).
    pub fn mux_guarded_watched<S>(ws: S, act: Activity) -> (MuxSender, PlaneRx, PlaneRx)
    where
        S: Stream<Item = Result<Message, WsError>> + Sink<Message> + Unpin + Send + 'static,
    {
        mux_inner(ws, Heartbeat::default(), false, Some(act), false)
    }

    /// `mux` for an app: the peer counts as alive by the bytes its socket gives (`watched`), and a
    /// probed line is given the time that what was sent on it may need.
    pub fn mux_watched<S>(ws: S, act: Activity) -> (MuxSender, PlaneRx, PlaneRx)
    where
        S: Stream<Item = Result<Message, WsError>> + Sink<Message> + Unpin + Send + 'static,
    {
        mux_inner(ws, Heartbeat::default(), true, Some(act), true)
    }

    /// `mux` with an explicit heartbeat.
    pub fn mux_with<S>(ws: S, hb: Heartbeat) -> (MuxSender, PlaneRx, PlaneRx)
    where
        S: Stream<Item = Result<Message, WsError>> + Sink<Message> + Unpin + Send + 'static,
    {
        mux_inner(ws, hb, true, None, false)
    }

    /// `patient`: a large frame on a slow line is not taken for a dead one when probed. For the
    /// apps; the server wants to know soon whether a computer's earlier link is still there
    /// (its `settle` waits two probes' time).
    fn mux_inner<S>(ws: S, hb: Heartbeat, authed: bool, activity: Option<Activity>, patient: bool) -> (MuxSender, PlaneRx, PlaneRx)
    where
        S: Stream<Item = Result<Message, WsError>> + Sink<Message> + Unpin + Send + 'static,
    {
        let (mut sink, mut stream) = ws.split();
        let (out_tx, mut out_rx) = mpsc::channel::<(u8, Vec<u8>, Held)>(64);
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
        // How many messages have come in; and how many, and how many reads of the socket
        // (`Activity::reads`), before the last probe that went out: an answer that came before the
        // reader heard of the probe still counts. Counted, not timed: what came in the same
        // millisecond, but before it, is not an answer.
        let came_in = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let probed_at = Arc::new(std::sync::Mutex::new((0u64, 0u64)));

        // Writer: queues -> socket, plus a ping every interval (and one per probe).
        // Interactive frames first; a bulk frame only when none is waiting.
        let (wzip, wprobe, wprobing, wdead, wgone, wprobed_at) = (zip.clone(), probe.clone(), probing.clone(), dead.clone(), gone.clone(), probed_at.clone());
        let (wcame_in, wactivity) = (came_in.clone(), activity.clone());
        let slow = activity.clone().filter(|_| patient);
        let wslow = slow.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(hb.interval);
            tick.tick().await; // the first tick is immediate; start pinging one interval in
            let mut bulk_open = true;
            // An app's pings also tell how much of what went out has arrived (`Activity::ping`).
            let ping = |words: &[u8]| Message::Ping(wslow.as_ref().map_or_else(|| words.to_vec(), |a| a.ping()));
            loop {
                // A probe goes before anything queued: it asks whether the link is alive now.
                let mut _held: Held = None;
                let (msg, probing_now) = tokio::select! {
                    biased;
                    _ = wdead.notified() => break,
                    _ = wprobe.notified() => (ping(b"probe"), true),
                    _ = std::future::ready(()), if wslow.as_ref().is_some_and(|a| a.ping_due()) => (ping(b""), false),
                    next = out_rx.recv() => match next {
                        Some((plane, payload, held)) => {
                            _held = held;
                            (Message::Binary(frame(plane, &payload, wzip.load(Ordering::SeqCst))), false)
                        }
                        None => break,
                    },
                    _ = tick.tick() => (ping(b""), false),
                    next = bulk_rx.recv(), if bulk_open => match next {
                        Some((plane, payload)) => (Message::Binary(frame(plane, &payload, wzip.load(Ordering::SeqCst))), false),
                        None => { bulk_open = false; continue }
                    },
                };
                let before = (wcame_in.load(Ordering::SeqCst), wactivity.as_ref().map_or(0, Activity::reads));
                let send = sink.send(msg);
                tokio::pin!(send);
                // Probed while a frame will not go out: a link that cannot take a frame within a
                // probe's time is as good as dead. With `patient` that goes for the probe's own
                // ping too, and it is one that takes nothing more of the frame for longer than a
                // slow line may need (`stuck_after`).
                let mut due = (probing_now && wslow.is_some()).then(|| tokio::time::Instant::now() + PROBE);
                let mut asked = false;
                let sent = loop {
                    tokio::select! {
                        r = &mut send => break r.is_ok(),
                        _ = wdead.notified() => break false,
                        _ = wprobe.notified(), if !asked => {
                            asked = true;
                            due = due.or(Some(tokio::time::Instant::now() + PROBE));
                        }
                        _ = async { tokio::time::sleep_until(due.unwrap()).await }, if due.is_some() => {
                            // Looked at again every second: word of what has arrived makes it shorter.
                            let now = tokio::time::Instant::now();
                            match wslow.as_ref().and_then(|a| a.stuck_after(hb)) {
                                Some(more) if more > now => due = Some(more.min(now + Duration::from_secs(1))),
                                _ => break false,
                            }
                        }
                    }
                };
                // It went out after all: that says nothing of the link yet, so the probe follows,
                // also after a probe's own ping: what came in before it was asked for again does
                // not answer it.
                if asked {
                    wprobe.notify_one();
                }
                if !sent {
                    break;
                }
                // The answer is due from when the probe went out, not from when it was asked.
                if probing_now {
                    *wprobed_at.lock().unwrap_or_else(|e| e.into_inner()) = before;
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
        tokio::spawn(async move {
            let mut deadline = tokio::time::Instant::now() + hb.timeout;
            // While a probe waits for its answer: how many reads there were before it went out.
            let mut unanswered: Option<u64> = None;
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
                            match unanswered {
                                Some(before) if a.reads() > before => { unanswered = None; deadline = last + hb.timeout; continue; }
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
                        let (messages, reads) = *probed_at.lock().unwrap_or_else(|e| e.into_inner());
                        if came_in.load(Ordering::SeqCst) == messages {
                            // Not longer than until the peer's own next ping is due too.
                            let more = slow.as_ref().map_or(Duration::ZERO, |a| a.on_its_way().min(hb.interval));
                            // Bytes since the last probe answered that one: its time is over.
                            if let (Some(before), Some(a)) = (unanswered, &activity) {
                                if a.reads() > before {
                                    deadline = a.last() + hb.timeout;
                                }
                            }
                            deadline = deadline.min(tokio::time::Instant::now() + PROBE + more);
                            unanswered = Some(reads);
                        }
                        continue;
                    }
                };
                deadline = tokio::time::Instant::now() + hb.timeout;
                unanswered = None;
                came_in.fetch_add(1, Ordering::SeqCst);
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
                    Message::Pong(words) => {
                        if let Some(a) = &slow {
                            a.answered(&words);
                        }
                    }
                    _ => {} // ping/text: arriving at all is what keeps the link alive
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

        /// What goes with a frame is let go when that has left, not when it is only queued; and
        /// when the link ends first.
        #[tokio::test]
        async fn what_a_frame_holds_is_let_go_once_it_has_left() {
            let (a, b) = tokio::io::duplex(16 * 1024);
            let (srv, cli) = tokio::join!(accept_async(a), client_async("ws://t/", b));
            let (stx, _sctl, _sdev) = mux(srv.unwrap());
            let mut slow = cli.unwrap().0; // reads when it is told to
            let count = Arc::new(());
            let held = || Some(Box::new(Arc::clone(&count)) as Box<dyn std::any::Any + Send>);
            for _ in 0..2 {
                stx.send_held(PLANE_CONTROL, vec![b'x'; 300_000], held()).await.unwrap();
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert_eq!(Arc::strong_count(&count), 3, "both still wait here");
            slow.next().await.unwrap().unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert_eq!(Arc::strong_count(&count), 2, "the first one has left");
            drop(slow);
            tokio::time::sleep(Duration::from_millis(200)).await;
            assert_eq!(Arc::strong_count(&count), 1, "nothing is held for a link that is gone");
        }

        #[tokio::test]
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

        /// Asked for at any moment, also at once and in the middle of a frame, a probe goes out.
        #[tokio::test]
        async fn a_probe_is_never_lost() {
            use tokio::io::AsyncReadExt;
            let slow = Heartbeat { interval: Duration::from_secs(60), timeout: Duration::from_secs(120) };
            let mut ends = Vec::new();
            // In the very first millisecond of a link, when nothing has come in yet.
            for _ in 0..40 {
                let (a, b) = tokio::io::duplex(64 * 1024);
                let (srv, cli) = tokio::join!(accept_async(a), client_async("ws://t/", b));
                let (stx, mut sctl, _sdev) = mux_with(srv.unwrap(), slow);
                stx.probe();
                ends.push(tokio::spawn(async move {
                    let _held = cli.unwrap().0;
                    let gone = tokio::time::timeout(PROBE + Duration::from_secs(30), sctl.recv()).await;
                    drop(stx);
                    gone
                }));
            }
            // While a frame is going out, which then does: the peer takes the bytes, no more.
            for wait in [0u64, 5, 50] {
                let (a, b) = tokio::io::duplex(4 * 1024);
                let (srv, cli) = tokio::join!(accept_async(a), client_async("ws://t/", b));
                let (stx, mut sctl, _sdev) = mux_with(srv.unwrap(), slow);
                let mut raw = cli.unwrap().0;
                stx.send(PLANE_DEVICE, (0..200_000u32).map(|i| (i * 7919 >> 3) as u8).collect()).await.unwrap();
                tokio::time::sleep(Duration::from_millis(wait)).await;
                stx.probe();
                tokio::time::sleep(Duration::from_millis(20)).await;
                ends.push(tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let read = async { while raw.get_mut().read(&mut buf).await.is_ok_and(|n| n > 0) {} std::future::pending::<()>().await };
                    let gone = tokio::select! { g = tokio::time::timeout(PROBE + Duration::from_secs(30), sctl.recv()) => g, _ = read => unreachable!() };
                    drop(stx);
                    gone
                }));
            }
            for (i, e) in ends.into_iter().enumerate() {
                assert_eq!(e.await.unwrap(), Ok(None), "link {i}: the probe was lost");
            }
        }

        /// A line that carries `per_sec` bytes a second each way, with room for `room` on its way.
        fn slow_line(per_sec: usize, room: usize) -> (tokio::io::DuplexStream, tokio::io::DuplexStream) {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let ((a, a2), (b, b2)) = (tokio::io::duplex(room), tokio::io::duplex(1024));
            let ((mut ar, mut aw), (mut br, mut bw)) = (tokio::io::split(a2), tokio::io::split(b2));
            tokio::spawn(async move {
                let mut buf = vec![0u8; per_sec / 20];
                while let Ok(n @ 1..) = ar.read(&mut buf).await {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    if bw.write_all(&buf[..n]).await.is_err() { return }
                }
            });
            tokio::spawn(async move { let _ = tokio::io::copy(&mut br, &mut aw).await; });
            (a, b)
        }

        /// A large message on a slow line, and the app asks whether the line is alive meanwhile
        /// (it does 3 s after every message that is not answered).
        #[tokio::test]
        async fn a_large_message_on_a_slow_line_goes_through_though_it_is_probed() {
            for room in [16 * 1024, 1 << 20] {
                let (a, b) = slow_line(64 * 1024, room);
                let ((a, act), (b, bact)) = (watched(a), watched(b));
                let (cli, srv) = tokio::join!(client_async("ws://t/", a), accept_async(b));
                let (ctx, mut cctl, _cdev) = mux_watched(cli.unwrap().0, act);
                let (_stx, mut sctl, _sdev) = mux_watched(srv.unwrap(), bact);
                let big: Vec<u8> = (0..900_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect(); // 14 s of it
                ctx.send(PLANE_CONTROL, big.clone()).await.unwrap();
                for _ in 0..4 {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    ctx.probe();
                }
                let got = tokio::select! { g = tokio::time::timeout(Duration::from_secs(40), sctl.recv()) => g, _ = cctl.recv() => panic!("room {room}: the line was given up while the message was on its way") };
                assert!(got.unwrap() == Some(big), "room {room}");
            }
        }

        /// The same through something that takes a lot at once and carries all of that on before
        /// it takes more: this computer can write nothing for many seconds, and all is well.
        #[tokio::test(start_paused = true)]
        async fn a_large_message_goes_through_a_proxy_that_takes_it_in_large_pieces() {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            for (piece, probe_at) in [(8, 3), (8, 10), (704, 3), (704, 10), (1024, 3), (1024, 10), (2048, 3), (2048, 10)] {
                let ((a, a2), (b, b2)) = (tokio::io::duplex(1 << 20), tokio::io::duplex(64 * 1024));
                let ((mut ar, mut aw), (mut br, mut bw)) = (tokio::io::split(a2), tokio::io::split(b2));
                tokio::spawn(async move {
                    let mut buf = vec![0u8; piece * 1024];
                    loop {
                        let mut n = 0;
                        // All there is, up to its size.
                        while n < buf.len() {
                            match tokio::time::timeout(Duration::from_millis(1), ar.read(&mut buf[n..])).await {
                                Ok(Ok(0)) | Ok(Err(_)) => return,
                                Ok(Ok(k)) => n += k,
                                Err(_) if n > 0 => break,
                                Err(_) => {}
                            }
                        }
                        for part in buf[..n].chunks(8 * 1024) {
                            tokio::time::sleep(Duration::from_millis(125)).await;
                            if bw.write_all(part).await.is_err() { return }
                        }
                    }
                });
                tokio::spawn(async move { let _ = tokio::io::copy(&mut br, &mut aw).await; });
                let ((a, act), (b, bact)) = (watched(a), watched(b));
                let (cli, srv) = tokio::join!(client_async("ws://t/", a), accept_async(b));
                let (ctx, mut cctl, _cdev) = mux_watched(cli.unwrap().0, act);
                let (stx, mut sctl, _sdev) = mux_guarded_watched(srv.unwrap(), bact);
                stx.set_authed();
                let big = vec![b'x'; 5_000_000]; // 76 s of it
                ctx.send(PLANE_CONTROL, big.clone()).await.unwrap();
                tokio::time::sleep(Duration::from_secs(probe_at)).await;
                // Asked there, and again and again.
                let mut again = tokio::time::interval(Duration::from_secs(15));
                let end = tokio::time::Instant::now() + Duration::from_secs(90);
                let got = loop {
                    tokio::select! {
                        g = tokio::time::timeout_at(end, sctl.recv()) => break g,
                        _ = cctl.recv() => panic!("{piece} KiB at a time, asked after {probe_at} s: the line was given up"),
                        _ = again.tick() => ctx.probe(),
                    }
                };
                assert!(got.unwrap() == Some(big), "{piece} {probe_at}");
            }
        }

        /// The peer still sends, and takes nothing: given up as well, though not at once.
        #[tokio::test(start_paused = true)]
        async fn a_line_that_only_works_one_way_is_given_up() {
            for room in [16 * 1024, 1 << 20] {
                let (a, b) = tokio::io::duplex(room);
                let (a, act) = watched(a);
                let (cli, srv) = tokio::join!(client_async("ws://t/", a), accept_async(b));
                let (ctx, mut cctl, _cdev) = mux_watched(cli.unwrap().0, act);
                let (mut talks, _reads) = srv.unwrap().split();
                tokio::spawn(async move {
                    while talks.send(Message::Ping(Vec::new())).await.is_ok() {
                        tokio::time::sleep(Duration::from_secs(3)).await;
                    }
                });
                ctx.send(PLANE_CONTROL, vec![b'x'; 3_000_000]).await.unwrap();
                tokio::time::sleep(Duration::from_millis(300)).await;
                ctx.probe();
                let t = tokio::time::Instant::now();
                assert_eq!(tokio::time::timeout(Duration::from_secs(120), cctl.recv()).await, Ok(None));
                let most = PROBE + Duration::from_millis(room as u64 * 1000 / SLOW_LINE) + Duration::from_secs(1);
                assert!(t.elapsed() < most, "room {room}: {:?}", t.elapsed());
            }
        }

        /// What has arrived is not on its way any more: a line that stops after a lot of traffic
        /// is given up as soon as one that stops at once. Here the peer still sends, and takes
        /// nothing.
        #[tokio::test(start_paused = true)]
        async fn a_line_that_stops_after_much_traffic_is_given_up_as_soon() {
            // `told`: the peer has also read the ping after the last of it, and so said that all
            // had come; else the last MiB may still be on its way, and no more than that.
            for (mib, every, told) in [(0, 15, true), (2, 15, true), (8, 3, true), (64, 3, true), (2, 15, false), (8, 3, false), (64, 3, false)] {
                let (a, b) = tokio::io::duplex(16 * 1024);
                let (a, act) = watched(a);
                let (cli, srv) = tokio::join!(client_async("ws://t/", a), accept_async(b));
                let (ctx, mut cctl, _cdev) = mux_watched(cli.unwrap().0, act);
                let mut srv = srv.unwrap();
                for _ in 0..mib {
                    ctx.send(PLANE_CONTROL, vec![b'x'; 1 << 20]).await.unwrap();
                    while !srv.next().await.unwrap().unwrap().is_binary() {}
                    srv.send(Message::Binary(vec![PLANE_CONTROL, b'k'])).await.unwrap();
                    assert_eq!(cctl.recv().await.unwrap(), b"k");
                    if told {
                        while !srv.next().await.unwrap().unwrap().is_ping() {}
                        srv.flush().await.unwrap();
                    }
                }
                let (mut talks, _reads) = srv.split();
                tokio::spawn(async move {
                    while talks.send(Message::Ping(Vec::new())).await.is_ok() {
                        tokio::time::sleep(Duration::from_secs(every)).await;
                    }
                });
                let t = tokio::time::Instant::now();
                ctx.send(PLANE_CONTROL, vec![b'x'; 3_000_000]).await.unwrap();
                tokio::time::sleep(Duration::from_secs(3)).await;
                ctx.probe();
                assert_eq!(tokio::time::timeout(Duration::from_secs(600), cctl.recv()).await, Ok(None));
                let most = if told { 14 } else { 14 + 16 };
                assert!(t.elapsed() < Duration::from_secs(most), "{mib} MiB before, a ping every {every} s: {:?}", t.elapsed());
            }
        }

        /// However much is out and not known to have arrived: a line that takes nothing more has
        /// no longer than a silent one.
        #[tokio::test(start_paused = true)]
        async fn a_line_that_takes_nothing_more_has_an_end() {
            use tokio::io::AsyncReadExt;
            let ((a, a2), (b, b2)) = (tokio::io::duplex(16 * 1024), tokio::io::duplex(16 * 1024));
            let ((ar, mut aw), (mut br, mut bw)) = (tokio::io::split(a2), tokio::io::split(b2));
            tokio::spawn(async move { let _ = tokio::io::copy(&mut br, &mut aw).await; });
            tokio::spawn(async move {
                // 10 MiB get through, of one message: there is no word on how far they got.
                let mut some = ar.take(10 << 20);
                let _ = tokio::io::copy(&mut some, &mut bw).await;
                std::future::pending::<()>().await;
            });
            let (a, act) = watched(a);
            let (cli, srv) = tokio::join!(client_async("ws://t/", a), accept_async(b));
            let (ctx, mut cctl, _cdev) = mux_watched(cli.unwrap().0, act);
            let (mut talks, mut reads) = srv.unwrap().split();
            tokio::spawn(async move { while reads.next().await.is_some() {} });
            tokio::spawn(async move {
                while talks.send(Message::Ping(Vec::new())).await.is_ok() {
                    tokio::time::sleep(Duration::from_secs(3)).await;
                }
            });
            ctx.send(PLANE_CONTROL, vec![b'x'; 14 << 20]).await.unwrap();
            tokio::time::sleep(Duration::from_secs(3)).await;
            ctx.probe();
            let t = tokio::time::Instant::now();
            assert_eq!(tokio::time::timeout(Duration::from_secs(1200), cctl.recv()).await, Ok(None));
            assert!(t.elapsed() < Heartbeat::default().timeout + Duration::from_secs(1), "{:?}", t.elapsed());
        }

        /// The probe itself does not go out, for there is no room left, or not enough for all of
        /// it: that is known as soon as when it is not answered.
        #[tokio::test(start_paused = true)]
        async fn a_probe_that_cannot_go_out_is_not_waited_for_for_ever() {
            for talks_from in [None, Some(12)] {
                for left in [0usize, 1, 5, 7, 10, 64] {
                    let (a, b) = tokio::io::duplex(16 * 1024);
                    let (a, act) = watched(a);
                    let (cli, srv) = tokio::join!(client_async("ws://t/", a), accept_async(b));
                    let (ctx, mut cctl, _cdev) = mux_watched(cli.unwrap().0, act);
                    let (mut talks, _reads) = srv.unwrap().split(); // it reads nothing from here on
                    // The plane, the frame's head (8 bytes with the mask) and `left` make it full.
                    ctx.send(PLANE_CONTROL, vec![b'x'; 16 * 1024 - 9 - left]).await.unwrap();
                    let t = tokio::time::Instant::now();
                    if let Some(from) = talks_from.filter(|_| left < 7) {
                        tokio::spawn(async move {
                            tokio::time::sleep(Duration::from_secs(from)).await;
                            while talks.send(Message::Ping(Vec::new())).await.is_ok() {
                                tokio::time::sleep(Duration::from_secs(3)).await;
                            }
                        });
                    }
                    tokio::time::sleep(Duration::from_secs(10)).await;
                    ctx.probe();
                    assert_eq!(tokio::time::timeout(Duration::from_secs(300), cctl.recv()).await, Ok(None), "{left} left");
                    assert!(t.elapsed() < Duration::from_secs(18), "{left} left: {:?}", t.elapsed());
                }
            }
        }

        /// Asked for again while the first ping cannot go out: what came in before that is no
        /// answer to it; what comes after is.
        #[tokio::test(start_paused = true)]
        async fn a_probe_asked_for_again_is_not_answered_by_what_came_before() {
            use tokio::io::AsyncReadExt;
            for (app, room) in [(true, 9), (false, 5)] {
                for alive in [false, true] {
                    let (a, b) = tokio::io::duplex(16 * 1024);
                    let (a, act) = watched(a);
                    let (one, mut two) = if app {
                        let (cli, srv) = tokio::join!(client_async("ws://t/", a), accept_async(b));
                        (mux_watched(cli.unwrap().0, act), srv.unwrap())
                    } else {
                        let (srv, cli) = tokio::join!(accept_async(a), client_async("ws://t/", b));
                        let m = mux_guarded_watched(srv.unwrap(), act);
                        m.0.set_authed();
                        (m, cli.unwrap().0)
                    };
                    let (tx, mut ctl, _dev) = one;
                    tx.send(PLANE_CONTROL, vec![b'x'; 16 * 1024 - room]).await.unwrap(); // no room left
                    tokio::time::sleep(Duration::from_millis(1)).await;
                    let t = tokio::time::Instant::now();
                    tx.probe();
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    two.send(Message::Binary(vec![PLANE_CONTROL, b'k'])).await.unwrap();
                    assert_eq!(ctl.recv().await.unwrap(), b"k");
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    tx.probe();
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    if alive {
                        // Reads on, and so answers.
                        tokio::spawn(async move { while two.next().await.is_some_and(|m| m.is_ok()) { let _ = two.flush().await; } });
                        assert!(tokio::time::timeout(Duration::from_secs(60), ctl.recv()).await.is_err(), "app {app}: a live link was dropped");
                        continue;
                    }
                    let mut buf = vec![0u8; 8192];
                    let read = async { while two.get_mut().read(&mut buf).await.is_ok_and(|n| n > 0) {} std::future::pending::<()>().await };
                    let gone = tokio::select! { g = tokio::time::timeout(Duration::from_secs(300), ctl.recv()) => g, _ = read => unreachable!() };
                    assert_eq!(gone, Ok(None));
                    assert!(t.elapsed() < Duration::from_secs(10), "app {app}: {:?}", t.elapsed());
                }
            }
        }

        /// Which came first, the last bytes or the probe, is not told by two clocks that began at
        /// different fractions of a millisecond: what came just before is no answer, what comes
        /// just after is.
        #[tokio::test(start_paused = true)]
        async fn what_came_just_before_a_probe_is_not_taken_for_its_answer() {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let us = |n| tokio::time::advance(Duration::from_micros(n));
            for (app, room) in [(true, 9), (false, 5)] {
                for apart in [0, 600] {
                    for gap in [100, 1100] {
                        // `held`: the first ping cannot go out, and the bytes come before the second.
                        for (held, answers) in [(true, false), (false, false), (true, true), (false, true)] {
                            let case = format!("app {app}, {apart} apart, {gap} after, held {held}, answers {answers}");
                            let (a, b) = tokio::io::duplex(16 * 1024);
                            let (a, act) = watched(a);
                            let (one, mut two) = if app {
                                let (cli, srv) = tokio::join!(client_async("ws://t/", a), accept_async(b));
                                us(apart).await;
                                (mux_watched(cli.unwrap().0, act), srv.unwrap())
                            } else {
                                let (srv, cli) = tokio::join!(accept_async(a), client_async("ws://t/", b));
                                us(apart).await;
                                let m = mux_guarded_watched(srv.unwrap(), act);
                                m.0.set_authed();
                                (m, cli.unwrap().0)
                            };
                            let (tx, mut ctl, _dev) = one;
                            if held {
                                tx.send(PLANE_CONTROL, vec![b'x'; 16 * 1024 - room]).await.unwrap();
                                for _ in 0..20 { tokio::task::yield_now().await }
                                us(10_000 - apart).await;
                                tx.probe();
                                for _ in 0..20 { tokio::task::yield_now().await }
                                us(1_000_100).await;
                            } else {
                                us(1_010_100 - apart).await;
                            }
                            two.send(Message::Binary(vec![PLANE_CONTROL, b'k'])).await.unwrap();
                            assert_eq!(ctl.recv().await.unwrap(), b"k");
                            us(gap).await;
                            let t = tokio::time::Instant::now();
                            tx.probe();
                            for _ in 0..20 { tokio::task::yield_now().await }
                            // All that is there is read, and both pings; no pong.
                            let mut buf = vec![0u8; 8192];
                            while tokio::time::timeout(Duration::ZERO, two.get_mut().read(&mut buf)).await.is_ok_and(|n| n.is_ok_and(|n| n > 0)) {
                                for _ in 0..20 { tokio::task::yield_now().await }
                            }
                            if answers {
                                // The head of a frame: no message yet, but bytes, in the same millisecond.
                                two.get_mut().write_all(&[0x82, 126]).await.unwrap();
                            }
                            tokio::time::sleep(Duration::from_secs(5)).await;
                            if !held {
                                tx.probe();
                            }
                            assert_eq!(tokio::time::timeout(Duration::from_secs(300), ctl.recv()).await, Ok(None));
                            let took = t.elapsed();
                            // Answered: as long as a silent link has, or the second probe, asked after 5 s.
                            let (from, to) = match (answers, held) { (false, _) => (5, 8), (true, true) => (40, 46), (true, false) => (10, 12) };
                            assert!(took > Duration::from_secs(from) && took < Duration::from_secs(to), "{case}: {took:?}");
                        }
                    }
                }
            }
        }

        /// The server's own ping that cannot go out for a while: a computer that reads on after
        /// seven seconds keeps its link, one that never does loses it as a silent one does.
        #[tokio::test(start_paused = true)]
        async fn the_server_does_not_give_up_a_link_for_its_own_ping_being_held_up() {
            for back in [true, false] {
                let (a, b) = tokio::io::duplex(16 * 1024);
                let (a, act) = watched(a);
                let (srv, cli) = tokio::join!(accept_async(a), client_async("ws://t/", b));
                let (tx, mut ctl, _dev) = mux_guarded_watched(srv.unwrap(), act);
                tx.set_authed();
                let mut cli = cli.unwrap().0;
                tx.send(PLANE_CONTROL, vec![b'x'; 16 * 1024 - 5]).await.unwrap();
                tokio::time::sleep(Duration::from_millis(1)).await;
                let t = tokio::time::Instant::now();
                tx.probe();
                tokio::time::sleep(Duration::from_secs(2)).await;
                cli.send(Message::Ping(Vec::new())).await.unwrap();
                assert!(tokio::time::timeout(Duration::from_secs(5), ctl.recv()).await.is_err(), "given up while it was held up");
                if back {
                    tokio::spawn(async move { while cli.next().await.is_some_and(|m| m.is_ok()) { let _ = cli.flush().await; } });
                    assert!(tokio::time::timeout(Duration::from_secs(90), ctl.recv()).await.is_err(), "a link that came back was dropped");
                } else {
                    assert_eq!(tokio::time::timeout(Duration::from_secs(300), ctl.recv()).await, Ok(None));
                    assert!(t.elapsed() < Duration::from_secs(48), "{:?}", t.elapsed());
                }
            }
        }

        /// One large message comes in, slowly, and the link is asked about again and again: its
        /// bytes answer each time, though they came before the last time it was asked.
        #[tokio::test(start_paused = true)]
        async fn bytes_that_came_after_one_probe_are_not_lost_to_the_next() {
            use tokio::io::AsyncWriteExt;
            let (a, b) = tokio::io::duplex(64 * 1024);
            let (a, act) = watched(a);
            let (cli, srv) = tokio::join!(client_async("ws://t/", a), accept_async(b));
            let (ctx, mut cctl, _cdev) = mux_watched(cli.unwrap().0, act);
            let mut srv = srv.unwrap();
            // The head of a frame of 1000 bytes, whose bytes come one every four seconds.
            srv.get_mut().write_all(&[0x82, 126, 3, 232, PLANE_CONTROL]).await.unwrap();
            for n in 0..20 {
                ctx.probe();
                tokio::time::sleep(Duration::from_millis(3900)).await;
                srv.get_mut().write_all(b"x").await.unwrap();
                tokio::time::sleep(Duration::from_millis(100)).await;
                assert!(tokio::time::timeout(Duration::from_millis(1), cctl.recv()).await.is_err(), "given up at byte {n}");
            }
        }

        /// Word that all the earlier traffic had arrived comes late, while the line is already
        /// being waited for: the wait is made shorter by it then too.
        #[tokio::test(start_paused = true)]
        async fn late_word_of_what_has_arrived_still_shortens_the_wait() {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let ((a, a2), (b, b2)) = (tokio::io::duplex(16 * 1024), tokio::io::duplex(16 * 1024));
            let ((mut ar, mut aw), (mut br, mut bw)) = (tokio::io::split(a2), tokio::io::split(b2));
            let (stop, held) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
            let (stopped, holds) = (stop.clone(), held.clone());
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                while let Ok(n @ 1..) = ar.read(&mut buf).await {
                    if stopped.load(Ordering::SeqCst) {
                        std::future::pending::<()>().await;
                    }
                    let _ = bw.write_all(&buf[..n]).await;
                }
            });
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                while let Ok(n @ 1..) = br.read(&mut buf).await {
                    while holds.load(Ordering::SeqCst) {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    let _ = aw.write_all(&buf[..n]).await;
                }
            });
            let (a, act) = watched(a);
            let (cli, srv) = tokio::join!(client_async("ws://t/", a), accept_async(b));
            let (ctx, mut cctl, _cdev) = mux_watched(cli.unwrap().0, act);
            let (_stx, mut sctl, _sdev) = mux_with(srv.unwrap(), Heartbeat { interval: Duration::from_secs(3), timeout: Duration::from_secs(600) });
            held.store(true, Ordering::SeqCst);
            for _ in 0..20 {
                ctx.send(PLANE_CONTROL, vec![b'x'; 1 << 20]).await.unwrap();
                sctl.recv().await.unwrap();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
            stop.store(true, Ordering::SeqCst);
            let t = tokio::time::Instant::now();
            ctx.send(PLANE_CONTROL, vec![b'x'; 3_000_000]).await.unwrap();
            tokio::time::sleep(Duration::from_secs(3)).await;
            ctx.probe();
            tokio::time::sleep(Duration::from_secs(7)).await;
            held.store(false, Ordering::SeqCst);
            assert_eq!(tokio::time::timeout(Duration::from_secs(300), cctl.recv()).await, Ok(None));
            assert!(t.elapsed() < Duration::from_secs(18), "{:?}", t.elapsed());
        }

        /// And when the line is dead: in the middle of the message, or with all of it taken by
        /// this computer and none by the peer, the probe ends it, though not at once.
        #[tokio::test]
        async fn a_dead_line_under_a_large_message_is_still_given_up() {
            for room in [16 * 1024, 2 << 20] {
                let (a, b) = tokio::io::duplex(room);
                let (a, act) = watched(a);
                let (cli, srv) = tokio::join!(client_async("ws://t/", a), accept_async(b));
                let (ctx, mut cctl, _cdev) = mux_watched(cli.unwrap().0, act);
                let _held = srv.unwrap(); // never read
                ctx.send(PLANE_CONTROL, vec![b'x'; 900_000]).await.unwrap();
                tokio::time::sleep(Duration::from_millis(300)).await;
                ctx.probe();
                let t = tokio::time::Instant::now();
                assert_eq!(tokio::time::timeout(Duration::from_secs(40), cctl.recv()).await, Ok(None));
                let most = PROBE + if room < 900_000 { Duration::from_secs(1) } else { Heartbeat::default().interval + Duration::from_secs(1) };
                assert!(t.elapsed() < most, "room {room}: {:?}", t.elapsed());
            }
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

        /// A computer and a server of different ages: neither end trips over the turn's name.
        #[test]
        fn a_stop_with_and_without_a_turn_is_read_by_old_and_new() {
            /// The messages as they were before turns had names.
            #[derive(serde::Deserialize)]
            #[serde(tag = "t", rename_all = "snake_case")]
            enum Before {
                ChatStop { session: String },
                ChatEvent { session: String, kind: String, text: String },
            }
            let old: crate::ClientMsg = serde_json::from_str(r#"{"t":"chat_stop","session":"s"}"#).unwrap();
            assert!(matches!(&old, crate::ClientMsg::ChatStop { session, turn: None, ids } if session == "s" && ids.is_empty()), "an older app stops the present turn");
            assert_eq!(serde_json::to_string(&old).unwrap(), r#"{"t":"chat_stop","session":"s"}"#);
            let stop = serde_json::to_string(&crate::ClientMsg::ChatStop { session: "s".into(), turn: Some("t".into()), ids: vec!["m".into()] }).unwrap();
            assert!(matches!(serde_json::from_str(&stop).unwrap(), Before::ChatStop { session } if session == "s"), "{stop}");

            let old: crate::ServerMsg = serde_json::from_str(r#"{"t":"chat_event","session":"s","kind":"status","text":"running"}"#).unwrap();
            assert!(matches!(old, crate::ServerMsg::ChatEvent { turn: None, .. }));
            let event = crate::ServerMsg::ChatEvent { session: "s".into(), kind: "status".into(), text: "running".into(), turn: Some("t".into()) };
            let event = serde_json::to_string(&event).unwrap();
            assert!(matches!(serde_json::from_str(&event).unwrap(), Before::ChatEvent { session, kind, text } if (&*session, &*kind, &*text) == ("s", "status", "running")), "{event}");
            // A word an older app does not know is left unread, like any other.
            let turn = serde_json::to_string(&crate::ServerMsg::ChatTurn { session: "s".into(), turn: "t".into() }).unwrap();
            assert_eq!(turn, r#"{"t":"chat_turn","session":"s","turn":"t"}"#);
            assert!(serde_json::from_str::<Before>(&turn).is_err());
        }
    }
}
