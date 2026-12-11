//! Claude's hands on the device's desktop: the mouse, the keyboard, the clipboard and the
//! list of open windows, next to the picture of the screen (`screen`). macOS for now.
//!
//! Off until the owner switches it on in the app (an app setting, not a message from the
//! server). Every action goes through consent (`consent`): asked each time, whatever the
//! consent mode, unless the owner allowed it for a few minutes. Never on the windows that
//! guard the computer: the system's password and permission prompts, the keychain,
//! password managers, System Settings, and C2's own window (Claude must not answer its
//! own questions).
//!
//! Coordinates are those of the last `screen_capture` picture (the main display, scaled
//! down); they are turned into the display's points here.

use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;

static ON: AtomicBool = AtomicBool::new(false);
/// The size of the last screen picture, `w << 32 | h` (0: none yet).
static SHOT: AtomicU64 = AtomicU64::new(0);
type Watcher = Box<dyn Fn(&str, &str) + Send + Sync>;
static WATCHER: Mutex<Option<Watcher>> = Mutex::new(None);

/// The owner's switch (Settings → Permissions in the app).
pub fn set_enabled(on: bool) {
    ON.store(on, Ordering::SeqCst);
}

pub fn enabled() -> bool {
    ON.load(Ordering::SeqCst)
}

/// Told of every action done (tool, what), so the window can show that Claude is using
/// the computer and offer to stop it.
pub fn set_watcher(f: Watcher) {
    *WATCHER.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
}

/// The size of the picture `screen_capture` just took.
pub fn note_shot(w: u32, h: u32) {
    SHOT.store((w as u64) << 32 | h as u64, Ordering::SeqCst);
}

fn shot() -> Option<(f64, f64)> {
    let v = SHOT.load(Ordering::SeqCst);
    let (w, h) = ((v >> 32) as f64, (v & 0xffff_ffff) as f64);
    (w > 0.0 && h > 0.0).then_some((w, h))
}

/// The tools that act (each asks the owner); `desktop_apps` only looks.
pub fn acts(tool: &str) -> bool {
    tool.starts_with("desktop_") && tool != "desktop_apps"
}

/// What the owner is asked to allow, in a line.
pub fn summary(tool: &str, a: &Value) -> String {
    let s = |k: &str| a[k].as_str().unwrap_or("").to_string();
    let n = |k: &str| a[k].as_f64().map(|v| v.round() as i64).unwrap_or(0);
    let short = |t: String| if t.chars().count() > 80 { format!("{}…", t.chars().take(80).collect::<String>()) } else { t };
    match tool {
        "desktop_click" => {
            let how = match (a["button"].as_str(), a["double"].as_bool()) {
                (Some("right"), _) => "right-click",
                (_, Some(true)) => "double-click",
                _ => "click",
            };
            format!("{how} at {}, {}", n("x"), n("y"))
        }
        "desktop_type" => format!("type \"{}\"", short(s("text"))),
        "desktop_key" => format!("press {}", s("keys")),
        "desktop_scroll" => format!("scroll {} at {}, {}", a["direction"].as_str().unwrap_or("down"), n("x"), n("y")),
        "desktop_focus" => format!("bring {} to the front", s("app")),
        "desktop_clipboard" => match a["text"].as_str() {
            Some(t) => format!("put \"{}\" on the clipboard", short(t.to_string())),
            None => "read the clipboard".to_string(),
        },
        other => other.to_string(),
    }
}

/// Run one desktop tool (consent was asked by the caller).
pub async fn call(tool: &str, a: &Value) -> Result<Value> {
    if !enabled() {
        return Err(anyhow!(
            "using the mouse and keyboard is switched off on this computer. Tell the user, in their language: to let you do it, \
             switch on Settings → Permissions → \"Let Claude use the mouse and keyboard\" in C2. Do not retry before that."
        ));
    }
    let r = imp::call(tool, a).await?;
    if acts(tool) {
        if let Some(w) = WATCHER.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            w(tool, &summary(tool, a));
        }
    }
    Ok(r)
}

/// A key combination such as `cmd+shift+t`: its modifiers and its key.
pub fn parse_keys(keys: &str) -> Result<(Vec<&'static str>, String)> {
    let mut mods = Vec::new();
    let mut key = None;
    for part in keys.split('+').map(|p| p.trim().to_ascii_lowercase()).filter(|p| !p.is_empty()) {
        let m = match part.as_str() {
            "cmd" | "command" | "meta" | "super" | "win" => Some("cmd"),
            "shift" => Some("shift"),
            "ctrl" | "control" => Some("ctrl"),
            "alt" | "option" | "opt" => Some("alt"),
            _ => None,
        };
        match m {
            Some(m) if !mods.contains(&m) => mods.push(m),
            Some(_) => {}
            None if key.is_none() => key = Some(part),
            None => return Err(anyhow!("one key at a time, with modifiers: {keys}")),
        }
    }
    let key = key.ok_or_else(|| anyhow!("no key in {keys:?} (for example cmd+c, enter, tab, escape)"))?;
    Ok((mods, key))
}

/// Whether a program (its path on disk) guards the computer: Claude does not act on it.
pub fn guarded(path: &str) -> bool {
    const GUARDED: &[&str] = &[
        "/SecurityAgent",
        "/coreautha",
        "/loginwindow",
        "Keychain Access.app",
        "/Passwords.app",
        "System Settings.app",
        "System Preferences.app",
        "1Password",
        "Bitwarden",
        "LastPass",
        "Dashlane",
        "KeePass",
        "Enpass",
        "/C2 Cloud",
        "/C2.app",
    ];
    GUARDED.iter().any(|g| path.contains(g))
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use std::ffi::{c_char, c_void, CString};

    type Ptr = *const c_void;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Point {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Size {
        w: f64,
        h: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Rect {
        origin: Point,
        size: Size,
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn CGEventSourceCreate(state: i32) -> Ptr;
        fn CGEventCreateMouseEvent(src: Ptr, kind: u32, at: Point, button: u32) -> Ptr;
        fn CGEventCreateKeyboardEvent(src: Ptr, key: u16, down: bool) -> Ptr;
        fn CGEventCreateScrollWheelEvent2(src: Ptr, units: u32, count: u32, w1: i32, w2: i32, w3: i32) -> Ptr;
        fn CGEventKeyboardSetUnicodeString(ev: Ptr, len: usize, s: *const u16);
        fn CGEventSetFlags(ev: Ptr, flags: u64);
        fn CGEventSetIntegerValueField(ev: Ptr, field: u32, v: i64);
        fn CGEventPost(tap: u32, ev: Ptr);
        fn CGMainDisplayID() -> u32;
        fn CGDisplayBounds(id: u32) -> Rect;
        fn CGWindowListCopyWindowInfo(option: u32, relative: u32) -> Ptr;
        fn CGRectMakeWithDictionaryRepresentation(d: Ptr, out: *mut Rect) -> bool;
        fn AXIsProcessTrustedWithOptions(options: Ptr) -> bool;
        static kAXTrustedCheckOptionPrompt: Ptr;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(p: Ptr);
        fn CFArrayGetCount(a: Ptr) -> isize;
        fn CFArrayGetValueAtIndex(a: Ptr, i: isize) -> Ptr;
        fn CFDictionaryGetValue(d: Ptr, k: Ptr) -> Ptr;
        fn CFDictionaryCreate(alloc: Ptr, keys: *const Ptr, values: *const Ptr, n: isize, kc: Ptr, vc: Ptr) -> Ptr;
        fn CFStringCreateWithCString(alloc: Ptr, s: *const c_char, enc: u32) -> Ptr;
        fn CFStringGetCString(s: Ptr, buf: *mut c_char, len: isize, enc: u32) -> bool;
        fn CFNumberGetValue(n: Ptr, kind: isize, out: *mut c_void) -> bool;
        static kCFBooleanTrue: Ptr;
        static kCFTypeDictionaryKeyCallBacks: c_void;
        static kCFTypeDictionaryValueCallBacks: c_void;
    }
    extern "C" {
        fn proc_pidpath(pid: i32, buf: *mut c_void, size: u32) -> i32;
    }

    const UTF8: u32 = 0x0800_0100;
    const HID_STATE: i32 = 1;
    const HID_TAP: u32 = 0;
    const CLICK_STATE: u32 = 1;
    const ON_SCREEN: u32 = 1 | 16; // on screen only, without desktop elements

    const CMD: u64 = 1 << 20;
    const SHIFT: u64 = 1 << 17;
    const CTRL: u64 = 1 << 18;
    const ALT: u64 = 1 << 19;

    /// A CF object released when dropped.
    struct Cf(Ptr);
    impl Drop for Cf {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CFRelease(self.0) }
            }
        }
    }

    fn cfstr(s: &str) -> Cf {
        let c = CString::new(s).unwrap_or_default();
        Cf(unsafe { CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), UTF8) })
    }

    fn get(d: Ptr, key: &str) -> Ptr {
        let k = cfstr(key);
        unsafe { CFDictionaryGetValue(d, k.0) }
    }

    fn string(p: Ptr) -> String {
        if p.is_null() {
            return String::new();
        }
        let mut buf = vec![0u8; 1024];
        if unsafe { CFStringGetCString(p, buf.as_mut_ptr() as *mut c_char, buf.len() as isize, UTF8) } {
            let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            String::from_utf8_lossy(&buf[..end]).into_owned()
        } else {
            String::new()
        }
    }

    fn int(p: Ptr) -> i64 {
        let mut v = 0i64;
        if !p.is_null() {
            unsafe { CFNumberGetValue(p, 4, &mut v as *mut i64 as *mut c_void) };
        }
        v
    }

    fn pid_path(pid: i32) -> String {
        let mut buf = vec![0u8; 4096];
        let n = unsafe { proc_pidpath(pid, buf.as_mut_ptr() as *mut c_void, buf.len() as u32) };
        if n <= 0 {
            return String::new();
        }
        String::from_utf8_lossy(&buf[..n as usize]).into_owned()
    }

    struct Window {
        app: String,
        title: String,
        pid: i32,
        path: String,
        bounds: Rect,
    }

    /// The normal windows on screen, front to back. Asked on a thread of its own and
    /// given up after a few seconds: macOS may hold the call while it asks the owner for
    /// a permission, and nothing here may hang on that.
    fn windows() -> Vec<Window> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(windows_now());
        });
        rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap_or_default()
    }

    fn windows_now() -> Vec<Window> {
        let list = Cf(unsafe { CGWindowListCopyWindowInfo(ON_SCREEN, 0) });
        if list.0.is_null() {
            return vec![];
        }
        let mut out = vec![];
        let n = unsafe { CFArrayGetCount(list.0) };
        for i in 0..n {
            let d = unsafe { CFArrayGetValueAtIndex(list.0, i) };
            let layer = int(get(d, "kCGWindowLayer"));
            let pid = int(get(d, "kCGWindowOwnerPID")) as i32;
            let mut bounds = Rect::default();
            let b = get(d, "kCGWindowBounds");
            if !b.is_null() {
                unsafe { CGRectMakeWithDictionaryRepresentation(b, &mut bounds) };
            }
            let path = pid_path(pid);
            // System prompts float above (layer > 0): kept when they guard the computer.
            if layer != 0 && !guarded(&path) {
                continue;
            }
            if bounds.size.w < 2.0 || bounds.size.h < 2.0 {
                continue;
            }
            out.push(Window { app: string(get(d, "kCGWindowOwnerName")), title: string(get(d, "kCGWindowName")), pid, path, bounds });
        }
        out
    }

    fn is_own(w: &Window) -> bool {
        w.pid == std::process::id() as i32 || guarded(&w.path)
    }

    fn display() -> Rect {
        unsafe { CGDisplayBounds(CGMainDisplayID()) }
    }

    /// A point of the last picture, in the display's points.
    fn to_points(x: f64, y: f64) -> Result<Point> {
        let (w, h) = shot().ok_or_else(|| anyhow!("take screen_capture first: coordinates are those of its picture"))?;
        if !(0.0..=w).contains(&x) || !(0.0..=h).contains(&y) {
            return Err(anyhow!("{x}, {y} is outside the last picture ({w} x {h})"));
        }
        let d = display();
        Ok(Point { x: d.origin.x + x * d.size.w / w, y: d.origin.y + y * d.size.h / h })
    }

    fn to_picture(p: Point) -> Option<(i64, i64)> {
        let (w, h) = shot()?;
        let d = display();
        Some((((p.x - d.origin.x) * w / d.size.w).round() as i64, ((p.y - d.origin.y) * h / d.size.h).round() as i64))
    }

    fn contains(r: &Rect, p: Point) -> bool {
        p.x >= r.origin.x && p.y >= r.origin.y && p.x < r.origin.x + r.size.w && p.y < r.origin.y + r.size.h
    }

    /// Refused while a guarding prompt is up, or when `at` (else the front window)
    /// belongs to a guarded program.
    fn check_target(at: Option<Point>) -> Result<()> {
        let ws = windows();
        if ws.is_empty() {
            return Err(anyhow!(
                "C2 cannot see which windows are on screen, so it does not act. Tell the user, in their language: allow C2 under \
                 System Settings → Privacy & Security → Screen & System Audio Recording, then quit and reopen C2."
            ));
        }
        if let Some(w) = ws.iter().find(|w| w.path.contains("/SecurityAgent") || w.path.contains("/coreautha")) {
            return Err(anyhow!("a system password or permission prompt is open ({}): only the user answers it. Ask them to; do not act on it.", w.app));
        }
        let target = match at {
            Some(p) => ws.iter().find(|w| contains(&w.bounds, p)),
            None => ws.first(),
        };
        if let Some(w) = target.filter(|w| is_own(w)) {
            return Err(anyhow!(
                "{} is not for you to operate (C2's own window, passwords, keychain or System Settings): ask the user to do this part.",
                if w.app.is_empty() { "this window" } else { &w.app }
            ));
        }
        Ok(())
    }

    /// Whether macOS lets this app post input; asks it to show C2 in the list if not.
    fn trusted() -> Result<()> {
        let ok = unsafe {
            let keys = [kAXTrustedCheckOptionPrompt];
            let values = [kCFBooleanTrue];
            let d = Cf(CFDictionaryCreate(
                std::ptr::null(),
                keys.as_ptr(),
                values.as_ptr(),
                1,
                &kCFTypeDictionaryKeyCallBacks as *const c_void,
                &kCFTypeDictionaryValueCallBacks as *const c_void,
            ));
            AXIsProcessTrustedWithOptions(d.0)
        };
        if ok {
            Ok(())
        } else {
            Err(anyhow!(
                "macOS does not let C2 use the mouse and keyboard yet. Tell the user, in their language: open System Settings → \
                 Privacy & Security → Accessibility, switch on C2, then quit and reopen C2. Do not retry before that."
            ))
        }
    }

    fn post(ev: Ptr) -> Result<()> {
        if ev.is_null() {
            return Err(anyhow!("macOS refused to make the input event"));
        }
        let ev = Cf(ev);
        unsafe { CGEventPost(HID_TAP, ev.0) };
        Ok(())
    }

    fn source() -> Cf {
        Cf(unsafe { CGEventSourceCreate(HID_STATE) })
    }

    fn pause(ms: u64) {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }

    fn click(at: Point, right: bool, double: bool) -> Result<()> {
        let src = source();
        let (down, up, button) = if right { (3, 4, 1) } else { (1, 2, 0) };
        post(unsafe { CGEventCreateMouseEvent(src.0, 5, at, 0) })?; // move there first
        pause(30);
        for n in 1..=(if double { 2 } else { 1 }) {
            for kind in [down, up] {
                let ev = unsafe { CGEventCreateMouseEvent(src.0, kind, at, button) };
                if !ev.is_null() {
                    unsafe { CGEventSetIntegerValueField(ev, CLICK_STATE, n) };
                }
                post(ev)?;
                pause(20);
            }
        }
        Ok(())
    }

    fn type_text(text: &str) -> Result<()> {
        let src = source();
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                key(&[], 36)?; // Return
            }
            let units: Vec<u16> = line.encode_utf16().collect();
            for chunk in units.chunks(16) {
                for down in [true, false] {
                    let ev = unsafe { CGEventCreateKeyboardEvent(src.0, 0, down) };
                    if !ev.is_null() {
                        unsafe { CGEventKeyboardSetUnicodeString(ev, chunk.len(), chunk.as_ptr()) };
                    }
                    post(ev)?;
                }
                pause(15);
            }
        }
        Ok(())
    }

    fn key(mods: &[&str], code: u16) -> Result<()> {
        let src = source();
        let flags = mods.iter().fold(0u64, |f, m| f | match *m { "cmd" => CMD, "shift" => SHIFT, "ctrl" => CTRL, _ => ALT });
        for down in [true, false] {
            let ev = unsafe { CGEventCreateKeyboardEvent(src.0, code, down) };
            if !ev.is_null() {
                unsafe { CGEventSetFlags(ev, flags) };
            }
            post(ev)?;
            pause(15);
        }
        Ok(())
    }

    fn key_code(k: &str) -> Option<u16> {
        const LETTERS: &str = "asdfhgzxcv_bqweryt123465=97-80]ou[ip_lj'k;\\,/nm.";
        let named = match k {
            "enter" | "return" => 36,
            "tab" => 48,
            "space" => 49,
            "backspace" | "delete" => 51,
            "escape" | "esc" => 53,
            "forwarddelete" | "del" => 117,
            "left" => 123,
            "right" => 124,
            "down" => 125,
            "up" => 126,
            "home" => 115,
            "end" => 119,
            "pageup" => 116,
            "pagedown" => 121,
            "`" => 50,
            "f1" => 122,
            "f2" => 120,
            "f3" => 99,
            "f4" => 118,
            "f5" => 96,
            "f6" => 97,
            "f7" => 98,
            "f8" => 100,
            "f9" => 101,
            "f10" => 109,
            "f11" => 103,
            "f12" => 111,
            _ => {
                let mut cs = k.chars();
                let (Some(c), None) = (cs.next(), cs.next()) else { return None };
                return LETTERS.find(c).filter(|_| c != '_').map(|i| i as u16);
            }
        };
        Some(named)
    }

    fn scroll(at: Point, dir: &str, amount: i32) -> Result<()> {
        let src = source();
        post(unsafe { CGEventCreateMouseEvent(src.0, 5, at, 0) })?;
        pause(30);
        let (v, h) = match dir {
            "up" => (amount, 0),
            "down" => (-amount, 0),
            "left" => (0, amount),
            "right" => (0, -amount),
            other => return Err(anyhow!("direction is up, down, left or right, not {other}")),
        };
        post(unsafe { CGEventCreateScrollWheelEvent2(src.0, 1, 2, v, h, 0) }) // units: lines
    }

    async fn clipboard(text: Option<&str>) -> Result<Value> {
        use tokio::io::AsyncWriteExt;
        match text {
            None => {
                let out = tokio::process::Command::new("pbpaste").output().await?;
                let t = String::from_utf8_lossy(&out.stdout).into_owned();
                let shown: String = t.chars().take(16_384).collect();
                Ok(json!({ "text": if shown.len() < t.len() { format!("{shown}\n(cut: the clipboard holds {} characters)", t.chars().count()) } else { shown } }))
            }
            Some(t) => {
                let mut child = tokio::process::Command::new("pbcopy").stdin(std::process::Stdio::piped()).spawn()?;
                if let Some(mut stdin) = child.stdin.take() {
                    stdin.write_all(t.as_bytes()).await?;
                }
                child.wait().await?;
                Ok(json!({ "text": format!("put {} characters on the clipboard", t.chars().count()) }))
            }
        }
    }

    fn num(a: &Value, k: &str) -> Result<f64> {
        a[k].as_f64().ok_or_else(|| anyhow!("{k}: a number (a point of the last screen_capture picture)"))
    }

    pub async fn call(tool: &str, a: &Value) -> Result<Value> {
        match tool {
            "desktop_apps" => {
                let front = windows();
                let mut seen = Vec::new();
                let mut lines = Vec::new();
                for w in front.iter().filter(|w| !w.path.contains("/SecurityAgent")) {
                    let at = to_picture(Point { x: w.bounds.origin.x, y: w.bounds.origin.y });
                    let size = shot().map(|(pw, ph)| {
                        let d = display();
                        ((w.bounds.size.w * pw / d.size.w).round() as i64, (w.bounds.size.h * ph / d.size.h).round() as i64)
                    });
                    let place = match (at, size) {
                        (Some((x, y)), Some((ww, hh))) => format!(" at {x},{y} size {ww}x{hh}"),
                        _ => String::new(),
                    };
                    let mark = if is_own(w) { " (not for you to operate)" } else { "" };
                    lines.push(format!("- {}{}{}{}", w.app, if w.title.is_empty() { String::new() } else { format!(" — {}", w.title) }, place, mark));
                    if !seen.contains(&w.app) {
                        seen.push(w.app.clone());
                    }
                }
                let head = match front.first() {
                    Some(w) => format!("In front: {}. Windows on screen, front to back", w.app),
                    None => "No window on screen".to_string(),
                };
                let note = if shot().is_none() { "\n(positions appear after a screen_capture: they are in its picture's coordinates)" } else { "" };
                Ok(json!({ "text": format!("{head}:\n{}{note}", lines.join("\n")) }))
            }
            "desktop_click" => {
                trusted()?;
                let p = to_points(num(a, "x")?, num(a, "y")?)?;
                check_target(Some(p))?;
                click(p, a["button"].as_str() == Some("right"), a["double"].as_bool() == Some(true))?;
                Ok(json!({ "text": format!("{} done; take screen_capture to see the result", summary(tool, a)) }))
            }
            "desktop_type" => {
                trusted()?;
                let text = a["text"].as_str().ok_or_else(|| anyhow!("text: what to type"))?;
                if text.chars().count() > 4000 {
                    return Err(anyhow!("at most 4000 characters at a time; for more, put it on the clipboard and paste"));
                }
                check_target(None)?;
                type_text(text)?;
                Ok(json!({ "text": format!("typed {} characters into the window in front", text.chars().count()) }))
            }
            "desktop_key" => {
                trusted()?;
                let (mods, k) = parse_keys(a["keys"].as_str().unwrap_or(""))?;
                let code = key_code(&k).ok_or_else(|| anyhow!("unknown key {k:?}: a letter, digit, enter, tab, space, backspace, escape, an arrow, home, end, pageup, pagedown or f1–f12"))?;
                check_target(None)?;
                key(&mods, code)?;
                Ok(json!({ "text": format!("pressed {}", a["keys"].as_str().unwrap_or("")) }))
            }
            "desktop_scroll" => {
                trusted()?;
                let p = to_points(num(a, "x")?, num(a, "y")?)?;
                check_target(Some(p))?;
                let amount = a["amount"].as_i64().unwrap_or(5).clamp(1, 50) as i32;
                scroll(p, a["direction"].as_str().unwrap_or("down"), amount)?;
                Ok(json!({ "text": "scrolled; take screen_capture to see the result" }))
            }
            "desktop_focus" => {
                let app = a["app"].as_str().unwrap_or("").trim();
                if app.is_empty() || app.starts_with('-') || app.contains('/') || app.len() > 100 {
                    return Err(anyhow!("app: the application's name, as desktop_apps shows it (for example Notes, Finder, Safari)"));
                }
                if guarded(&format!("/{app}.app")) || guarded(app) {
                    return Err(anyhow!("{app} is not for you to operate: ask the user to do this part"));
                }
                let out = tokio::process::Command::new("open").args(["-a", app]).output().await?;
                if !out.status.success() {
                    return Err(anyhow!("could not open {app}: {}", String::from_utf8_lossy(&out.stderr).trim()));
                }
                tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                Ok(json!({ "text": format!("{app} is in front; take screen_capture to see it") }))
            }
            "desktop_clipboard" => clipboard(a["text"].as_str()).await,
            other => Err(anyhow!("unknown desktop tool {other}")),
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::*;

    pub async fn call(tool: &str, _a: &Value) -> Result<Value> {
        let _ = shot();
        Err(anyhow!("{tool}: using the mouse and keyboard is offered on macOS only for now"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_combinations_are_read() {
        assert_eq!(parse_keys("cmd+shift+T").unwrap(), (vec!["cmd", "shift"], "t".to_string()));
        assert_eq!(parse_keys("Enter").unwrap(), (vec![], "enter".to_string()));
        assert!(parse_keys("cmd+shift").is_err(), "no key");
        assert!(parse_keys("a+b").is_err(), "two keys");
    }

    #[test]
    fn the_guarded_programs_are_known() {
        assert!(guarded("/System/Library/Frameworks/Security.framework/Versions/A/MachServices/SecurityAgent.bundle/Contents/MacOS/SecurityAgent"));
        assert!(guarded("/System/Applications/System Settings.app/Contents/MacOS/System Settings"));
        assert!(guarded("/Applications/1Password.app/Contents/MacOS/1Password"));
        assert!(guarded("/Applications/C2 Cloud Beta.app/Contents/MacOS/c2ly-desktop"));
        assert!(!guarded("/System/Applications/Notes.app/Contents/MacOS/Notes"));
    }

    #[test]
    fn the_owner_is_asked_in_plain_words() {
        assert!(acts("desktop_click") && acts("desktop_clipboard") && !acts("desktop_apps") && !acts("screen_capture"));
        assert_eq!(summary("desktop_click", &json!({ "x": 10.4, "y": 20, "double": true })), "double-click at 10, 20");
        assert_eq!(summary("desktop_key", &json!({ "keys": "cmd+v" })), "press cmd+v");
        assert_eq!(summary("desktop_clipboard", &json!({})), "read the clipboard");
    }

    #[tokio::test]
    async fn nothing_happens_while_switched_off() {
        set_enabled(false);
        let e = call("desktop_click", &json!({ "x": 1, "y": 1 })).await.unwrap_err().to_string();
        assert!(e.contains("switched off"), "{e}");
    }
}

#[cfg(all(test, target_os = "macos"))]
mod live {
    /// Lists the windows of this computer (looks only): `cargo test -p c2ly-core desktop::live -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn lists_the_windows() {
        super::set_enabled(true);
        let v = super::call("desktop_apps", &serde_json::json!({})).await.unwrap();
        let t = v["text"].as_str().unwrap();
        println!("{} lines; starts with {:?}", t.lines().count(), t.split(':').next().unwrap_or(""));
        assert!(t.starts_with("In front:") || t.starts_with("No window"));
    }
}
