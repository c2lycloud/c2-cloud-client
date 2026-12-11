//! Per-call consent on the device (M7.9).
//!
//! The device owner decides how much the cloud may do without asking. The default is
//! [`Mode::Skip`] — every call runs, as before — because an operator who dispatched the
//! task usually wants it done unattended. The stricter modes put a question in front
//! of the calls that change the machine: `exec`, and with [`Mode::AskAll`] also
//! `fs_write`. Reads never ask. A question goes to whoever registered an asker (the
//! desktop window, or the CLI's terminal); no answer within the timeout, or nobody to
//! ask, counts as "no". A refused call reaches the model as a tool error, so the run
//! goes on without it.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Run everything without asking (the default).
    Skip = 0,
    /// Ask before running a command.
    AskExec = 1,
    /// Ask before running a command or writing a file.
    AskAll = 2,
}

impl Mode {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "skip" | "off" | "" => Some(Mode::Skip),
            "exec" | "ask-exec" => Some(Mode::AskExec),
            "all" | "ask-all" => Some(Mode::AskAll),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Skip => "skip",
            Mode::AskExec => "exec",
            Mode::AskAll => "all",
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            1 => Mode::AskExec,
            2 => Mode::AskAll,
            _ => Mode::Skip,
        }
    }
}

/// One question for the device owner. Send `true` on `reply` to allow the call.
pub struct Ask {
    pub tool: String,
    pub summary: String,
    pub reply: oneshot::Sender<bool>,
}

pub struct Consent {
    mode: AtomicU8,
    /// Unattended: a call that would ask is refused at once instead (no question shown).
    deny: std::sync::atomic::AtomicBool,
    asker: Mutex<Option<mpsc::UnboundedSender<Ask>>>,
    timeout: Duration,
    /// Until when (unix seconds) the owner lets Claude use the mouse and keyboard
    /// without asking each time.
    desktop_until: std::sync::atomic::AtomicU64,
}

/// How long a question waits for an answer before it counts as "no".
pub const ASK_TIMEOUT: Duration = Duration::from_secs(120);

impl Consent {
    pub fn new(mode: Mode) -> Arc<Self> {
        Self::with_timeout(mode, ASK_TIMEOUT)
    }

    pub fn with_timeout(mode: Mode, timeout: Duration) -> Arc<Self> {
        Arc::new(Self { mode: AtomicU8::new(mode as u8), deny: Default::default(), asker: Mutex::new(None), timeout, desktop_until: Default::default() })
    }

    /// The mode from `C2LY_CONSENT` (skip | exec | all); unset or unknown means skip.
    pub fn from_env() -> Arc<Self> {
        let raw = std::env::var("C2LY_CONSENT").unwrap_or_default();
        Self::new(Mode::parse(&raw).unwrap_or_else(|| {
            eprintln!("consent: unknown C2LY_CONSENT {raw:?}; not asking");
            Mode::Skip
        }))
    }

    pub fn mode(&self) -> Mode {
        Mode::from_u8(self.mode.load(Ordering::SeqCst))
    }

    pub fn set_mode(&self, mode: Mode) {
        self.mode.store(mode as u8, Ordering::SeqCst);
    }

    /// Unattended: refuse at once every call that would ask (for scheduled or long runs
    /// with nobody at the computer); the run goes on without it.
    pub fn set_deny(&self, on: bool) {
        self.deny.store(on, Ordering::SeqCst);
    }

    pub fn denies(&self) -> bool {
        self.deny.load(Ordering::SeqCst)
    }

    /// Route questions to `tx`; the receiver shows them and answers on `Ask::reply`.
    pub fn set_asker(&self, tx: mpsc::UnboundedSender<Ask>) {
        *self.asker.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
    }

    /// Let the mouse and keyboard be used without asking for `for_` (0: ask again).
    pub fn trust_desktop(&self, for_: Duration) {
        let until = if for_.is_zero() { 0 } else { now() + for_.as_secs() };
        self.desktop_until.store(until, Ordering::SeqCst);
    }

    /// Whether `tool` needs a yes under the current mode. Using the mouse and keyboard
    /// always does, whatever the mode, unless the owner allowed it for a while.
    pub fn needs(&self, tool: &str) -> bool {
        if crate::desktop::acts(tool) {
            return now() >= self.desktop_until.load(Ordering::SeqCst);
        }
        match self.mode() {
            Mode::Skip => false,
            Mode::AskExec => tool == "exec",
            Mode::AskAll => tool == "exec" || tool == "fs_write",
        }
    }

    /// Ask (if this call needs it) and wait for the answer.
    pub async fn approve(&self, tool: &str, summary: &str) -> bool {
        if !self.needs(tool) {
            return true;
        }
        if self.denies() {
            return false;
        }
        let asker = self.asker.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let Some(asker) = asker else { return false };
        let (reply, answer) = oneshot::channel();
        let ask = Ask { tool: tool.to_string(), summary: summary.to_string(), reply };
        if asker.send(ask).is_err() {
            return false;
        }
        matches!(tokio::time::timeout(self.timeout, answer).await, Ok(Ok(true)))
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn unattended_refuses_without_asking() {
        let c = Consent::new(Mode::AskExec);
        let seen = answering(&c, true);
        c.set_deny(true);
        assert!(!c.approve("exec", "ls").await, "refused at once");
        assert!(c.approve("fs_read", "a.txt").await, "reads never ask");
        assert_eq!(seen.load(Ordering::SeqCst), 0, "no question shown");
        c.set_deny(false);
        assert!(c.approve("exec", "ls").await);
        assert_eq!(seen.load(Ordering::SeqCst), 1);
        // Skip mode never asks, so nothing is refused either.
        let skip = Consent::new(Mode::Skip);
        skip.set_deny(true);
        assert!(skip.approve("exec", "ls").await);
    }

    /// An asker that answers every question with `allow` and counts them.
    fn answering(c: &Consent, allow: bool) -> Arc<AtomicU8> {
        let (tx, mut rx) = mpsc::unbounded_channel::<Ask>();
        c.set_asker(tx);
        let seen = Arc::new(AtomicU8::new(0));
        let n = seen.clone();
        tokio::spawn(async move {
            while let Some(a) = rx.recv().await {
                n.fetch_add(1, Ordering::SeqCst);
                let _ = a.reply.send(allow);
            }
        });
        seen
    }

    #[tokio::test]
    async fn skip_runs_everything_without_asking() {
        let c = Consent::new(Mode::Skip);
        let seen = answering(&c, false);
        assert!(c.approve("exec", "rm -rf x").await);
        assert!(c.approve("fs_write", "a.txt").await);
        assert_eq!(seen.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn ask_modes_ask_only_for_their_tools() {
        let c = Consent::new(Mode::AskExec);
        let seen = answering(&c, false);
        assert!(!c.approve("exec", "make").await);
        assert!(c.approve("fs_write", "a.txt").await);
        assert!(c.approve("fs_read", "a.txt").await);
        assert_eq!(seen.load(Ordering::SeqCst), 1);

        c.set_mode(Mode::AskAll);
        assert!(!c.approve("fs_write", "a.txt").await);
        assert_eq!(seen.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn yes_allows_and_silence_or_nobody_refuses() {
        let c = Consent::new(Mode::AskExec);
        assert!(!c.approve("exec", "ls").await, "nobody to ask must refuse");
        answering(&c, true);
        assert!(c.approve("exec", "ls").await);

        let slow = Consent::with_timeout(Mode::AskExec, Duration::from_millis(50));
        let (tx, _rx_held_but_never_answered) = mpsc::unbounded_channel::<Ask>();
        slow.set_asker(tx);
        assert!(!slow.approve("exec", "ls").await, "no answer in time must refuse");
    }

    #[test]
    fn modes_parse() {
        assert_eq!(Mode::parse(" EXEC "), Some(Mode::AskExec));
        assert_eq!(Mode::parse(""), Some(Mode::Skip));
        assert_eq!(Mode::parse("all"), Some(Mode::AskAll));
        assert_eq!(Mode::parse("sometimes"), None);
        assert_eq!(Mode::parse(Mode::AskAll.as_str()), Some(Mode::AskAll));
    }

    #[tokio::test]
    async fn the_mouse_and_keyboard_always_ask_unless_allowed_for_a_while() {
        let c = Consent::new(Mode::Skip);
        assert!(c.needs("desktop_click") && !c.needs("desktop_apps") && !c.needs("exec"));
        assert!(!c.approve("desktop_type", "type hi").await, "nobody to ask: no");
        c.trust_desktop(Duration::from_secs(600));
        assert!(!c.needs("desktop_click"));
        c.trust_desktop(Duration::ZERO);
        assert!(c.needs("desktop_click"));
        c.trust_desktop(Duration::from_secs(600));
        c.set_deny(true);
        assert!(c.approve("desktop_click", "click").await, "allowed for a while: not a question, so unattended does not refuse it");
    }
}
