//! The VS Code extension the app carries (build.rs packs apps/vscode with this app's UI
//! into a .vsix): installed on request into VS Code, Cursor or Windsurf through the
//! editor's own command line, and brought up to date when the app starts after an update,
//! so the extension's copy of the UI never drifts from the app's.

use serde_json::{json, Value};
use std::path::PathBuf;

const VSIX: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/c2ly-vscode.vsix"));
/// `<publisher>.<name>-<version>`: the folder name the editors give the installed extension.
const ID: &str = include_str!(concat!(env!("OUT_DIR"), "/c2ly-vscode.id"));

/// (key, name, folder in the home directory holding the editor's extensions)
const EDITORS: [(&str, &str, &str); 3] = [("vscode", "VS Code", ".vscode"), ("cursor", "Cursor", ".cursor"), ("windsurf", "Windsurf", ".windsurf")];

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// The editor's command-line tool, where its installer puts it (an app started from the
/// Dock or Start menu does not have the shell's PATH).
fn cli(key: &str) -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "macos")]
    {
        let (app, bin) = match key {
            "vscode" => ("Visual Studio Code", "code"),
            "cursor" => ("Cursor", "cursor"),
            _ => ("Windsurf", "windsurf"),
        };
        let inner = format!("{app}.app/Contents/Resources/app/bin/{bin}");
        c.push(PathBuf::from("/Applications").join(&inner));
        if let Some(h) = home() {
            c.push(h.join("Applications").join(&inner));
        }
        c.push(PathBuf::from("/opt/homebrew/bin").join(bin));
        c.push(PathBuf::from("/usr/local/bin").join(bin));
    }
    #[cfg(windows)]
    {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        let pf = std::env::var_os("ProgramFiles").map(PathBuf::from);
        match key {
            "vscode" => {
                c.extend(local.iter().map(|l| l.join(r"Programs\Microsoft VS Code\bin\code.cmd")));
                c.extend(pf.iter().map(|p| p.join(r"Microsoft VS Code\bin\code.cmd")));
            }
            "cursor" => c.extend(local.iter().map(|l| l.join(r"Programs\cursor\resources\app\bin\cursor.cmd"))),
            _ => c.extend(local.iter().map(|l| l.join(r"Programs\Windsurf\bin\windsurf.cmd"))),
        }
    }
    #[cfg(target_os = "linux")]
    {
        let bin = match key {
            "vscode" => "code",
            "cursor" => "cursor",
            _ => "windsurf",
        };
        for d in ["/usr/bin", "/usr/local/bin", "/snap/bin", "/usr/share/code/bin"] {
            c.push(PathBuf::from(d).join(bin));
        }
        if let Some(h) = home() {
            c.push(h.join(".local/bin").join(bin));
        }
    }
    c.into_iter().find(|p| p.is_file())
}

/// The versions of the extension in this editor's extensions folder (an old one may linger
/// there for a while after an update).
fn installed(dir: &str) -> Vec<String> {
    let Some(ext) = home().map(|h| h.join(dir).join("extensions")) else { return Vec::new() };
    let Some(prefix) = ID.rsplit_once('-').map(|(id, _)| format!("{id}-")) else { return Vec::new() };
    let Ok(rd) = std::fs::read_dir(ext) else { return Vec::new() };
    rd.flatten().filter_map(|e| e.file_name().to_str()?.strip_prefix(&prefix).map(str::to_string)).collect()
}

fn version() -> &'static str {
    ID.rsplit_once('-').map(|(_, v)| v).unwrap_or("")
}

fn install_with(cli: &PathBuf) -> Result<(), String> {
    let f = std::env::temp_dir().join(format!("{ID}.vsix"));
    std::fs::write(&f, VSIX).map_err(|e| e.to_string())?;
    let mut cmd = std::process::Command::new(cli);
    cmd.arg("--install-extension").arg(&f).arg("--force");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(c2ly_core::CREATE_NO_WINDOW);
    }
    let out = cmd.output().map_err(|e| e.to_string());
    let _ = std::fs::remove_file(&f);
    let out = out?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if err.is_empty() { String::from_utf8_lossy(&out.stdout).trim().to_string() } else { err })
    }
}

/// The editors on this computer: whether each is found, and the extension version in it.
#[tauri::command]
pub fn vscode_editors() -> Value {
    let list: Vec<Value> = EDITORS
        .iter()
        .map(|(key, name, dir)| {
            let have = installed(dir);
            json!({ "key": key, "name": name, "found": cli(key).is_some(), "installed": !have.is_empty(), "current": have.iter().any(|v| v == version()) })
        })
        .collect();
    json!({ "version": version(), "editors": list })
}

/// Install (or update) the extension in one editor.
#[tauri::command]
pub async fn vscode_install(editor: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(cli) = cli(&editor) else { return Err("not found".to_string()) };
        install_with(&cli)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// After an app update: the editors that have an older copy of the extension get this one.
pub fn refresh() {
    std::thread::spawn(|| {
        for (key, _, dir) in EDITORS {
            let have = installed(dir);
            if !have.is_empty() && !have.iter().any(|v| v == version()) {
                if let Some(cli) = cli(key) {
                    let _ = install_with(&cli);
                }
            }
        }
    });
}
