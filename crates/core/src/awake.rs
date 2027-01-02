//! The computer does not fall asleep by itself while an assistant works on it or waits for a
//! job here: a build or a rendering of hours would stop halfway, and the line with it. Only
//! then: each use holds for a few minutes, so a server left running in the background, with
//! nobody waiting for it, keeps nothing awake. The screen may still go dark, and what the owner
//! does (closing the lid, Sleep, shutting down) stays theirs.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long the computer stays awake after the last use. (Windows counts from it by its own
/// setting.)
#[cfg(any(unix, test))]
const HOLD: Duration = Duration::from_secs(300);
/// A use this soon after the last time the system was told changes nothing.
const AGAIN: Duration = Duration::from_secs(60);

fn due(last: &mut Option<Instant>, now: Instant) -> bool {
    let due = last.is_none_or(|l| now.saturating_duration_since(l) >= AGAIN);
    if due {
        *last = Some(now);
    }
    due
}

/// It is in use now.
pub fn touch() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    if due(&mut LAST.lock().unwrap_or_else(|e| e.into_inner()), Instant::now()) {
        hold();
    }
}

/// In use for as long as this command runs.
pub async fn during<T>(work: impl std::future::Future<Output = T>) -> T {
    tokio::pin!(work);
    loop {
        touch();
        tokio::select! {
            out = &mut work => return out,
            _ = tokio::time::sleep(AGAIN) => {}
        }
    }
}

// Where the system has no such program, nothing is lost but this.
#[cfg(unix)]
fn hold() {
    let secs = HOLD.as_secs().to_string();
    #[cfg(target_os = "macos")]
    let (program, args) = ("/usr/bin/caffeinate", ["-i", "-t", secs.as_str()]);
    #[cfg(not(target_os = "macos"))]
    let (program, args) = ("systemd-inhibit", ["--what=idle", "--who=C2 Cloud", "--why=An assistant is at work", "sleep", secs.as_str()]);
    let null = std::process::Stdio::null;
    if let Ok(mut c) = std::process::Command::new(program).args(args).stdin(null()).stdout(null()).stderr(null()).spawn() {
        // Waited for, or it would stay in the list of processes.
        std::thread::spawn(move || drop(c.wait()));
    }
}

/// Puts the time until Windows goes to sleep back to its start.
#[cfg(windows)]
fn hold() {
    use windows_sys::Win32::System::Power::{SetThreadExecutionState, ES_SYSTEM_REQUIRED};
    // SAFETY: a call with a constant, without pointers.
    unsafe { SetThreadExecutionState(ES_SYSTEM_REQUIRED) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_is_told_once_a_minute_at_most_and_well_before_it_ends() {
        let (t, mut last) = (Instant::now(), None);
        let at = |s| t + Duration::from_secs(s);
        assert!(due(&mut last, at(0)));
        assert!((1..30).all(|i| !due(&mut last, at(i * 2))));
        assert!(due(&mut last, at(60)) && !due(&mut last, at(61)));
        assert!(AGAIN * 2 < HOLD);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_mac_says_it_is_held_awake() {
        hold();
        let mine = || {
            let out = std::process::Command::new("/usr/bin/pmset").args(["-g", "assertions"]).output().unwrap();
            String::from_utf8_lossy(&out.stdout).lines().any(|l| l.contains("caffeinate") && l.contains("PreventUserIdleSystemSleep"))
        };
        assert!((0..50).any(|_| mine() || { std::thread::sleep(Duration::from_millis(100)); false }));
    }
}
