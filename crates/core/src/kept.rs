//! The server's calls: what goes on when the line drops, and what a stop ends.
//!
//! The server marks a call that may change something with a key (`params.call`). Such a
//! call goes on when the line drops (Wi-Fi to mobile, a router restarting), and the
//! server asks for its answer by the key once the computer is back (`call/result`). A
//! call without a key (a read, or an older server) ends with the line, as before.
//!
//! What nobody asks for does not run on: it ends [`AWAY`] after the line dropped, or
//! [`UNASKED`] after a new one is up. A pause, leaving the server, or being refused by it
//! ends every call at once.
//!
//! A stop names its calls: the server by their numbers (`params.tag`, the key where there
//! is one), the owner at this computer by the conversation (`params.of`). It holds for a
//! call that has not arrived yet, and nothing new starts while the line is down ([`begin`]).
//!
//! The owner's stop is for one turn of the conversation, the last one seen here
//! (`params.turn`): this computer refuses that turn's calls by itself, however late they
//! come, and tells the server until it answers. Later turns are not touched.

use crate::activity;
use crate::device::DeviceHost;
use c2ly_protocol::{RpcError, RpcRequest, RpcResponse, CALL_NOT_KEPT};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::Instant;

/// How long a call goes on with no line. The server waits a minute for the computer.
pub(crate) const AWAY: Duration = Duration::from_secs(if cfg!(test) { 10 } else { 90 });
/// How long a call goes on over a new line before the server has asked for it.
pub(crate) const UNASKED: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 30 });

/// How long the number of a stopped call is remembered, and how many of them.
const STOPPED: Duration = Duration::from_secs(300);
const STOPPED_MAX: usize = 1000;
/// How long a turn stopped here is refused, and the server told of it; and how many such
/// turns (and conversations' present turns) are remembered.
const HALTED: Duration = Duration::from_secs(600);
const TURNS_MAX: usize = 1000;

/// How a call ended: its answer, and its record for the side panel, given out once.
pub(crate) struct Ended {
    pub resp: RpcResponse,
    note: Mutex<Option<String>>,
}

impl Ended {
    pub fn take_note(&self) -> Option<String> {
        self.note.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

/// Until when a call goes on; `None` while a line asks for it.
type Until = Option<Instant>;

struct Call {
    task: tokio::task::JoinHandle<()>,
    ended: watch::Receiver<Option<Arc<Ended>>>,
    until: watch::Sender<Until>,
    /// Outlasts the line: the server can ask for its answer again.
    keep: bool,
    /// The conversation it works for ("": an older server does not say).
    of: String,
    /// Answered over the present line; the server's next request shows it arrived.
    answered: bool,
}

impl Call {
    fn wanted(&mut self) {
        self.until.send_replace(None);
        self.answered = false;
    }
}

impl Drop for Call {
    /// Ends the call and, through its process group, all it started.
    fn drop(&mut self) {
        // One about to begin at this very moment does not (see `begin`).
        self.until.send_replace(Some(Instant::now()));
        self.task.abort();
    }
}

tokio::task_local! {
    static UNTIL: watch::Receiver<Until>;
}

/// Awaited right before a call does anything: with the line gone (while the owner was
/// asked, say) it waits until the server asks for this same call over a new one. Nobody
/// may want it any more; then it ends here, never started.
pub(crate) async fn begin() {
    let Ok(mut until) = UNTIL.try_with(Clone::clone) else { return };
    if until.wait_for(Option::is_none).await.is_err() {
        std::future::pending::<()>().await; // it is being ended
    }
}

/// Whether what [`begin`] waits for still holds. For a call that had to take a lock after
/// it: with the line gone meanwhile, it lets go of the lock and waits again.
pub(crate) fn on_line() -> bool {
    UNTIL.try_with(|until| until.borrow().is_none()).unwrap_or(true)
}

/// Where a conversation is, as the server said last.
struct Seen {
    /// Empty: not known.
    turn: String,
    at: Instant,
    /// The latest messages of this computer that the server took for it, in their order. Which
    /// turn they went into only the server knows: a stop names them.
    sent: Vec<String>,
    /// Those that left and that it has said nothing of: any of them may still come to it, so a
    /// stop names every one.
    open: Vec<(String, Instant)>,
}

impl Seen {
    fn unknown() -> Self {
        Self { turn: String::new(), at: Instant::now(), sent: Vec::new(), open: Vec::new() }
    }
}

/// How many of the messages the server took a stop names. (It takes those of one line one after
/// the other, so what it has not got to is among them.)
const SENT_MAX: usize = 32;
/// How many may be on their way to one conversation: with these, no more than the server reads in
/// one stop (`STOP_IDS_MAX` there). The app says each again for three minutes at most.
const OPEN_MAX: usize = 400;
/// How long one without an answer is named by a stop: as long as the server may still give it to
/// the assistant (it keeps one an hour through an update, and that may wait for room), and more.
const OPEN: Duration = Duration::from_secs(2 * 3600);

/// What a stop at this computer was for (see [`stop_here`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stopped {
    /// The turn it was seen in, if any.
    pub turn: Option<String>,
    /// The messages sent to it before.
    pub ids: Vec<String>,
}

/// A stop the server is to be told of (conversation, what for), until it says that it knows.
/// The calls of one device loop, and its stops. Dropping it ends them all.
#[derive(Default)]
pub(crate) struct Kept {
    calls: Mutex<HashMap<String, Call>>,
    /// Numbers of stopped calls: one that arrives after its stop is not started, and one
    /// asked about later is answered as stopped.
    stopped: Mutex<HashMap<String, Instant>>,
    /// The turn each conversation was last seen in. Taken after `calls` where both are held.
    turns: Mutex<HashMap<String, Seen>>,
    /// Turns (conversation, turn) stopped at this computer.
    halted: Mutex<HashMap<(String, String), Instant>>,
    owed: Mutex<Vec<(String, Stopped, Instant)>>,
    /// The server of the present line (of the last one, with none) reads what a stop is for: an
    /// older one would stop whatever is there when it is told again.
    names: std::sync::atomic::AtomicBool,
    /// Messages that were stopped here. Whether or not the server has said it knows: an older one
    /// that comes next does not.
    /// Also: whether a server that reads stops is told of it, and gives the message back itself.
    off: Mutex<HashMap<String, (Instant, bool)>>,
}

/// The calls of the loop that runs now, for the window's Stop. With the loop (another
/// account, another server) they and its stops are gone.
static NOW: Mutex<Weak<Kept>> = Mutex::new(Weak::new());

/// The owner stops a conversation at this computer: its calls end now, with or without a
/// line. What it was for, which the server is told once it is reached: none without a loop to
/// tell it, nor when the turn is not known (an older server does not name them).
pub fn stop_here(session: &str) -> Option<Stopped> {
    let kept = lock(&NOW).upgrade().filter(|_| !session.is_empty())?;
    kept.halt(session)
}

/// [`stop_here`], and the server is told over the line there is now, or not by this: a stop of
/// whatever is there is of this moment, and none for the server that is reached later. `all`: that
/// kind, also when it is known what is there (with the tasks it handed out). Whether it was told.
pub fn stop_now(session: &str, all: bool) -> (Option<Stopped>, bool) {
    if session.is_empty() {
        return (None, false);
    }
    let says = |turn, ids| c2ly_protocol::ClientMsg::ChatStop { session: session.into(), turn, ids };
    let line = crate::chat::present();
    let what = stop_here(session);
    let whole = all || what.is_none();
    let told = whole && line.as_ref().is_some_and(|tx| tx.send(says(None, vec![])).is_ok());
    let Some(named) = what.clone() else { return (what, told) };
    // Written down by now (`owed`): a line that comes up later says it by itself, and one that came
    // up meanwhile, and may have looked at that before, is the present one here. Said by name also
    // where the whole was stopped: a message that has not arrived yet is not of what is there, and
    // is sent again over this line. The server knows of it before that.
    let now = crate::chat::send(says(named.turn, named.ids)).is_ok();
    (what, told || now)
}

/// Whether the server of this line reads what a stop is for ([`Kept::reads_stops`]).
pub(crate) fn stops_read() -> bool {
    lock(&NOW).upgrade().is_none_or(|kept| kept.reads_stops())
}

/// A message leaves this computer for a conversation: it may begin another turn there. An error:
/// it is not to go.
pub(crate) fn said(session: &str, id: &str) -> anyhow::Result<()> {
    match lock(&NOW).upgrade() {
        Some(kept) => kept.leaves(session, id),
        None => Ok(()),
    }
}

/// Forgets the oldest beyond `max`.
fn keep_newest<K: Clone + Eq + std::hash::Hash, V>(map: &mut HashMap<K, V>, max: usize, at: impl Fn(&V) -> Instant) {
    while map.len() > max {
        let Some(oldest) = map.iter().min_by_key(|(_, v)| at(v)).map(|(k, _)| k.clone()) else { break };
        map.remove(&oldest);
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The name a request's call goes by here, and whether it outlasts the line.
pub(crate) fn key_of(req: &RpcRequest) -> (String, bool) {
    let text = |k: &str| req.params[k].as_str().filter(|v| !v.is_empty()).map(String::from);
    match (text("call"), text("tag")) {
        (Some(call), _) => (call, true),
        (None, Some(tag)) => (tag, false),
        (None, None) => (format!("#{}", req.id), false),
    }
}

impl Kept {
    /// The device loop's own: what [`stop_here`] works on from now on.
    pub fn of_this_loop() -> Arc<Self> {
        let kept = Arc::new(Self::default());
        *lock(&NOW) = Arc::downgrade(&kept);
        kept
    }

    /// Start a request's call. One already here is not run a second time, and one stopped
    /// before it came is not run at all.
    pub fn start(&self, host: &Arc<DeviceHost>, req: RpcRequest) {
        let (key, keep) = key_of(&req);
        let mut calls = lock(&self.calls);
        if let Some(c) = calls.get_mut(&key) {
            return c.wanted();
        }
        // Looked up with `calls` held: a stop marks its numbers (its turn) first, then
        // takes `calls`.
        if lock(&self.stopped).contains_key(&key) {
            return;
        }
        let of = req.params["of"].as_str().unwrap_or("").to_string();
        if let Some(turn) = req.params["turn"].as_str() {
            // A late one of a turn stopped here says nothing of where the conversation is.
            if self.is_halted(&of, turn) {
                return self.mark_stopped(std::iter::once(key));
            }
            // Nor does one of another turn than the server said last.
            if !lock(&self.turns).get(&of).is_some_and(|s| !s.turn.is_empty()) {
                self.saw(&of, turn);
            }
        }
        let (tell, ended) = watch::channel(None);
        let (until, wanted) = watch::channel(None);
        let host = host.clone();
        let task = tokio::spawn(UNTIL.scope(wanted, async move {
            let before = activity::before(&req, host.root());
            let resp = host.handle(req.clone()).await;
            let note = activity::after(&req, before, &resp).map(|a| a.to_string());
            let _ = tell.send(Some(Arc::new(Ended { resp, note: Mutex::new(note) })));
        }));
        calls.insert(key, Call { task, ended, until, keep, of, answered: false });
    }

    /// The server wants this call's answer: it is no longer given up.
    pub fn ask(&self, key: &str) {
        if let Some(c) = lock(&self.calls).get_mut(key) {
            c.wanted();
        }
    }

    /// The answer of a call, once it has one, as the answer to request `id`.
    pub async fn answer(&self, key: &str, id: u64) -> (RpcResponse, Option<Arc<Ended>>) {
        let ended = lock(&self.calls).get(key).map(|c| c.ended.clone());
        if let Some(mut ended) = ended {
            // An error: it was ended here, and has no answer.
            if let Ok(e) = ended.wait_for(Option::is_some).await.map(|e| e.clone()) {
                if let Some(e) = e {
                    return (RpcResponse { id, ..e.resp.clone() }, Some(e));
                }
            }
        }
        let error = if lock(&self.stopped).contains_key(key) {
            RpcError { code: -2, message: "stopped by the user".into() }
        } else {
            RpcError { code: CALL_NOT_KEPT, message: "this call is not known here".into() }
        };
        (RpcResponse { id, result: None, error: Some(error) }, None)
    }

    /// The answer of `key` went out over the present line.
    pub fn answered(&self, key: &str) {
        let mut calls = lock(&self.calls);
        match calls.get_mut(key) {
            Some(c) if c.keep => c.answered = true,
            _ => drop(calls.remove(key)),
        }
    }

    /// The server sent its next request: it has the answers sent before (it asks one
    /// thing at a time).
    pub fn arrived(&self) {
        lock(&self.calls).retain(|_, c| !c.answered);
    }

    /// The line dropped: what is kept has until then to be asked for again.
    pub fn line_lost(&self) {
        let until = Instant::now() + AWAY;
        lock(&self.calls).retain(|_, c| {
            c.until.send_if_modified(|u| u.replace(u.unwrap_or(until)).is_none());
            c.keep
        });
    }

    /// A new line is up. Gives the side-panel records of what ended meanwhile.
    pub fn line_up(&self) -> Vec<String> {
        let until = Instant::now() + UNASKED;
        // A request without a name goes by its number, and the new line counts its own.
        lock(&self.stopped).retain(|key, _| !key.starts_with('#'));
        let mut notes = Vec::new();
        for c in lock(&self.calls).values_mut() {
            c.until.send_modify(|u| *u = Some(u.map_or(until, |u| u.min(until))));
            c.answered = false;
            notes.extend(c.ended.borrow().as_ref().and_then(|e| e.take_note()));
        }
        notes
    }

    /// The server stops these calls, whether or not they have come.
    pub fn stop(&self, keys: &[&str]) {
        self.mark_stopped(keys.iter().map(|k| k.to_string()));
        self.stop_where(|key, _| keys.contains(&key));
    }

    /// The server stops every call (an older one cannot say which).
    pub fn stop_all(&self) {
        self.stop_where(|_, _| true);
    }

    fn mark_stopped(&self, keys: impl Iterator<Item = String>) {
        let mut stopped = lock(&self.stopped);
        let now = Instant::now();
        stopped.extend(keys.map(|k| (k, now)));
        stopped.retain(|_, at| now.duration_since(*at) < STOPPED);
        keep_newest(&mut stopped, STOPPED_MAX, |at| *at);
    }

    /// Ends the calls that match. One that is through keeps its answer: that is what
    /// happened, stopped or not.
    fn stop_where(&self, matches: impl Fn(&str, &Call) -> bool) {
        self.stop_in(&mut lock(&self.calls), matches);
    }

    fn stop_in(&self, calls: &mut HashMap<String, Call>, matches: impl Fn(&str, &Call) -> bool) {
        let ends = |k: &str, c: &Call| matches(k, c) && c.ended.borrow().is_none();
        let keys: Vec<String> = calls.iter().filter(|(k, c)| ends(k, c)).map(|(k, _)| k.clone()).collect();
        self.mark_stopped(keys.iter().cloned());
        for key in keys {
            calls.remove(&key);
        }
    }

    /// This message is on its way to the conversation.
    fn leaves(&self, session: &str, id: &str) -> anyhow::Result<()> {
        if session.is_empty() || id.is_empty() {
            return Ok(());
        }
        // Stopped here, and this server is not told, or never was: it would do it.
        let reads = self.reads_stops();
        if lock(&self.off).get(id).is_some_and(|(at, told)| at.elapsed() < HALTED && !(*told && reads)) {
            anyhow::bail!("this message was stopped");
        }
        let mut turns = lock(&self.turns);
        let s = turns.entry(session.to_string()).or_insert_with(Seen::unknown);
        s.at = Instant::now();
        s.open.retain(|(_, at)| at.elapsed() < OPEN);
        // (Sent again, as the line was gone: the same one.)
        if let Some((_, at)) = s.open.iter_mut().find(|(i, _)| i == id) {
            *at = Instant::now();
        } else if !s.sent.iter().any(|i| i == id) {
            anyhow::ensure!(s.open.len() < OPEN_MAX, "too many messages wait for an answer of the server; send this again in a moment");
            s.open.push((id.to_string(), Instant::now()));
        }
        keep_newest(&mut turns, TURNS_MAX, |s| s.at);
        Ok(())
    }

    /// The server took this message for the conversation: also the one that began it, as soon as
    /// it says which conversation that is.
    pub fn accepted(&self, session: &str, id: &str) {
        if session.is_empty() || id.is_empty() {
            return;
        }
        let mut turns = lock(&self.turns);
        let s = turns.entry(session.to_string()).or_insert_with(Seen::unknown);
        s.at = Instant::now();
        s.open.retain(|(i, _)| i != id);
        if !s.sent.iter().any(|i| i == id) {
            s.sent.push(id.to_string());
            let over = s.sent.len().saturating_sub(SENT_MAX);
            s.sent.drain(..over);
        }
        keep_newest(&mut turns, TURNS_MAX, |s| s.at);
    }

    /// Whether the server of this line reads what a stop is for, as it said when it let us in.
    pub fn server_reads_stops(&self, does: bool) {
        self.names.store(does, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn reads_stops(&self) -> bool {
        self.names.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// This is the turn a conversation is at, the server says.
    pub fn saw(&self, session: &str, turn: &str) {
        if session.is_empty() || turn.is_empty() {
            return;
        }
        let mut turns = lock(&self.turns);
        let s = turns.entry(session.to_string()).or_insert_with(Seen::unknown);
        (s.turn, s.at) = (turn.to_string(), Instant::now());
        keep_newest(&mut turns, TURNS_MAX, |s| s.at);
    }

    /// The server refused it: it is in no turn.
    pub fn refused(&self, id: &str) {
        lock(&self.turns).values_mut().for_each(|s| {
            s.sent.retain(|sent| sent != id);
            s.open.retain(|(open, _)| open != id);
        });
    }

    /// Stop the turn a conversation is in, and what this computer sent to it before; none when
    /// nothing is known of either. What runs of the conversation ends either way. In one step with
    /// `calls`, which a call starts under: one of the next turn is either not here yet, and goes
    /// on, or its turn is the one stopped.
    fn halt(&self, session: &str) -> Option<Stopped> {
        let mut calls = lock(&self.calls);
        let what = lock(&self.turns).get(session).map(|s| Stopped { turn: (!s.turn.is_empty()).then(|| s.turn.clone()), ids: s.sent.iter().chain(s.open.iter().filter(|(_, at)| at.elapsed() < OPEN).map(|(i, _)| i)).cloned().collect() });
        // These are not sent again, whichever server comes next: the window does not know of it.
        let reads = self.reads_stops();
        if let Some(what) = &what {
            let mut off = lock(&self.off);
            off.retain(|_, (at, _)| at.elapsed() < HALTED);
            for i in &what.ids {
                let told = reads || off.get(i).is_some_and(|(_, told)| *told);
                off.insert(i.clone(), (Instant::now(), told));
            }
        }
        let what = what.filter(|w| w.turn.is_some() || !w.ids.is_empty()).filter(|_| reads);
        #[cfg(test)]
        tests::between();
        if let Some(turn) = what.as_ref().and_then(|w| w.turn.as_ref()) {
            // Nothing of this turn runs here from now on.
            let mut halted = lock(&self.halted);
            halted.insert((session.to_string(), turn.clone()), Instant::now());
            keep_newest(&mut halted, TURNS_MAX, |at| *at);
        }
        if let Some(what) = &what {
            let mut owed = lock(&self.owed);
            owed.retain(|(s, w, _)| (s.as_str(), w) != (session, what));
            owed.push((session.to_string(), what.clone(), Instant::now()));
            let over = owed.len().saturating_sub(TURNS_MAX);
            owed.drain(..over);
        }
        self.stop_in(&mut calls, |_, c| c.of == session);
        what
    }

    fn is_halted(&self, session: &str, turn: &str) -> bool {
        lock(&self.halted).get(&(session.to_string(), turn.to_string())).is_some_and(|at| at.elapsed() < HALTED)
    }

    /// The stops made here that the server has not said it knows of: told first on every new line
    /// to a server that reads them. Those of ten minutes ago and before are let go.
    pub fn owed(&self) -> Vec<(String, Stopped)> {
        if !self.reads_stops() {
            return Vec::new();
        }
        let mut owed = lock(&self.owed);
        owed.retain(|(_, _, at)| at.elapsed() < HALTED);
        owed.iter().map(|(session, what, _)| (session.clone(), what.clone())).collect()
    }

    /// The server knows of this stop: it is not told again. The turn's calls are still
    /// refused, those that were on their way included.
    pub fn settled(&self, session: &str, what: &Stopped) {
        lock(&self.owed).retain(|(s, w, _)| (s.as_str(), w) != (session, what));
    }

    /// End every call.
    pub fn end_all(&self) {
        lock(&self.calls).clear();
    }

    /// Ends what nobody has asked for in time; runs beside the device loop.
    pub async fn sweep(&self) -> std::convert::Infallible {
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let now = Instant::now();
            lock(&self.calls).retain(|_, c| c.until.borrow().is_none_or(|u| now < u));
        }
    }
}

/// Tells the calls that their line is gone, however the connection's loop is left.
pub(crate) struct Line<'a>(pub &'a Kept);

impl Drop for Line<'_> {
    fn drop(&mut self) {
        self.0.line_lost();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local!(static BETWEEN: std::cell::RefCell<Option<Box<dyn FnOnce()>>> = const { std::cell::RefCell::new(None) });
    /// A test's own doing between the reading of the turn and the end of its calls.
    pub(super) fn between() {
        if let Some(f) = BETWEEN.with(|b| b.borrow_mut().take()) {
            f();
        }
    }

    fn call(turn: &str, key: &str) -> RpcRequest {
        serde_json::from_value(serde_json::json!({ "id": 1, "method": "tools/call", "params": { "call": key, "of": "A", "turn": turn, "name": "exec", "arguments": { "command": "sleep 5" } } })).unwrap()
    }

    fn here(kept: &Kept) -> Vec<String> {
        let mut keys: Vec<String> = lock(&kept.calls).keys().cloned().collect();
        keys.sort();
        keys
    }

    fn owed(kept: &Kept) -> Vec<String> {
        let mut turns: Vec<String> = kept.owed().into_iter().filter_map(|(_, w)| w.turn).collect();
        turns.sort();
        turns.dedup();
        turns
    }

    fn at(turn: &str) -> Option<Stopped> {
        Some(Stopped { turn: Some(turn.into()), ids: vec![] })
    }

    fn world() -> (crate::test_tmp::TestDir, Arc<DeviceHost>, Arc<Kept>) {
        let dir = crate::test_tmp::TestDir::new("c2ly-kept");
        let host = Arc::new(DeviceHost::with_consent(dir.to_path_buf(), crate::consent::Consent::new(crate::consent::Mode::Skip)));
        let kept = Arc::new(Kept::default());
        kept.server_reads_stops(true);
        (dir, host, kept)
    }

    /// The next turn's first call comes while the present one is being stopped: it goes on.
    #[tokio::test]
    async fn a_call_of_the_next_turn_is_not_ended_with_this_one() {
        let (_dir, host, kept) = world();
        kept.saw("A", "one");
        kept.start(&host, call("one", "k1"));
        let (began, rt) = (Arc::new(Mutex::new(None)), tokio::runtime::Handle::current());
        {
            let (kept, host, began) = (kept.clone(), host.clone(), began.clone());
            BETWEEN.with(|b| *b.borrow_mut() = Some(Box::new(move || {
                *lock(&began) = Some(std::thread::spawn(move || {
                    let _rt = rt.enter();
                    kept.saw("A", "two");
                    kept.start(&host, call("two", "k2"));
                }));
                std::thread::sleep(Duration::from_millis(200)); // it gets as far as it can
            })));
        }
        assert_eq!(kept.halt("A"), at("one"));
        lock(&began).take().unwrap().join().unwrap();
        assert_eq!((here(&kept), owed(&kept)), (vec!["k2".to_string()], vec!["one".to_string()]));
        // And it is the one the next stop is for.
        assert_eq!(kept.halt("A"), at("two"));
        assert_eq!((here(&kept), owed(&kept)), (vec![], vec!["one".to_string(), "two".to_string()]));
    }

    /// A late call of an earlier turn, refused or not, does not take the conversation back to it.
    #[tokio::test]
    async fn a_late_call_says_nothing_of_the_turn() {
        for stopped in [true, false] {
            let (_dir, host, kept) = world();
            kept.saw("A", "one");
            if stopped {
                kept.halt("A");
            }
            kept.saw("A", "two");
            kept.start(&host, call("one", "late"));
            assert_eq!(here(&kept).is_empty(), stopped);
            assert_eq!(kept.halt("A"), at("two"));
            assert!(owed(&kept).contains(&"two".to_string()) && here(&kept).is_empty());
        }
    }

    /// What this computer cannot know: what became of a message that has left it. The stop names
    /// every one, however little of the server's answers came through, and is owed as it was.
    #[tokio::test]
    async fn a_stop_names_the_messages_sent_before_it() {
        let _one = crate::supervisor::cancel_tests::ONE_LOOP.lock().await;
        let kept = Kept::of_this_loop();
        let what = |turn: Option<&str>, ids: &[&str]| Stopped { turn: turn.map(Into::into), ids: ids.iter().map(|i| i.to_string()).collect() };
        said("Z", "z").unwrap();
        assert_eq!(stop_here("Z"), None, "an older server does not read what a stop is for");
        // Nor does the next one know of it, older or not; one stopped there it gives back itself.
        assert!(said("Z", "z").is_err() && said("Z", "y").is_ok());
        kept.server_reads_stops(true);
        assert!(said("Z", "z").is_err());
        said("A", "m0").unwrap();
        assert_eq!(stop_here("B"), None, "nothing is known of it");
        // Before any turn is known; said again as the line was gone, it is the same one.
        said("A", "m0").unwrap();
        assert_eq!(stop_here("A"), Some(what(None, &["m0"])));
        kept.saw("A", "one");
        said("A", "m1").unwrap();
        // Refused: it is nowhere.
        said("A", "no").unwrap();
        kept.refused("no");
        assert_eq!(stop_here("A"), Some(what(Some("one"), &["m0", "m1"])));
        // Said after the stop: not for that one, only for the next.
        said("A", "m2").unwrap();
        let all = [what(None, &["m0"]), what(Some("one"), &["m0", "m1"])];
        assert_eq!(kept.owed(), all.clone().map(|w| ("A".to_string(), w)));
        // The server's word is for the very same stop, once each.
        kept.settled("A", &what(Some("one"), &["m0"]));
        kept.settled("B", &all[1]);
        assert_eq!(kept.owed().len(), 2);
        kept.settled("A", &all[1]);
        assert_eq!(kept.owed(), [("A".to_string(), all[0].clone())]);
        assert!(kept.is_halted("A", "one") && stop_here("A").unwrap().ids.contains(&"m2".to_string()));
        // None that the server has said nothing of is left out, however many; of those it took,
        // the latest.
        for n in 0..=SENT_MAX {
            said("C", &format!("n{n}")).unwrap();
        }
        assert_eq!(stop_here("C").unwrap().ids.len(), SENT_MAX + 1);
        for n in 0..=SENT_MAX {
            kept.accepted("C", &format!("n{n}"));
        }
        said("C", "last").unwrap();
        let ids = stop_here("C").unwrap().ids;
        assert_eq!((ids.len(), ids[0].as_str(), ids[SENT_MAX].as_str()), (SENT_MAX + 1, "n1", "last"));
        for n in 0..OPEN_MAX - 1 {
            said("C", &format!("o{n}")).unwrap();
        }
        assert!(said("C", "one more").is_err() && said("C", "last").is_ok());
    }

    /// A stop of whatever is there goes over the line of that moment, or over none.
    #[tokio::test]
    async fn a_stop_without_a_name_is_for_this_line() {
        let _one = crate::supervisor::cancel_tests::ONE_LOOP.lock().await;
        let kept = Kept::of_this_loop();
        let says = |turn: Option<&str>| serde_json::to_value(c2ly_protocol::ClientMsg::ChatStop { session: "A".into(), turn: turn.map(Into::into), ids: vec![] }).unwrap();
        drop(crate::chat::connect());
        kept.saw("A", "one");
        assert_eq!(stop_now("A", false), (None, false));
        let mut older = crate::chat::connect();
        assert!(older.try_recv().is_err(), "nothing of before");
        assert_eq!(stop_now("A", false), (None, true));
        assert_eq!(serde_json::to_value(older.try_recv().unwrap()).unwrap(), says(None));
        drop(older);
        assert_eq!(stop_now("A", false), (None, false), "that line is gone");
        kept.server_reads_stops(true);
        let mut newer = crate::chat::connect();
        assert!(stop_now("A", false).1 && stop_now("A", true).1 && !stop_now("", true).1);
        assert_eq!(serde_json::to_value(newer.try_recv().unwrap()).unwrap(), says(Some("one")));
        assert_eq!(serde_json::to_value(newer.try_recv().unwrap()).unwrap(), says(None), "all: with its tasks");
        assert_eq!(serde_json::to_value(newer.try_recv().unwrap()).unwrap(), says(Some("one")));
        // One that never arrived is sent again once the window knows whose the line is: the server
        // has heard by then that it was stopped. One of later is not.
        said("A", "m").unwrap();
        assert!(stop_now("A", true).1);
        assert_eq!(serde_json::to_value(newer.try_recv().unwrap()).unwrap(), says(None));
        assert_eq!(serde_json::to_value(newer.try_recv().unwrap()).unwrap()["ids"], serde_json::json!(["m"]));
        assert!(newer.try_recv().is_err() && said("A", "m").is_ok() && said("A", "later").is_ok());
    }

    /// The line comes back while a stop is written down: the new one has looked already at what
    /// it owes. It hears of the stop all the same, and of a message of before only with it. An
    /// older server that comes up then hears nothing.
    #[tokio::test]
    async fn a_stop_is_told_over_the_line_that_came_up_meanwhile() {
        let _one = crate::supervisor::cancel_tests::ONE_LOOP.lock().await;
        // (`old`: the line of before still takes what it is handed.)
        for (all, reads, old) in [(false, true, false), (true, true, false), (true, true, true), (false, false, false), (true, false, false)] {
            let kept = Kept::of_this_loop();
            kept.server_reads_stops(true);
            kept.saw("A", "one");
            said("A", "m").unwrap();
            let before = Some(crate::chat::connect()).filter(|_| old);
            let (line, k) = (Arc::new(Mutex::new(None)), kept.clone());
            let new = line.clone();
            BETWEEN.with(|b| *b.borrow_mut() = Some(Box::new(move || {
                k.server_reads_stops(reads);
                *lock(&new) = Some(crate::chat::connect());
                assert!(k.owed().is_empty(), "nothing yet");
            })));
            let (what, told) = stop_now("A", all);
            assert_eq!((what.is_some(), told), (true, reads), "{all}");
            let mut line = lock(&line).take().unwrap();
            let again = crate::chat::send(c2ly_protocol::ClientMsg::ChatSend { session: Some("A".into()), text: "x".into(), model: None, effort: None, images: vec![], folder: None, plan: None, place: None, ask: None, agent: None, id: Some("m".into()) });
            assert_eq!(again.is_ok(), reads);
            if reads {
                let first = serde_json::to_value(line.try_recv().unwrap()).unwrap();
                assert_eq!((&first["t"], &first["turn"], &first["ids"]), (&"chat_stop".into(), &"one".into(), &serde_json::json!(["m"])));
                assert!(line.try_recv().is_ok());
            }
            assert!(line.try_recv().is_err());
            drop(before);
        }
    }

    /// The server went back to an older version: it is told no stop of before, and is not sent
    /// what was stopped.
    #[tokio::test]
    async fn an_older_server_is_told_no_stop_of_before() {
        let _one = crate::supervisor::cancel_tests::ONE_LOOP.lock().await;
        let kept = Kept::of_this_loop();
        kept.server_reads_stops(true);
        kept.saw("A", "one");
        said("A", "m1").unwrap();
        let what = stop_here("A").unwrap();
        kept.server_reads_stops(false);
        assert!(kept.owed().is_empty());
        assert!(said("A", "m1").is_err() && said("A", "m2").is_ok());
        assert_eq!(stop_here("A"), None, "the owner's own stop goes as it always did");
        kept.server_reads_stops(true);
        assert_eq!(kept.owed(), [("A".to_string(), what)]);
        assert!(said("A", "m1").is_ok(), "this one refuses it by itself");
        // It said that it knows; the window did not hear of the message, and says it again on
        // the next line, to an older one.
        kept.settled("A", &kept.owed()[0].1);
        kept.server_reads_stops(false);
        assert!(said("A", "m1").is_err() && said("A", "m2").is_err() && said("A", "m3").is_ok());
    }

    /// A message without an answer is named by a stop as long as the server may still do it.
    #[tokio::test]
    async fn a_stop_names_what_may_still_be_done() {
        let _one = crate::supervisor::cancel_tests::ONE_LOOP.lock().await;
        let kept = Kept::of_this_loop();
        kept.server_reads_stops(true);
        for (ago, named) in [(601, true), (3600 + 120, true), (2 * 3600 + 1, false)] {
            let Some(at) = Instant::now().checked_sub(Duration::from_secs(ago)) else { continue };
            said("A", "m").unwrap();
            lock(&kept.turns).get_mut("A").unwrap().open[0].1 = at;
            assert_eq!(stop_here("A").is_some_and(|w| w.ids == ["m"]), named, "{ago}");
        }
    }
}
