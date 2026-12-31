//! Claude's hands on the device's desktop: the mouse, the keyboard, the clipboard and the
//! list of open windows, next to the picture of the screen (`screen`). macOS and Windows.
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

/// The tools that act (each asks the owner); `desktop_apps` and `desktop_read` only look.
pub fn acts(tool: &str) -> bool {
    tool.starts_with("desktop_") && tool != "desktop_apps" && tool != "desktop_read"
}

/// One control of a window, as the system's accessibility interface shows it (macOS:
/// AXUIElement; Windows: UI Automation). Its place is in the display's points (macOS) or
/// real pixels (Windows), the units the clicks take.
#[derive(Clone, Debug, Default, PartialEq)]
struct Element {
    role: String,
    name: String,
    /// Its text or value; never that of a password field.
    value: Option<String>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    focused: bool,
    enabled: bool,
}

impl Element {
    fn center(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    /// The same control in a later reading: same kind, same name, (nearly) the same place.
    fn same_as(&self, other: &Element) -> bool {
        let ((x, y), (ox, oy)) = (self.center(), other.center());
        self.role == other.role && self.name == other.name && (x - ox).abs() <= 6.0 && (y - oy).abs() <= 6.0
    }
}

/// The last `desktop_read`: the window read and the controls shown, numbered from 1.
struct Reading {
    app: String,
    /// The window: its process (macOS) or handle (Windows).
    window: u64,
    shown: Vec<Element>,
}

static LAST_READ: Mutex<Option<Reading>> = Mutex::new(None);

/// A role as people say it: `AXPopUpButton` / `ControlType.ComboBox` → "pop up button" / "combo box".
fn plain_role(raw: &str) -> String {
    let r = raw.strip_prefix("ControlType.").or_else(|| raw.strip_prefix("AX")).unwrap_or(raw);
    let mut out = String::new();
    for (i, c) in r.chars().enumerate() {
        if c.is_uppercase() && i > 0 && !out.ends_with(' ') {
            out.push(' ');
        }
        out.extend(c.to_lowercase());
    }
    match out.as_str() {
        "static text" => "text".into(),
        "edit" => "text field".into(),
        "hyperlink" => "link".into(),
        _ => out,
    }
}

/// Whether a control is worth a line: what can be clicked, typed into or read. Pure
/// containers (groups, panes, scroll areas) are left out; their contents are not.
fn worth_showing(e: &Element) -> bool {
    const CONTAINERS: &[&str] = &[
        "group", "scroll area", "split group", "layout area", "layout item", "unknown", "pane", "window", "scroll bar", "splitter",
        "title bar", "thumb", "value indicator", "matte", "ruler", "growl area", "layout", "web area", "toolbar", "tool bar",
        "menu bar", "list", "table", "outline", "browser", "tab group", "custom", "separator", "splitter", "header",
    ];
    if e.w < 1.0 || e.h < 1.0 {
        return false;
    }
    let editable = matches!(e.role.as_str(), "text field" | "text area" | "secure text field" | "search field" | "combo box" | "document");
    let named = !e.name.trim().is_empty() || e.value.as_deref().is_some_and(|v| !v.trim().is_empty());
    (editable || named) && !CONTAINERS.contains(&e.role.as_str())
}

/// At most this many lines in a reading (`find` narrows a big window down).
const MAX_SHOWN: usize = 200;

fn cut(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > n {
        format!("{}…", s.chars().take(n).collect::<String>())
    } else {
        s
    }
}

/// The controls worth showing, narrowed to those that mention `find`, and how many more
/// there were past [`MAX_SHOWN`].
fn pick(all: Vec<Element>, find: Option<&str>) -> (Vec<Element>, usize) {
    let want = find.map(|f| f.trim().to_lowercase()).filter(|f| !f.is_empty());
    let mut kept: Vec<Element> = all
        .into_iter()
        .filter(worth_showing)
        .filter(|e| match &want {
            Some(w) => e.name.to_lowercase().contains(w) || e.value.as_deref().unwrap_or("").to_lowercase().contains(w) || e.role.contains(w.as_str()),
            None => true,
        })
        .collect();
    let more = kept.len().saturating_sub(MAX_SHOWN);
    kept.truncate(MAX_SHOWN);
    (kept, more)
}

/// A reading as Claude gets it: a numbered line per control, with its center in the last
/// screen picture when there is one (`to_picture`).
fn render(app: &str, title: &str, shown: &[Element], more: usize, partial: bool, find: Option<&str>, to_picture: impl Fn(f64, f64) -> Option<(i64, i64)>) -> String {
    let mut out = format!(
        "{app}{} — {} control{}{}, numbered for desktop_click {{\"ref\": n}}:\n",
        if title.is_empty() { String::new() } else { format!(" — {}", cut(title, 80)) },
        shown.len(),
        if shown.len() == 1 { "" } else { "s" },
        find.map(|f| format!(" mentioning {f:?}")).unwrap_or_default(),
    );
    for (i, e) in shown.iter().enumerate() {
        let mut line = format!("[{}] {}", i + 1, e.role);
        if !e.name.trim().is_empty() {
            line += &format!(" \"{}\"", cut(&e.name, 80));
        }
        if let Some(v) = e.value.as_deref().filter(|v| !v.trim().is_empty() && v.trim() != e.name.trim()) {
            line += &format!(" = \"{}\"", cut(v, 120));
        }
        let (cx, cy) = e.center();
        if let Some((x, y)) = to_picture(cx, cy) {
            line += &format!(" at {x},{y}");
        }
        // Where typing goes (lists and cells say "focused" of every selected row: left out).
        if e.focused && matches!(e.role.as_str(), "text field" | "text area" | "search field" | "combo box" | "secure text field" | "document") {
            line += " (focused)";
        }
        if !e.enabled {
            line += " (disabled)";
        }
        out += &line;
        out.push('\n');
    }
    if shown.is_empty() {
        out += "(nothing readable: this app does not describe its controls; take screen_capture instead)\n";
    }
    if more > 0 {
        out += &format!("({more} more not shown: narrow down with `find`)\n");
    }
    if partial {
        out += "(the window is too big to read whole in time: the rest is left out; narrow down with `find`, or scroll)\n";
    }
    out += "Numbers hold until the window changes: after an action, read again.";
    out
}

/// What a click on `[n]` of the last reading would hit, for the owner's question.
fn ref_summary(n: i64) -> String {
    let last = LAST_READ.lock().unwrap_or_else(|e| e.into_inner());
    match last.as_ref().and_then(|r| usize::try_from(n - 1).ok().and_then(|i| r.shown.get(i)).map(|e| (r, e))) {
        Some((r, e)) if e.name.trim().is_empty() => format!("{} in {}", e.role, r.app),
        Some((r, e)) => format!("{} \"{}\" in {}", e.role, cut(&e.name, 60), r.app),
        None => format!("[{n}]"),
    }
}

/// The control `[n]` of the last reading, its window, and the window's app.
fn by_ref(n: i64) -> Result<(Element, u64, String)> {
    let last = LAST_READ.lock().unwrap_or_else(|e| e.into_inner());
    let r = last.as_ref().ok_or_else(|| anyhow!("ref: a number from desktop_read (read the window first)"))?;
    let e = usize::try_from(n - 1).ok().and_then(|i| r.shown.get(i)).ok_or_else(|| anyhow!("ref {n}: the last desktop_read shows {} controls", r.shown.len()))?;
    Ok((e.clone(), r.window, r.app.clone()))
}

/// One JSON line of the Windows reading (UI Automation) as a control (None: the "cut short" mark, or junk).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn uia_element(line: &str) -> Option<Element> {
    let j: Value = serde_json::from_str(line.trim()).ok()?;
    if j.get("cut").is_some() {
        return None;
    }
    let password = j["pw"] == true;
    let role = if password { "secure text field".to_string() } else { plain_role(j["t"].as_str()?) };
    Some(Element {
        role,
        name: j["n"].as_str().unwrap_or("").to_string(),
        value: if password { None } else { j["v"].as_str().map(str::to_string) },
        x: j["x"].as_f64()?,
        y: j["y"].as_f64()?,
        w: j["w"].as_f64().unwrap_or(0.0),
        h: j["h"].as_f64().unwrap_or(0.0),
        focused: j["f"] == true,
        enabled: j["e"] != false,
    })
}

fn remember(app: &str, window: u64, shown: Vec<Element>) {
    *LAST_READ.lock().unwrap_or_else(|e| e.into_inner()) = Some(Reading { app: app.to_string(), window, shown });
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
            match a["ref"].as_i64() {
                Some(r) => format!("{how} {}", ref_summary(r)),
                None => format!("{how} at {}, {}", n("x"), n("y")),
            }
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
             switch on Settings → Permissions → \"Let the assistant use the mouse and keyboard\" in C2. Do not retry before that."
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
        // Windows (paths compared without case): the sign-in and permission prompts,
        // Settings, Windows Security, Credential Manager's window, and C2 itself.
        "\\consent.exe",
        "\\credentialuibroker.exe",
        "\\logonui.exe",
        "\\systemsettings.exe",
        "\\sechealthui.exe",
        "\\c2ly-desktop.exe",
        "\\c2 cloud",
    ];
    let lower = path.to_lowercase();
    GUARDED.iter().any(|g| path.contains(g) || (g.starts_with('\\') && lower.contains(g)))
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
        fn AXUIElementCreateApplication(pid: i32) -> Ptr;
        fn AXUIElementCreateSystemWide() -> Ptr;
        fn AXUIElementCopyAttributeValue(e: Ptr, attr: Ptr, out: *mut Ptr) -> i32;
        fn AXUIElementSetMessagingTimeout(e: Ptr, seconds: f32) -> i32;
        fn AXValueGetValue(v: Ptr, kind: u32, out: *mut c_void) -> bool;
        fn AXUIElementCopyMultipleAttributeValues(e: Ptr, attrs: Ptr, options: u32, out: *mut Ptr) -> i32;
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
        fn CFGetTypeID(p: Ptr) -> usize;
        fn CFStringGetTypeID() -> usize;
        fn CFNumberGetTypeID() -> usize;
        fn CFBooleanGetTypeID() -> usize;
        fn CFArrayGetTypeID() -> usize;
        fn CFBooleanGetValue(b: Ptr) -> bool;
        fn CFArrayCreate(alloc: Ptr, values: *const Ptr, n: isize, callbacks: *const c_void) -> Ptr;
        static kCFTypeArrayCallBacks: c_void;
        fn CFStringGetLength(s: Ptr) -> isize;
        fn CFStringGetMaximumSizeForEncoding(len: isize, enc: u32) -> isize;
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

    /// An attribute of an accessibility element, owned (null: none).
    fn attr(e: Ptr, name: &str) -> Cf {
        let k = cfstr(name);
        let mut out: Ptr = std::ptr::null();
        if unsafe { AXUIElementCopyAttributeValue(e, k.0, &mut out) } != 0 {
            return Cf(std::ptr::null());
        }
        Cf(out)
    }

    /// A CF string of any length.
    fn long_string(p: Ptr) -> String {
        if p.is_null() || unsafe { CFGetTypeID(p) != CFStringGetTypeID() } {
            return String::new();
        }
        let len = unsafe { CFStringGetLength(p) }.min(20_000);
        let cap = unsafe { CFStringGetMaximumSizeForEncoding(len, UTF8) } + 1;
        let mut buf = vec![0u8; cap.max(1) as usize];
        if unsafe { CFStringGetCString(p, buf.as_mut_ptr() as *mut c_char, buf.len() as isize, UTF8) } {
            let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            String::from_utf8_lossy(&buf[..end]).into_owned()
        } else {
            String::new()
        }
    }

    fn text_attr(e: Ptr, name: &str) -> String {
        long_string(attr(e, name).0)
    }



    fn frame(e: Ptr) -> Rect {
        let mut r = Rect::default();
        let p = attr(e, "AXPosition");
        let s = attr(e, "AXSize");
        unsafe {
            if !p.0.is_null() {
                AXValueGetValue(p.0, 1, &mut r.origin as *mut Point as *mut c_void); // kAXValueCGPointType
            }
            if !s.0.is_null() {
                AXValueGetValue(s.0, 2, &mut r.size as *mut Size as *mut c_void); // kAXValueCGSizeType
            }
        }
        r
    }

    /// The attributes read of every control, asked in one call (one round trip to the app
    /// instead of one per attribute: a big window is read in a fraction of the time).
    const ATTRS: [&str; 11] =
        ["AXRole", "AXSubrole", "AXTitle", "AXDescription", "AXPlaceholderValue", "AXValue", "AXPosition", "AXSize", "AXFocused", "AXEnabled", "AXChildren"];

    struct Attrs(Cf);
    impl Attrs {
        fn of(e: Ptr, names: &Cf) -> Option<Attrs> {
            let mut out: Ptr = std::ptr::null();
            (unsafe { AXUIElementCopyMultipleAttributeValues(e, names.0, 0, &mut out) } == 0 && !out.is_null()).then(|| Attrs(Cf(out)))
        }
        /// Attribute `i` of [`ATTRS`] (not owned: lives as long as `self`).
        fn get(&self, i: usize) -> Ptr {
            if (i as isize) < unsafe { CFArrayGetCount(self.0 .0) } {
                unsafe { CFArrayGetValueAtIndex(self.0 .0, i as isize) }
            } else {
                std::ptr::null()
            }
        }
        fn text(&self, i: usize) -> String {
            long_string(self.get(i))
        }
        fn flag(&self, i: usize) -> Option<bool> {
            let v = self.get(i);
            (!v.is_null() && unsafe { CFGetTypeID(v) == CFBooleanGetTypeID() }).then(|| unsafe { CFBooleanGetValue(v) })
        }
    }

    fn attr_names() -> (Vec<Cf>, Cf) {
        let names: Vec<Cf> = ATTRS.iter().map(|a| cfstr(a)).collect();
        let ptrs: Vec<Ptr> = names.iter().map(|n| n.0).collect();
        let array = Cf(unsafe { CFArrayCreate(std::ptr::null(), ptrs.as_ptr(), ptrs.len() as isize, &kCFTypeArrayCallBacks as *const c_void) });
        (names, array)
    }

    /// A string or number value as text (a slider, a check box's 0/1).
    fn value_text(v: Ptr) -> Option<String> {
        if v.is_null() {
            return None;
        }
        let t = unsafe { CFGetTypeID(v) };
        if t == unsafe { CFStringGetTypeID() } {
            Some(long_string(v))
        } else if t == unsafe { CFNumberGetTypeID() } {
            let mut f = 0f64;
            unsafe { CFNumberGetValue(v, 13, &mut f as *mut f64 as *mut c_void) }; // kCFNumberDoubleType
            Some(if f.fract() == 0.0 { format!("{}", f as i64) } else { format!("{f:.2}") })
        } else {
            None
        }
    }

    /// How a reading goes: what is left of its budget, and when it must stop.
    struct Walk<'a> {
        names: &'a Cf,
        budget: usize,
        until: std::time::Instant,
        cut_short: bool,
    }

    /// The controls under `e`, depth first (the order they are read on screen), kept to
    /// those whose center is inside `within` (what is scrolled away is left out).
    fn walk(e: Ptr, depth: usize, within: Option<&Rect>, out: &mut Vec<Element>, w: &mut Walk) {
        if depth > 40 {
            return;
        }
        if w.budget == 0 || std::time::Instant::now() > w.until {
            w.cut_short = true;
            return;
        }
        w.budget -= 1;
        let Some(a) = Attrs::of(e, w.names) else { return };
        let sub = a.text(1);
        let secret = sub == "AXSecureTextField";
        let role = match sub.as_str() {
            "AXSecureTextField" => "secure text field".to_string(),
            "AXSearchField" => "search field".to_string(),
            _ => plain_role(&a.text(0)),
        };
        let mut name = a.text(2);
        if name.trim().is_empty() {
            name = a.text(3);
        }
        if name.trim().is_empty() && matches!(role.as_str(), "text field" | "text area" | "search field" | "combo box" | "secure text field") {
            name = a.text(4);
        }
        let mut f = Rect::default();
        unsafe {
            let (p, s) = (a.get(6), a.get(7));
            if !p.is_null() {
                AXValueGetValue(p, 1, &mut f.origin as *mut Point as *mut c_void); // kAXValueCGPointType
            }
            if !s.is_null() {
                AXValueGetValue(s, 2, &mut f.size as *mut Size as *mut c_void); // kAXValueCGSizeType
            }
        }
        let mut el = Element {
            role,
            name,
            value: if secret { None } else { value_text(a.get(5)) },
            x: f.origin.x,
            y: f.origin.y,
            w: f.size.w,
            h: f.size.h,
            focused: a.flag(8) == Some(true),
            enabled: a.flag(9) != Some(false),
        };
        // Text shown as such is its name, not a value beside it.
        if el.role == "text" && el.name.trim().is_empty() {
            el.name = el.value.take().unwrap_or_default();
        }
        let inside = within.is_none_or(|r| contains(r, Point { x: el.x + el.w / 2.0, y: el.y + el.h / 2.0 }));
        if inside && depth > 0 {
            out.push(el);
        }
        let kids = a.get(10);
        if kids.is_null() || unsafe { CFGetTypeID(kids) != CFArrayGetTypeID() } {
            return;
        }
        for i in 0..unsafe { CFArrayGetCount(kids) } {
            walk(unsafe { CFArrayGetValueAtIndex(kids, i) }, depth + 1, within, out, w);
        }
    }

    /// The front window of a process, read: its title, its frame and its controls (with
    /// the app's open menus first). On a thread of its own, given up after a few seconds:
    /// an app that hangs must not hang C2.
    fn read_window(pid: i32) -> Result<(String, Vec<Element>, bool)> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(read_window_now(pid));
        });
        rx.recv_timeout(std::time::Duration::from_secs(8)).unwrap_or_else(|_| Err(anyhow!("the app took too long to describe its window; take screen_capture instead")))
    }

    fn read_window_now(pid: i32) -> Result<(String, Vec<Element>, bool)> {
        let wide = Cf(unsafe { AXUIElementCreateSystemWide() });
        unsafe { AXUIElementSetMessagingTimeout(wide.0, 1.5) };
        let app = Cf(unsafe { AXUIElementCreateApplication(pid) });
        let mut win = attr(app.0, "AXFocusedWindow");
        if win.0.is_null() {
            win = attr(app.0, "AXMainWindow");
        }
        let mut out = Vec::new();
        let (_names, names) = attr_names();
        let mut w = Walk { names: &names, budget: 4000, until: std::time::Instant::now() + std::time::Duration::from_secs(5), cut_short: false };
        // An open menu (or pop-up list) belongs to the app, not to the window.
        let kids = attr(app.0, "AXChildren");
        if !kids.0.is_null() && unsafe { CFGetTypeID(kids.0) == CFArrayGetTypeID() } {
            for i in 0..unsafe { CFArrayGetCount(kids.0) } {
                let k = unsafe { CFArrayGetValueAtIndex(kids.0, i) };
                if text_attr(k, "AXRole") == "AXMenu" {
                    walk(k, 1, None, &mut out, &mut w);
                }
            }
        }
        if win.0.is_null() {
            if out.is_empty() {
                return Err(anyhow!("this app shows no window to read; take screen_capture instead"));
            }
            return Ok((String::new(), out, w.cut_short));
        }
        let title = text_attr(win.0, "AXTitle");
        let f = frame(win.0);
        walk(win.0, 0, Some(&f), &mut out, &mut w);
        Ok((title, out, w.cut_short))
    }

    /// The window to read: the app named (as desktop_apps shows it), else the one in front.
    fn target_window(app: Option<&str>) -> Result<Window> {
        trusted()?;
        let ws = windows();
        if ws.is_empty() {
            return Err(anyhow!(
                "C2 cannot see which windows are on screen. Tell the user, in their language: allow C2 under \
                 System Settings → Privacy & Security → Screen & System Audio Recording, then quit and reopen C2."
            ));
        }
        let w = match app.map(str::trim).filter(|a| !a.is_empty()) {
            Some(a) => ws.into_iter().find(|w| w.app.eq_ignore_ascii_case(a)).ok_or_else(|| anyhow!("no window of {a} on screen (desktop_apps lists them; desktop_focus opens an app)"))?,
            None => ws.into_iter().next().expect("not empty"),
        };
        if is_own(&w) {
            return Err(anyhow!("{} is not for you to read or operate (C2's own window, passwords, keychain or System Settings).", w.app));
        }
        Ok(w)
    }

    fn read(app: Option<String>, find: Option<String>) -> Result<Value> {
        let w = target_window(app.as_deref())?;
        let (title, all, partial) = read_window(w.pid)?;
        let (shown, more) = pick(all, find.as_deref());
        let text = render(&w.app, if title.is_empty() { &w.title } else { &title }, &shown, more, partial, find.as_deref(), |x, y| to_picture(Point { x, y }));
        remember(&w.app, w.pid as u64, shown);
        Ok(json!({ "text": text }))
    }

    /// A process's front window, read and shown as Claude would get it (tests).
    #[cfg(test)]
    pub fn read_pid(pid: i32, find: Option<&str>) -> Result<String> {
        let (title, all, partial) = read_window(pid)?;
        let (shown, more) = pick(all, find);
        Ok(render("app", &title, &shown, more, partial, find, |_, _| None))
    }

    /// Clicks control `[n]` of the last reading, once its window shows it still there.
    fn click_ref(n: i64, right: bool, double: bool) -> Result<String> {
        trusted()?;
        let (el, pid, app) = by_ref(n)?;
        let (_, now, _) = read_window(pid as i32)?;
        if !now.iter().any(|e| e.same_as(&el)) {
            return Err(anyhow!("[{n}] is no longer where desktop_read saw it (the window changed): read it again"));
        }
        let (x, y) = el.center();
        let p = Point { x, y };
        if windows().iter().find(|w| contains(&w.bounds, p)).is_some_and(|w| w.pid as u64 != pid) {
            return Err(anyhow!("[{n}] is covered by another window: bring {app} to the front (desktop_focus) and read it again"));
        }
        check_target(Some(p))?;
        click(p, right, double)?;
        Ok(format!("clicked [{n}] {} in {app}; desktop_read (or screen_capture) shows the result", if el.name.is_empty() { el.role } else { format!("{} \"{}\"", el.role, cut(&el.name, 60)) }))
    }

    pub async fn call(tool: &str, a: &Value) -> Result<Value> {
        match tool {
            "desktop_read" => {
                let (app, find) = (a["app"].as_str().map(str::to_string), a["find"].as_str().map(str::to_string));
                tokio::task::spawn_blocking(move || read(app, find)).await.map_err(|e| anyhow!("{e}"))?
            }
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
            "desktop_click" if a["ref"].is_i64() => {
                let (n, right, double) = (a["ref"].as_i64().unwrap_or(0), a["button"].as_str() == Some("right"), a["double"].as_bool() == Some(true));
                let said = tokio::task::spawn_blocking(move || click_ref(n, right, double)).await.map_err(|e| anyhow!("{e}"))??;
                Ok(json!({ "text": said }))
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

#[cfg(target_os = "windows")]
mod imp {
    //! Windows: the input goes through SendInput, the windows are read with the user32
    //! window functions, the clipboard through PowerShell. Nothing to allow first (unlike
    //! macOS), but Windows keeps two things out of reach that are said plainly: windows
    //! of programs run as administrator (a normal program's input does not reach them)
    //! and the secure desktop (UAC prompts, Ctrl+Alt+Del), which C2 cannot even see.
    use super::*;
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, POINT, RECT};
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows_sys::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    /// Programs whose prompts guard the computer: while one is up, nothing is done.
    const PROMPTS: &[&str] = &["\\consent.exe", "\\credentialuibroker.exe", "\\logonui.exe"];

    struct Window {
        hwnd: HWND,
        app: String,
        title: String,
        pid: u32,
        path: String,
        rect: RECT,
    }

    /// In real pixels, as the screen picture is (screen.rs): for this thread only.
    fn real_pixels() {
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    }

    /// The whole virtual screen (every monitor): left, top, width, height.
    fn screen() -> (f64, f64, f64, f64) {
        unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN) as f64,
                GetSystemMetrics(SM_YVIRTUALSCREEN) as f64,
                GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1) as f64,
                GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1) as f64,
            )
        }
    }

    fn process_path(pid: u32) -> String {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return String::new();
            }
            let mut buf = vec![0u16; 1024];
            let mut n = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut n) != 0;
            CloseHandle(h);
            if ok { String::from_utf16_lossy(&buf[..n as usize]) } else { String::new() }
        }
    }

    fn token_elevated(process: HANDLE) -> Option<bool> {
        unsafe {
            let mut token: HANDLE = std::ptr::null_mut();
            if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
                return None;
            }
            let mut e = TOKEN_ELEVATION { TokenIsElevated: 0 };
            let mut n = 0u32;
            let ok = GetTokenInformation(token, TokenElevation, &mut e as *mut _ as *mut c_void, std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut n) != 0;
            CloseHandle(token);
            ok.then_some(e.TokenIsElevated != 0)
        }
    }

    /// Whether Windows keeps C2's input from the program: it runs as administrator (or is
    /// the system's) while C2 does not.
    fn out_of_reach(pid: u32) -> bool {
        if token_elevated(unsafe { GetCurrentProcess() }) == Some(true) {
            return false;
        }
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return true;
            }
            let e = token_elevated(h);
            CloseHandle(h);
            e != Some(false)
        }
    }

    fn describe(hwnd: HWND) -> Window {
        unsafe {
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            let mut buf = vec![0u16; 512];
            let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
            let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
            GetWindowRect(hwnd, &mut rect);
            let path = process_path(pid);
            let app = std::path::Path::new(&path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            Window { hwnd, app, title: String::from_utf16_lossy(&buf[..n]), pid, path, rect }
        }
    }

    unsafe extern "system" fn each(hwnd: HWND, all: LPARAM) -> i32 {
        (*(all as *mut Vec<usize>)).push(hwnd as usize);
        1
    }

    /// The normal windows on screen, front to back (with the guarding prompts).
    fn windows() -> Vec<Window> {
        let mut all: Vec<usize> = Vec::new();
        unsafe { EnumWindows(Some(each), &mut all as *mut Vec<usize> as LPARAM) };
        let mut out = vec![];
        for h in all {
            let hwnd = h as HWND;
            unsafe {
                if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                    continue;
                }
                let mut cloaked = 0u32;
                DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, &mut cloaked as *mut u32 as *mut c_void, 4);
                if cloaked != 0 {
                    continue;
                }
            }
            let w = describe(hwnd);
            let tool = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_TOOLWINDOW != 0;
            let prompt = is_prompt(&w.path);
            if !prompt && (tool || w.title.is_empty() || w.title == "Program Manager") {
                continue;
            }
            if w.rect.right - w.rect.left < 2 || w.rect.bottom - w.rect.top < 2 {
                continue;
            }
            out.push(w);
        }
        out
    }

    fn is_prompt(path: &str) -> bool {
        let p = path.to_ascii_lowercase();
        PROMPTS.iter().any(|g| p.ends_with(g))
    }

    fn is_own(w: &Window) -> bool {
        w.pid == std::process::id() || guarded(&w.path) || is_prompt(&w.path)
    }

    /// A point of the last picture, in real pixels of the virtual screen.
    fn to_pixels(x: f64, y: f64) -> Result<(f64, f64)> {
        let (w, h) = shot().ok_or_else(|| anyhow!("take screen_capture first: coordinates are those of its picture"))?;
        if !(0.0..=w).contains(&x) || !(0.0..=h).contains(&y) {
            return Err(anyhow!("{x}, {y} is outside the last picture ({w} x {h})"));
        }
        let (l, t, sw, sh) = screen();
        Ok((l + x * sw / w, t + y * sh / h))
    }

    fn to_picture(px: f64, py: f64) -> Option<(i64, i64)> {
        let (w, h) = shot()?;
        let (l, t, sw, sh) = screen();
        Some((((px - l) * w / sw).round() as i64, ((py - t) * h / sh).round() as i64))
    }

    /// Refused while a guarding prompt is up, or when the window at `at` (else the one in
    /// front) is C2's, guards the computer, or runs as administrator.
    fn check_target(at: Option<(f64, f64)>) -> Result<()> {
        if let Some(w) = windows().iter().find(|w| is_prompt(&w.path)) {
            return Err(anyhow!("a Windows sign-in or permission prompt is open ({}): only the user answers it. Ask them to; do not act on it.", w.app));
        }
        let hwnd = match at {
            Some((x, y)) => unsafe { GetAncestor(WindowFromPoint(POINT { x: x.round() as i32, y: y.round() as i32 }), GA_ROOT) },
            None => unsafe { GetForegroundWindow() },
        };
        if hwnd.is_null() {
            return Ok(());
        }
        let w = describe(hwnd);
        let name = if w.app.is_empty() { "this window".to_string() } else { w.app.clone() };
        if is_own(&w) {
            return Err(anyhow!("{name} is not for you to operate (C2's own window, passwords or Windows Settings): ask the user to do this part."));
        }
        if out_of_reach(w.pid) {
            return Err(anyhow!(
                "{name} runs as administrator: Windows does not let C2's mouse and keyboard reach it. Ask the user to do this part \
                 (or to open that program normally, without administrator rights)."
            ));
        }
        Ok(())
    }

    fn send(inputs: &[INPUT]) -> Result<()> {
        let n = unsafe { SendInput(inputs.len() as u32, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
        if n as usize != inputs.len() {
            return Err(anyhow!("Windows did not take the input (the screen may be locked, or a system prompt is open)"));
        }
        Ok(())
    }

    fn mouse(dx: i32, dy: i32, data: i32, flags: u32) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
        }
    }

    fn keyboard(vk: u16, scan: u16, flags: u32) -> INPUT {
        INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
    }

    fn pause(ms: u64) {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }

    /// Moves the pointer to a point of the virtual screen (real pixels).
    fn move_to(x: f64, y: f64) -> Result<()> {
        let (l, t, sw, sh) = screen();
        let nx = ((x - l) * 65535.0 / (sw - 1.0).max(1.0)).round().clamp(0.0, 65535.0) as i32;
        let ny = ((y - t) * 65535.0 / (sh - 1.0).max(1.0)).round().clamp(0.0, 65535.0) as i32;
        send(&[mouse(nx, ny, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK)])
    }

    fn click(x: f64, y: f64, right: bool, double: bool) -> Result<()> {
        move_to(x, y)?;
        pause(30);
        let (down, up) = if right { (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP) } else { (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP) };
        for _ in 0..(if double { 2 } else { 1 }) {
            send(&[mouse(0, 0, 0, down), mouse(0, 0, 0, up)])?;
            pause(40);
        }
        Ok(())
    }

    fn is_extended(vk: u16) -> bool {
        matches!(vk, 0x21..=0x28 | 0x2D | 0x2E | 0x5B)
    }

    fn press(vk: u16, mods: &[u16]) -> Result<()> {
        let ext = |v: u16| if is_extended(v) { KEYEVENTF_EXTENDEDKEY } else { 0 };
        let mut all: Vec<INPUT> = mods.iter().map(|m| keyboard(*m, 0, ext(*m))).collect();
        all.push(keyboard(vk, 0, ext(vk)));
        all.push(keyboard(vk, 0, ext(vk) | KEYEVENTF_KEYUP));
        all.extend(mods.iter().rev().map(|m| keyboard(*m, 0, ext(*m) | KEYEVENTF_KEYUP)));
        send(&all)
    }

    fn type_text(text: &str) -> Result<()> {
        let mut batch: Vec<INPUT> = Vec::new();
        let flush = |batch: &mut Vec<INPUT>| -> Result<()> {
            if !batch.is_empty() {
                send(batch)?;
                batch.clear();
                pause(10);
            }
            Ok(())
        };
        for c in text.chars() {
            match c {
                '\r' => continue,
                '\n' | '\t' => {
                    let vk = if c == '\n' { 0x0D } else { 0x09 };
                    batch.push(keyboard(vk, 0, 0));
                    batch.push(keyboard(vk, 0, KEYEVENTF_KEYUP));
                }
                _ => {
                    // A character outside the BMP is two UTF-16 units: both down, then both
                    // up (one unit down and up at a time loses it in many programs).
                    let mut units = [0u16; 2];
                    let units = c.encode_utf16(&mut units);
                    batch.extend(units.iter().map(|u| keyboard(0, *u, KEYEVENTF_UNICODE)));
                    batch.extend(units.iter().map(|u| keyboard(0, *u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)));
                }
            }
            if batch.len() >= 64 {
                flush(&mut batch)?;
            }
        }
        flush(&mut batch)
    }

    fn key_code(k: &str) -> Option<u16> {
        let named = match k {
            "enter" | "return" => 0x0D,
            "tab" => 0x09,
            "space" => 0x20,
            "backspace" => 0x08,
            "escape" | "esc" => 0x1B,
            "delete" | "forwarddelete" | "del" => 0x2E,
            "insert" => 0x2D,
            "left" => 0x25,
            "up" => 0x26,
            "right" => 0x27,
            "down" => 0x28,
            "home" => 0x24,
            "end" => 0x23,
            "pageup" => 0x21,
            "pagedown" => 0x22,
            "`" => 0xC0,
            "-" => 0xBD,
            "=" => 0xBB,
            "[" => 0xDB,
            "]" => 0xDD,
            "\\" => 0xDC,
            ";" => 0xBA,
            "'" => 0xDE,
            "," => 0xBC,
            "." => 0xBE,
            "/" => 0xBF,
            _ => {
                if let Some(n) = k.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()).filter(|n| (1..=12).contains(n)) {
                    return Some(0x6F + n);
                }
                let mut cs = k.chars();
                let (Some(c), None) = (cs.next(), cs.next()) else { return None };
                return c.is_ascii_alphanumeric().then(|| c.to_ascii_uppercase() as u16);
            }
        };
        Some(named)
    }

    fn mod_code(m: &str) -> u16 {
        match m {
            "cmd" => 0x5B, // the Windows key
            "shift" => 0x10,
            "ctrl" => 0x11,
            _ => 0x12, // alt
        }
    }

    fn scroll(x: f64, y: f64, dir: &str, amount: i32) -> Result<()> {
        move_to(x, y)?;
        pause(30);
        let (flags, data) = match dir {
            "up" => (MOUSEEVENTF_WHEEL, amount * 40),
            "down" => (MOUSEEVENTF_WHEEL, -amount * 40),
            "left" => (MOUSEEVENTF_HWHEEL, -amount * 40),
            "right" => (MOUSEEVENTF_HWHEEL, amount * 40),
            other => return Err(anyhow!("direction is up, down, left or right, not {other}")),
        };
        send(&[mouse(0, 0, data, flags)]) // 120 is a notch of three lines: 40 a line
    }

    /// The window of a program (its name, as desktop_apps shows it) or with this title.
    fn find_window(app: &str) -> Option<Window> {
        let want = app.to_lowercase();
        let want = want.strip_suffix(".exe").unwrap_or(&want).to_string();
        let ws = windows();
        let pick = ws.iter().position(|w| w.app.to_lowercase() == want).or_else(|| ws.iter().position(|w| w.title.to_lowercase().contains(&want)))?;
        ws.into_iter().nth(pick)
    }

    fn bring_to_front(w: &Window) -> bool {
        unsafe {
            if IsIconic(w.hwnd) != 0 {
                ShowWindow(w.hwnd, SW_RESTORE);
            }
            // Windows lets a program in the background take the front after a key press:
            // a lone Alt (no menu opens: a second Alt closes it).
            let _ = send(&[keyboard(0x12, 0, 0), keyboard(0x12, 0, KEYEVENTF_KEYUP)]);
            SetForegroundWindow(w.hwnd);
            pause(200);
            GetForegroundWindow() == w.hwnd
        }
    }

    /// Runs one of the user32 steps on a thread of its own, in real pixels.
    async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
        tokio::task::spawn_blocking(move || {
            real_pixels();
            f()
        })
        .await
        .map_err(|e| anyhow!("{e}"))?
    }

    async fn powershell(script: &str, input: Option<&str>) -> Result<String> {
        use base64::Engine;
        use tokio::io::AsyncWriteExt;
        let utf16: Vec<u8> = script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        let encoded = base64::engine::general_purpose::STANDARD.encode(&utf16);
        let mut cmd = tokio::process::Command::new("powershell");
        cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &encoded])
            .creation_flags(crate::CREATE_NO_WINDOW)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut child = cmd.spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(input.unwrap_or("").as_bytes()).await?;
        }
        let out = child.wait_with_output().await?;
        if !out.status.success() {
            return Err(anyhow!("{}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    async fn clipboard(text: Option<&str>) -> Result<Value> {
        match text {
            None => {
                let t = powershell("[Console]::OutputEncoding = [Text.Encoding]::UTF8; $t = Get-Clipboard -Raw; if ($t) { [Console]::Out.Write($t) }", None).await?;
                let shown: String = t.chars().take(16_384).collect();
                Ok(json!({ "text": if shown.len() < t.len() { format!("{shown}\n(cut: the clipboard holds {} characters)", t.chars().count()) } else { shown } }))
            }
            Some(t) => {
                powershell("[Console]::InputEncoding = [Text.Encoding]::UTF8; $t = [Console]::In.ReadToEnd(); Set-Clipboard -Value $t", Some(t)).await?;
                Ok(json!({ "text": format!("put {} characters on the clipboard", t.chars().count()) }))
            }
        }
    }

    fn num(a: &Value, k: &str) -> Result<f64> {
        a[k].as_f64().ok_or_else(|| anyhow!("{k}: a number (a point of the last screen_capture picture)"))
    }

    /// Reads a window's controls with UI Automation (the .NET client that comes with
    /// Windows), in real pixels: one JSON line per control, depth first, stopping after a
    /// few thousand controls or a few seconds. Password fields never give their value.
    fn uia_script(hwnd: usize) -> String {
        format!(
            r#"[Console]::OutputEncoding = [Text.Encoding]::UTF8
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public class C2Dpi {{ [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c); [DllImport("user32.dll")] public static extern bool SetProcessDPIAware(); }}'
if (-not [C2Dpi]::SetProcessDpiAwarenessContext([IntPtr](-4))) {{ [C2Dpi]::SetProcessDPIAware() | Out-Null }}
$A = [System.Windows.Automation.AutomationElement]
$root = $A::FromHandle([IntPtr]{hwnd})
$walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
$vp = [System.Windows.Automation.ValuePattern]::Pattern
$clock = [Diagnostics.Stopwatch]::StartNew()
$stack = New-Object System.Collections.Stack
$stack.Push(@($root, 0))
$n = 0
while ($stack.Count -gt 0) {{
  if ($n -ge 4000 -or $clock.ElapsedMilliseconds -gt 6000) {{ '{{"cut":true}}'; break }}
  $item = $stack.Pop(); $e = $item[0]; $d = $item[1]; $n++
  try {{
    $c = $e.Current
    if ($d -gt 0) {{
      $r = $c.BoundingRectangle
      if (-not $c.IsOffscreen -and -not [double]::IsInfinity($r.X)) {{
        $v = $null
        if (-not $c.IsPassword) {{ $p = $null; if ($e.TryGetCurrentPattern($vp, [ref]$p)) {{ $v = $p.Current.Value }} }}
        @{{ t = $c.ControlType.ProgrammaticName; n = $c.Name; v = $v; pw = $c.IsPassword; x = $r.X; y = $r.Y; w = $r.Width; h = $r.Height; f = $c.HasKeyboardFocus; e = $c.IsEnabled }} | ConvertTo-Json -Compress
      }}
    }}
    if ($d -lt 40) {{
      $kids = New-Object System.Collections.ArrayList
      $k = $walker.GetFirstChild($e)
      while ($k -ne $null) {{ [void]$kids.Add($k); $k = $walker.GetNextSibling($k) }}
      for ($i = $kids.Count - 1; $i -ge 0; $i--) {{ $stack.Push(@($kids[$i], ($d + 1))) }}
    }}
  }} catch {{ }}
}}"#
        )
    }

    /// A window's controls, and whether the reading was cut short.
    async fn read_window(hwnd: usize) -> Result<(Vec<Element>, bool)> {
        let out = tokio::time::timeout(std::time::Duration::from_secs(15), powershell(&uia_script(hwnd), None))
            .await
            .map_err(|_| anyhow!("the program took too long to describe its window; take screen_capture instead"))??;
        let partial = out.lines().any(|l| l.contains("\"cut\""));
        Ok((out.lines().filter_map(uia_element).collect(), partial))
    }

    /// The window to read: the program named (as desktop_apps shows it), else the one in
    /// front; never C2's, a guarding one, or one run as administrator.
    fn target_window(app: Option<&str>) -> Result<(usize, String, String)> {
        let w = match app.map(str::trim).filter(|a| !a.is_empty()) {
            Some(a) => find_window(a).ok_or_else(|| anyhow!("no window of {a} on screen (desktop_apps lists them; desktop_focus opens a program)"))?,
            None => {
                let h = unsafe { GetForegroundWindow() };
                if h.is_null() {
                    return Err(anyhow!("no window in front; desktop_apps lists them"));
                }
                describe(unsafe { GetAncestor(h, GA_ROOT) })
            }
        };
        if is_own(&w) {
            return Err(anyhow!("{} is not for you to read or operate (C2's own window, passwords or Windows Settings).", w.app));
        }
        if out_of_reach(w.pid) {
            return Err(anyhow!("{} runs as administrator: out of C2's reach. Ask the user to do this part.", w.app));
        }
        Ok((w.hwnd as usize, w.app, w.title))
    }

    async fn read(app: Option<String>, find: Option<String>) -> Result<Value> {
        let (hwnd, name, title) = blocking(move || target_window(app.as_deref())).await?;
        let (all, partial) = read_window(hwnd).await?;
        let (shown, more) = pick(all, find.as_deref());
        let text = render(&name, &title, &shown, more, partial, find.as_deref(), to_picture);
        remember(&name, hwnd as u64, shown);
        Ok(json!({ "text": text }))
    }

    /// Clicks control `[n]` of the last reading, once its window shows it still there and
    /// nothing covers it.
    async fn click_ref(n: i64, right: bool, double: bool) -> Result<String> {
        let (el, hwnd, app) = by_ref(n)?;
        let (now, _) = read_window(hwnd as usize).await?;
        if !now.iter().any(|e| e.same_as(&el)) {
            return Err(anyhow!("[{n}] is no longer where desktop_read saw it (the window changed): read it again"));
        }
        let (x, y) = el.center();
        let what = if el.name.is_empty() { el.role.clone() } else { format!("{} \"{}\"", el.role, cut(&el.name, 60)) };
        blocking(move || {
            let at = unsafe { GetAncestor(WindowFromPoint(POINT { x: x.round() as i32, y: y.round() as i32 }), GA_ROOT) };
            if at as usize != hwnd as usize {
                return Err(anyhow!("[{n}] is covered by another window: bring {app} to the front (desktop_focus) and read it again"));
            }
            check_target(Some((x, y)))?;
            click(x, y, right, double)?;
            Ok(format!("clicked [{n}] {what} in {app}; desktop_read (or screen_capture) shows the result"))
        })
        .await
    }

    pub async fn call(tool: &str, a: &Value) -> Result<Value> {
        let a = a.clone();
        match tool {
            "desktop_read" => read(a["app"].as_str().map(str::to_string), a["find"].as_str().map(str::to_string)).await,
            "desktop_click" if a["ref"].is_i64() => {
                let said = click_ref(a["ref"].as_i64().unwrap_or(0), a["button"].as_str() == Some("right"), a["double"].as_bool() == Some(true)).await?;
                Ok(json!({ "text": said }))
            }
            "desktop_apps" => blocking(move || {
                let front = windows();
                let lines: Vec<String> = front
                    .iter()
                    .map(|w| {
                        let place = match (to_picture(w.rect.left as f64, w.rect.top as f64), to_picture(w.rect.right as f64, w.rect.bottom as f64)) {
                            (Some((x, y)), Some((r, b))) => format!(" at {x},{y} size {}x{}", r - x, b - y),
                            _ => String::new(),
                        };
                        let mark = if is_own(w) {
                            " (not for you to operate)"
                        } else if out_of_reach(w.pid) {
                            " (runs as administrator: out of reach)"
                        } else {
                            ""
                        };
                        format!("- {}{}{}{}", w.app, if w.title.is_empty() { String::new() } else { format!(" — {}", w.title) }, place, mark)
                    })
                    .collect();
                let head = match front.first() {
                    Some(w) => format!("In front: {}. Windows on screen, front to back", w.app),
                    None => "No window on screen".to_string(),
                };
                let note = if shot().is_none() { "\n(positions appear after a screen_capture: they are in its picture's coordinates)" } else { "" };
                Ok(json!({ "text": format!("{head}:\n{}{note}", lines.join("\n")) }))
            })
            .await,
            "desktop_click" => {
                let (x, y) = (num(&a, "x")?, num(&a, "y")?);
                let said = summary(tool, &a);
                blocking(move || {
                    let (px, py) = to_pixels(x, y)?;
                    check_target(Some((px, py)))?;
                    click(px, py, a["button"].as_str() == Some("right"), a["double"].as_bool() == Some(true))?;
                    Ok(json!({ "text": format!("{said} done; take screen_capture to see the result") }))
                })
                .await
            }
            "desktop_type" => {
                let text = a["text"].as_str().ok_or_else(|| anyhow!("text: what to type"))?.to_string();
                if text.chars().count() > 4000 {
                    return Err(anyhow!("at most 4000 characters at a time; for more, put it on the clipboard and paste"));
                }
                blocking(move || {
                    check_target(None)?;
                    type_text(&text)?;
                    Ok(json!({ "text": format!("typed {} characters into the window in front", text.chars().count()) }))
                })
                .await
            }
            "desktop_key" => {
                let keys = a["keys"].as_str().unwrap_or("").to_string();
                let (mods, k) = parse_keys(&keys)?;
                let vk = key_code(&k).ok_or_else(|| anyhow!("unknown key {k:?}: a letter, digit, enter, tab, space, backspace, delete, escape, an arrow, home, end, pageup, pagedown or f1–f12"))?;
                let mods: Vec<u16> = mods.iter().map(|m| mod_code(m)).collect();
                blocking(move || {
                    check_target(None)?;
                    press(vk, &mods)?;
                    Ok(json!({ "text": format!("pressed {keys}") }))
                })
                .await
            }
            "desktop_scroll" => {
                let (x, y) = (num(&a, "x")?, num(&a, "y")?);
                let amount = a["amount"].as_i64().unwrap_or(5).clamp(1, 50) as i32;
                let dir = a["direction"].as_str().unwrap_or("down").to_string();
                blocking(move || {
                    let (px, py) = to_pixels(x, y)?;
                    check_target(Some((px, py)))?;
                    scroll(px, py, &dir, amount)?;
                    Ok(json!({ "text": "scrolled; take screen_capture to see the result" }))
                })
                .await
            }
            "desktop_focus" => {
                let app = a["app"].as_str().unwrap_or("").trim().to_string();
                if app.is_empty() || app.len() > 100 || !app.chars().all(|c| c.is_alphanumeric() || " ._-".contains(c)) || app.starts_with(['-', '.']) {
                    return Err(anyhow!("app: the program's name as desktop_apps shows it, or its title (for example notepad, explorer, Excel)"));
                }
                if guarded(&format!("\\{app}.exe")) || guarded(&app) || is_prompt(&format!("\\{}.exe", app.to_ascii_lowercase())) {
                    return Err(anyhow!("{app} is not for you to operate: ask the user to do this part"));
                }
                let name = app.clone();
                let found = blocking(move || {
                    Ok(match find_window(&name) {
                        Some(w) if is_own(&w) => Err(anyhow!("{} is not for you to operate: ask the user to do this part", w.app)),
                        Some(w) => Ok(Some((bring_to_front(&w), w.app))),
                        None => Ok(None),
                    })
                })
                .await??;
                match found {
                    Some((true, name)) => Ok(json!({ "text": format!("{name} is in front; take screen_capture to see it") })),
                    Some((false, name)) => Ok(json!({ "text": format!("Windows did not let {name} come to the front (its button in the taskbar flashes); click its window or taskbar button instead") })),
                    None => {
                        // Not open: started the way Run (Win+R) starts it, by name.
                        let out = tokio::process::Command::new("cmd")
                            .args(["/C", "start", "", &app])
                            .creation_flags(crate::CREATE_NO_WINDOW)
                            .output()
                            .await?;
                        if !out.status.success() {
                            return Err(anyhow!("could not open {app}: {}", String::from_utf8_lossy(&out.stderr).trim()));
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
                        Ok(json!({ "text": format!("started {app}; take screen_capture to see it") }))
                    }
                }
            }
            "desktop_clipboard" => clipboard(a["text"].as_str()).await,
            other => Err(anyhow!("unknown desktop tool {other}")),
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod imp {
    use super::*;

    pub async fn call(tool: &str, _a: &Value) -> Result<Value> {
        let _ = shot();
        Err(anyhow!("{tool}: using the mouse and keyboard is offered on macOS and Windows only for now"))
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
        assert!(guarded(r"C:\Windows\ImmersiveControlPanel\SystemSettings.exe"));
        assert!(guarded(r"C:\Windows\System32\CredentialUIBroker.exe"));
        assert!(guarded(r"C:\Users\a\AppData\Local\C2 Cloud\c2ly-desktop.exe"));
        assert!(guarded(r"C:\Program Files\KeePassXC\KeePassXC.exe"));
        assert!(!guarded(r"C:\Windows\System32\notepad.exe"));
    }

    #[test]
    fn the_owner_is_asked_in_plain_words() {
        assert!(acts("desktop_click") && acts("desktop_clipboard") && !acts("desktop_apps") && !acts("desktop_read") && !acts("screen_capture"));
        assert_eq!(summary("desktop_click", &json!({ "x": 10.4, "y": 20, "double": true })), "double-click at 10, 20");
        assert_eq!(summary("desktop_key", &json!({ "keys": "cmd+v" })), "press cmd+v");
        assert_eq!(summary("desktop_clipboard", &json!({})), "read the clipboard");
    }

    fn el(role: &str, name: &str, x: f64) -> Element {
        Element { role: role.into(), name: name.into(), x, y: 10.0, w: 20.0, h: 10.0, enabled: true, ..Default::default() }
    }

    #[test]
    fn roles_are_said_plainly() {
        assert_eq!(plain_role("AXPopUpButton"), "pop up button");
        assert_eq!(plain_role("AXStaticText"), "text");
        assert_eq!(plain_role("ControlType.Edit"), "text field");
        assert_eq!(plain_role("ControlType.Hyperlink"), "link");
        assert_eq!(plain_role("ControlType.CheckBox"), "check box");
    }

    #[test]
    fn a_reading_numbers_what_can_be_used_and_leaves_containers_out() {
        let all = vec![el("group", "Toolbar", 0.0), el("button", "Save", 10.0), el("text field", "", 40.0), el("text", "", 60.0), el("button", "Cancel", 80.0)];
        let (shown, more) = pick(all.clone(), None);
        assert_eq!(shown.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Save", "", "Cancel"], "a nameless field stays, empty text goes");
        assert_eq!(more, 0);
        let (found, _) = pick(all, Some("cancel"));
        assert_eq!(found.len(), 1);
        let text = render("TextEdit", "Untitled", &shown, 0, false, None, |x, y| Some((x as i64, y as i64)));
        assert!(text.contains("[1] button \"Save\" at 20,15") && text.contains("[3] button \"Cancel\""), "{text}");
        let many: Vec<Element> = (0..250).map(|i| el("button", &format!("b{i}"), i as f64)).collect();
        let (shown, more) = pick(many, None);
        assert_eq!((shown.len(), more), (MAX_SHOWN, 50));
        assert!(render("A", "", &shown, more, true, None, |_, _| None).contains("50 more not shown"));
    }

    #[test]
    fn a_click_by_number_needs_the_control_still_there() {
        let save = el("button", "Save", 100.0);
        assert!(save.same_as(&el("button", "Save", 104.0)), "a few points off: the same");
        assert!(!save.same_as(&el("button", "Save", 140.0)), "moved: not the same");
        assert!(!save.same_as(&el("button", "Delete", 100.0)), "another control in its place");
        remember("TextEdit", 42, vec![save]);
        assert_eq!(summary("desktop_click", &json!({ "ref": 1 })), "click button \"Save\" in TextEdit");
        assert!(by_ref(2).is_err() && by_ref(1).is_ok());
    }

    #[test]
    fn password_fields_never_give_their_value() {
        let e = uia_element(r#"{"t":"ControlType.Edit","n":"Password","v":"hunter2","pw":true,"x":1,"y":2,"w":30,"h":10,"f":true,"e":true}"#).unwrap();
        assert_eq!((e.role.as_str(), e.value), ("secure text field", None));
        let e = uia_element(r#"{"t":"ControlType.Button","n":"OK","v":null,"pw":false,"x":1,"y":2,"w":30,"h":10,"f":false,"e":false}"#).unwrap();
        assert_eq!((e.role.as_str(), e.name.as_str(), e.enabled), ("button", "OK", false));
        assert!(uia_element(r#"{"cut":true}"#).is_none());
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

    /// Reads a window's controls (looks only), when this process may already read them:
    /// `C2LY_READ_APP=Finder cargo test -p c2ly-core desktop::live -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn reads_a_window() {
        #[link(name = "ApplicationServices", kind = "framework")]
        extern "C" {
            fn AXIsProcessTrustedWithOptions(options: *const std::ffi::c_void) -> bool;
        }
        if !unsafe { AXIsProcessTrustedWithOptions(std::ptr::null()) } {
            println!("skipped: this process may not read other apps (Accessibility)");
            return;
        }
        super::set_enabled(true);
        if let Some(pid) = std::env::var("C2LY_READ_PID").ok().and_then(|p| p.parse().ok()) {
            let t = std::time::Instant::now();
            let text = super::imp::read_pid(pid, std::env::var("C2LY_READ_FIND").ok().as_deref()).unwrap();
            println!("{text}\n({} ms)", t.elapsed().as_millis());
            return;
        }
        let app = std::env::var("C2LY_READ_APP").ok();
        let v = super::call("desktop_read", &serde_json::json!({ "app": app })).await.unwrap();
        println!("{}", v["text"].as_str().unwrap());
    }
}
