//! `c2ly-client`, the command that opens Claude Code in the customer's own terminal: the
//! installers put it beside the app's program. Here is how it is typed on this computer.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tauri::Manager;

const NAME: &str = if cfg!(windows) { "c2ly-client.exe" } else { "c2ly-client" };

fn beside() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(c2ly_core::plain_path(exe.parent()?.join(NAME))).filter(|p| p.is_file())
}

/// Where an AppImage puts it: what is inside one has a new place at every start, and none
/// once the app is closed.
fn kept(app: &tauri::AppHandle) -> Option<PathBuf> {
    std::env::var_os("APPIMAGE").filter(|_| cfg!(target_os = "linux"))?;
    Some(app.path().app_data_dir().ok()?.join("bin").join(NAME))
}

/// Puts `from` at `to` unless it is there already. The old one may be running just then: it
/// is replaced, not written over. One at a time: the start of the app and the window both ask.
fn put(from: &Path, to: &Path) -> std::io::Result<()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let new = std::fs::read(from)?;
    if std::fs::read(to).is_ok_and(|old| old == new) {
        // (Its permissions, too: it is to be run.)
        return std::fs::set_permissions(to, std::fs::metadata(from)?.permissions());
    }
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = to.with_extension(format!("new{}", std::process::id()));
    let done = std::fs::copy(from, &tmp).and_then(|_| std::fs::rename(&tmp, to));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// `{ "cmd": how it is typed }`, `{ "move": true }` when the app has no lasting place yet, or
/// `{}` when this copy of the app has none; `{ "error": why }` when it could not be put in place.
fn answer(path: &Path) -> Value {
    // macOS runs an app opened where it was downloaded from a place of its own, for this once.
    if path.components().any(|c| c.as_os_str() == "AppTranslocation") {
        return json!({ "move": true });
    }
    // The .deb's: on every PATH.
    if path == Path::new("/usr/bin").join(NAME) {
        return json!({ "cmd": NAME });
    }
    json!({ "cmd": c2ly_core::typed(&path.to_string_lossy(), cfg!(windows)) })
}

#[tauri::command]
pub async fn client_command(app: tauri::AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(from) = beside() else { return Ok(json!({})) };
        match kept(&app) {
            Some(to) => put(&from, &to).map(|_| answer(&to)).or_else(|e| Ok(json!({ "error": e.to_string() }))),
            None => Ok(answer(&from)),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// After an update of an AppImage: a command put in place before becomes this version's.
pub fn refresh(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        if let (Some(from), Some(to)) = (beside(), kept(&app)) {
            if to.is_file() {
                let _ = put(&from, &to);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_is_given_as_it_is_typed_here() {
        assert_eq!(answer(Path::new("/private/var/folders/x/AppTranslocation/1/d/C2 Cloud.app/Contents/MacOS/c2ly-client")), json!({ "move": true }));
        if cfg!(not(windows)) {
            assert_eq!(answer(Path::new("/usr/bin/c2ly-client")), json!({ "cmd": "c2ly-client" }));
            assert_eq!(answer(Path::new("/Applications/C2 Cloud.app/Contents/MacOS/c2ly-client")), json!({ "cmd": "'/Applications/C2 Cloud.app/Contents/MacOS/c2ly-client'" }));
        }
    }

    #[test]
    fn those_who_ask_at_the_same_time_all_get_it() {
        let dir = std::env::temp_dir().join(format!("c2ly-puts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to) = (dir.join("from"), dir.join("bin").join(NAME));
        for round in 0..20u8 {
            std::fs::write(&from, vec![round; 1 << 20]).unwrap();
            let gate = std::sync::Barrier::new(4);
            std::thread::scope(|s| {
                for _ in 0..4 {
                    s.spawn(|| {
                        gate.wait();
                        put(&from, &to).unwrap();
                        assert!(std::fs::read(&to).unwrap() == vec![round; 1 << 20]);
                    });
                }
            });
            assert_eq!(std::fs::read_dir(to.parent().unwrap()).unwrap().count(), 1);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_kept_command_is_replaced_by_the_new_one_and_left_when_it_is_the_same() {
        let dir = std::env::temp_dir().join(format!("c2ly-put-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to) = (dir.join("from"), dir.join("bin").join(NAME));
        std::fs::write(&from, "one").unwrap();
        put(&from, &to).unwrap();
        let at = std::fs::metadata(&to).unwrap().modified().unwrap();
        put(&from, &to).unwrap();
        assert_eq!(std::fs::metadata(&to).unwrap().modified().unwrap(), at, "the same: not touched");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            std::fs::set_permissions(&from, std::fs::Permissions::from_mode(0o755)).unwrap();
            put(&from, &to).unwrap();
            assert_eq!(mode(&to), 0o755, "the same, and it can be run again");
        }
        std::fs::write(&from, "two").unwrap();
        put(&from, &to).unwrap();
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "two");
        assert_eq!(std::fs::read_dir(to.parent().unwrap()).unwrap().count(), 1, "nothing left beside it");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
