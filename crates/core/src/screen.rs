//! A picture of the device's screen for Claude (M13): taken with the system's own tool,
//! scaled down to at most 1600 px across and saved as JPEG so it stays small. macOS
//! asks the owner for Screen Recording permission the first time; without it the
//! picture shows only the wallpaper. Not offered on Linux.

use anyhow::{anyhow, Context, Result};
use base64::Engine;
use serde_json::{json, Value};
use std::path::PathBuf;

/// The longest side of the picture, in pixels.
const MAX_SIDE: u32 = 1600;
const JPEG_QUALITY: u32 = 70;

fn temp_file() -> PathBuf {
    std::env::temp_dir().join(format!("c2ly-screen-{}.jpg", std::process::id()))
}

/// Take the picture: `{ base64, media_type, width, height }`.
pub async fn capture() -> Result<Value> {
    let path = temp_file();
    let _ = tokio::fs::remove_file(&path).await;
    take(&path).await?;
    let bytes = tokio::fs::read(&path).await.context("reading the screen picture")?;
    let _ = tokio::fs::remove_file(&path).await;
    if bytes.is_empty() {
        return Err(anyhow!("the screen picture came out empty"));
    }
    let (w, h) = jpeg_size(&bytes).unwrap_or((0, 0));
    crate::desktop::note_shot(w, h);
    Ok(json!({
        "base64": base64::engine::general_purpose::STANDARD.encode(&bytes),
        "media_type": "image/jpeg",
        "width": w,
        "height": h,
    }))
}

#[cfg(target_os = "macos")]
async fn take(path: &std::path::Path) -> Result<()> {
    let out = tokio::process::Command::new("screencapture")
        .args(["-x", "-t", "jpg"])
        .arg(path)
        .output()
        .await
        .context("running screencapture")?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr).trim().to_string();
        // macOS answers this when the app may not record the screen.
        if why.contains("could not create image") {
            return Err(anyhow!(
                "macOS does not let C2 see the screen yet ({why}). Tell the user, in their language: open System Settings → \
                 Privacy & Security → Screen & System Audio Recording, switch on C2, then quit and reopen C2. Do not retry before that."
            ));
        }
        return Err(anyhow!("screencapture failed: {why}"));
    }
    // Scale down in place (sips keeps the aspect ratio; -Z sets the longest side).
    let _ = tokio::process::Command::new("sips")
        .args(["-Z", &MAX_SIDE.to_string(), "-s", "formatOptions", &JPEG_QUALITY.to_string()])
        .arg(path)
        .output()
        .await;
    Ok(())
}

#[cfg(target_os = "windows")]
async fn take(path: &std::path::Path) -> Result<()> {
    // The whole virtual screen (every monitor), at real pixels, scaled to MAX_SIDE. Per-monitor
    // DPI awareness (v2), as desktop.rs reads the screen: with the older system-wide one a
    // second monitor at another scale comes out the wrong size, and clicks miss on it.
    let script = format!(
        r#"Add-Type -AssemblyName System.Windows.Forms,System.Drawing
Add-Type -TypeDefinition 'using System; using System.Runtime.InteropServices; public class C2Dpi {{ [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c); [DllImport("user32.dll")] public static extern bool SetProcessDPIAware(); }}'
if (-not [C2Dpi]::SetProcessDpiAwarenessContext([IntPtr](-4))) {{ [C2Dpi]::SetProcessDPIAware() | Out-Null }}
$b = [System.Windows.Forms.SystemInformation]::VirtualScreen
$bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($b.Left, $b.Top, 0, 0, $bmp.Size)
$g.Dispose()
$scale = [Math]::Min(1.0, {max} / [Math]::Max($b.Width, $b.Height))
$w = [int]($b.Width * $scale); $h = [int]($b.Height * $scale)
$small = New-Object System.Drawing.Bitmap $bmp, $w, $h
$enc = [System.Drawing.Imaging.ImageCodecInfo]::GetImageEncoders() | Where-Object {{ $_.MimeType -eq 'image/jpeg' }}
$p = New-Object System.Drawing.Imaging.EncoderParameters 1
$p.Param[0] = New-Object System.Drawing.Imaging.EncoderParameter ([System.Drawing.Imaging.Encoder]::Quality), {q}L
$small.Save('{path}', $enc, $p)
$small.Dispose(); $bmp.Dispose()
"#,
        max = MAX_SIDE,
        q = JPEG_QUALITY,
        path = path.display().to_string().replace('\'', "''"),
    );
    // Passed encoded, so no quoting of the script is needed on the command line.
    let utf16: Vec<u8> = script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(&utf16);
    let out = tokio::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &encoded])
        // No console window: it would come up over what is to be seen, and be in the picture.
        .creation_flags(crate::CREATE_NO_WINDOW)
        .output()
        .await
        .context("running powershell")?;
    if !out.status.success() {
        return Err(anyhow!("screen capture failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
async fn take(_path: &std::path::Path) -> Result<()> {
    Err(anyhow!("screen capture is not offered on this device's system"))
}

/// The size in a JPEG's SOF marker, to tell Claude how big the picture is.
fn jpeg_size(b: &[u8]) -> Option<(u32, u32)> {
    let mut i = 2;
    while i + 9 < b.len() {
        if b[i] != 0xFF {
            return None;
        }
        let marker = b[i + 1];
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        if (0xC0..=0xCF).contains(&marker) && marker != 0xC4 && marker != 0xC8 && marker != 0xCC {
            let h = u16::from_be_bytes([b[i + 5], b[i + 6]]) as u32;
            let w = u16::from_be_bytes([b[i + 7], b[i + 8]]) as u32;
            return Some((w, h));
        }
        i += 2 + len;
    }
    None
}

#[cfg(test)]
mod tests {
    /// On Windows every console program the app starts says that it wants no window: one that does
    /// not puts a terminal over the screen, and into the picture Claude takes of it.
    #[test]
    fn no_console_program_opens_a_window_on_windows() {
        let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let (mut seen, mut bare) = (0, vec![]);
        for dir in [here.join("src"), here.join("../../apps/desktop/src-tauri/src")] {
            for f in std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|f| f.path()).filter(|f| f.extension().is_some_and(|x| x == "rs")) {
                let text = std::fs::read_to_string(&f).unwrap();
                let lines: Vec<&str> = text.lines().collect();
                for (n, line) in lines.iter().enumerate() {
                    let console = ["powershell", "cmd", "taskkill", "tasklist"].iter().any(|p| line.contains(&format!("Command::new(\"{p}\")")));
                    // (What only a test starts is seen by nobody.)
                    if !console || line.contains(".contains(") || lines[..n].iter().rev().take(60).any(|l| l.contains("#[test]") || l.contains("#[tokio::test]")) {
                        continue;
                    }
                    seen += 1;
                    let near = lines[n..(n + 25).min(lines.len())].join("\n");
                    if !line.contains("no_console(") && !near.contains("CREATE_NO_WINDOW") {
                        bare.push(format!("{}:{}", f.display(), n + 1));
                    }
                }
            }
        }
        assert!(bare.is_empty(), "these open a terminal window: {bare:?}");
        assert!(seen >= 10, "the places are still found ({seen})");
    }

    use super::*;

    #[test]
    fn reads_the_size_of_a_jpeg_header() {
        // SOI, APP0 (empty), SOF0 with 640x480.
        let mut b = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x02];
        b.extend([0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x01, 0xE0, 0x02, 0x80, 0x01, 0x00]);
        assert_eq!(jpeg_size(&b), Some((640, 480)));
    }
}

#[cfg(test)]
mod live {
    /// Takes a real picture of this computer's screen: `cargo test -p c2ly-core screen -- --ignored`.
    #[tokio::test]
    #[ignore]
    async fn captures_the_screen() {
        let v = super::capture().await.unwrap();
        println!("{}x{} {} chars", v["width"], v["height"], v["base64"].as_str().unwrap().len());
        assert!(v["base64"].as_str().unwrap().len() > 5000);
        assert!(v["width"].as_u64().unwrap() <= 1600 && v["height"].as_u64().unwrap() <= 1600);
    }
}
