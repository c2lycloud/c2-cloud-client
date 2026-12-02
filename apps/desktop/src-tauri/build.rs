use std::path::{Path, PathBuf};

fn main() {
    vsix();
    tauri_build::build()
}

/// The VS Code extension (apps/vscode) packed as a .vsix into OUT_DIR, with this app's
/// version and this app's UI inside: the app carries it and installs it into VS Code,
/// Cursor or Windsurf on request (src/vscode.rs). Node and vsce are not needed: a .vsix is
/// a zip with the extension under `extension/` and two small manifest files.
fn vsix() {
    let here = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let ext = here.join("../../vscode");
    let ui = here.join("../ui");
    println!("cargo:rerun-if-changed={}", ext.display());
    println!("cargo:rerun-if-changed={}", ui.display());
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();

    let mut pkg: serde_json::Value = serde_json::from_slice(&std::fs::read(ext.join("package.json")).unwrap()).unwrap();
    pkg["version"] = version.clone().into();
    let mut files: Vec<(String, Vec<u8>)> = vec![("extension/package.json".into(), serde_json::to_vec_pretty(&pkg).unwrap())];
    for f in ["extension.js", "README.md", "media/icon.svg", "media/vsshim.js"] {
        files.push((format!("extension/{f}"), std::fs::read(ext.join(f)).unwrap()));
    }
    // The same files scripts/sync-ui.sh copies: the window's UI, without the test stubs.
    let mut add_dir = |dir: &Path, to: &str| {
        let mut names: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
        names.sort();
        for p in names {
            let n = p.file_name().unwrap().to_string_lossy().to_string();
            let ok = [".html", ".js", ".css", ".txt"].iter().any(|s| n.ends_with(s)) && n != "stub.js" && n != "demo.js";
            if ok {
                files.push((format!("{to}/{n}"), std::fs::read(&p).unwrap()));
            }
        }
    };
    add_dir(&ui, "extension/media/ui");
    add_dir(&ui.join("vendor"), "extension/media/ui/vendor");

    let id = format!("{}.{}", pkg["publisher"].as_str().unwrap(), pkg["name"].as_str().unwrap());
    let manifest = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<PackageManifest Version="2.0.0" xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011">
  <Metadata>
    <Identity Language="en-US" Id="{name}" Version="{version}" Publisher="{publisher}" />
    <DisplayName>{display}</DisplayName>
    <Description xml:space="preserve">{display}</Description>
    <Categories>AI</Categories>
    <Properties><Property Id="Microsoft.VisualStudio.Code.Engine" Value="{engine}" /></Properties>
  </Metadata>
  <Installation><InstallationTarget Id="Microsoft.VisualStudio.Code" /></Installation>
  <Dependencies />
  <Assets><Asset Type="Microsoft.VisualStudio.Code.Manifest" Path="extension/package.json" Addressable="true" /></Assets>
</PackageManifest>
"#,
        name = pkg["name"].as_str().unwrap(),
        publisher = pkg["publisher"].as_str().unwrap(),
        display = pkg["displayName"].as_str().unwrap(),
        engine = pkg["engines"]["vscode"].as_str().unwrap(),
    );
    files.insert(0, ("extension.vsixmanifest".into(), manifest.into_bytes()));
    let types = r#"<?xml version="1.0" encoding="utf-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension=".json" ContentType="application/json" /><Default Extension=".js" ContentType="application/javascript" /><Default Extension=".md" ContentType="text/markdown" /><Default Extension=".svg" ContentType="image/svg+xml" /><Default Extension=".html" ContentType="text/html" /><Default Extension=".css" ContentType="text/css" /><Default Extension=".txt" ContentType="text/plain" /><Default Extension=".vsixmanifest" ContentType="text/xml" /></Types>
"#;
    files.insert(0, ("[Content_Types].xml".into(), types.as_bytes().to_vec()));

    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out.join("c2ly-vscode.vsix"), zip_stored(&files)).unwrap();
    std::fs::write(out.join("c2ly-vscode.id"), format!("{id}-{version}")).unwrap();
}

/// A zip archive whose entries are stored (not compressed): local headers, the data, then
/// the central directory.
fn zip_stored(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let crc = crc32(data);
        let offset = out.len() as u32;
        let (n, len) = (name.as_bytes(), data.len() as u32);
        // local file header
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0]); // version, flags, stored, time 00:00, date 1980-01-01
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(n.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(n);
        out.extend_from_slice(data);
        // central directory entry
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0x21, 0]);
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&len.to_le_bytes());
        central.extend_from_slice(&(n.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0; 8]); // extra, comment, disk, internal attributes
        central.extend_from_slice(&0u32.to_le_bytes()); // external attributes
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(n);
    }
    let (at, size) = (out.len() as u32, central.len() as u32);
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&at.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}
