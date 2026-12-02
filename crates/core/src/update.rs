//! Signed update notices (M7.8).
//!
//! Lesson carried over: updates are **signed and verified** before anything happens. A
//! release is described by a JSON manifest (version, protocol, one artifact per platform
//! with its SHA-256) signed with a dedicated Ed25519 *release* key — not a device key, and
//! never on the server. The server only relays the manifest and its detached signature.
//! The client verifies the signature against the public key compiled into it
//! (`C2LY_RELEASE_PUBKEY` at build time); a notice that fails, or a build with no key,
//! is ignored. A verified, newer release can be applied (M11): [`download_verified`]
//! fetches this platform's artifact over HTTPS and checks its hash against the signed
//! manifest, and [`install_and_restart`] replaces this app with it (the app then exits
//! and starts again). The public key ships in `release.pub`; the private key never
//! leaves the release machine.

use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use c2ly_protocol::crypto::{self, DeviceKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;
use std::sync::Mutex;

/// The release public key (base64 Ed25519) this build trusts: `C2LY_RELEASE_PUBKEY` at
/// build time, else the one in `release.pub`.
pub fn release_pubkey() -> Option<&'static str> {
    option_env!("C2LY_RELEASE_PUBKEY").or(Some(include_str!("../release.pub").trim())).filter(|k| !k.is_empty())
}

/// This build's version, compared against a manifest's.
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: String,
    /// The `PROTOCOL_VERSION` the release speaks; client and server ship together.
    pub protocol: u16,
    #[serde(default)]
    pub notes: Option<String>,
    pub artifacts: Vec<Artifact>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Artifact {
    /// `<os>-<arch>` as Rust names them, e.g. `macos-aarch64`, `windows-x86_64`.
    pub platform: String,
    pub url: String,
    /// Lowercase hex SHA-256 of the file at `url`.
    pub sha256: String,
}

impl Manifest {
    /// The artifact for the platform this build runs on.
    pub fn for_this_platform(&self) -> Option<&Artifact> {
        let me = platform();
        self.artifacts.iter().find(|a| a.platform == me)
    }
}

pub fn platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// Check `signature` over the exact manifest bytes, then parse it.
pub fn verify(manifest: &str, signature: &str, public_b64: &str) -> Result<Manifest> {
    if !crypto::verify_b64(public_b64, manifest.as_bytes(), signature.trim()) {
        bail!("release signature does not verify");
    }
    serde_json::from_str(manifest).context("parsing release manifest")
}

/// Parse a manifest without checking a signature (release tooling, before signing).
pub fn verify_shape(manifest: &str) -> Result<Manifest> {
    serde_json::from_str(manifest).context("parsing release manifest")
}

/// Whether dotted version `a` is newer than `b` (numeric parts; missing parts are 0).
pub fn is_newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> {
        v.trim_start_matches('v').split('.').map(|p| p.parse().unwrap_or(0)).collect()
    };
    let (a, b) = (parts(a), parts(b));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    false
}

// The last notice that verified, so a later download can be checked against it.
static VERIFIED: Mutex<Option<Manifest>> = Mutex::new(None);

/// Handle a relayed notice: returns the manifest when it verifies against this build's
/// key and is newer than this build, and remembers it for [`check_download`].
pub fn accept_notice(manifest: &str, signature: &str) -> Result<Option<Manifest>> {
    let key = release_pubkey().ok_or_else(|| anyhow!("this build has no release key; notice ignored"))?;
    let m = verify(manifest, signature, key)?;
    if !is_newer(&m.version, CURRENT_VERSION) {
        return Ok(None);
    }
    *VERIFIED.lock().unwrap_or_else(|e| e.into_inner()) = Some(m.clone());
    Ok(Some(m))
}

/// Fetch this platform's artifact of the last verified notice and check its hash.
pub async fn download_verified() -> Result<std::path::PathBuf> {
    let m = VERIFIED.lock().unwrap_or_else(|e| e.into_inner()).clone().ok_or_else(|| anyhow!("no verified update"))?;
    let a = m.for_this_platform().cloned().ok_or_else(|| anyhow!("the release has no build for {}", platform()))?;
    if !a.url.starts_with("https://") {
        bail!("updates are only fetched over HTTPS");
    }
    let dir = std::env::temp_dir().join(format!("c2-update-{}", m.version));
    std::fs::create_dir_all(&dir)?;
    let name = a.url.rsplit('/').next().filter(|n| !n.is_empty() && !n.contains("..")).unwrap_or("update.bin");
    let path = dir.join(name);
    let bytes = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(600))
        .build()?
        .get(&a.url)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    std::fs::write(&path, &bytes)?;
    check_against(&path, &m)?;
    Ok(path)
}

/// Replace this app with the verified artifact at `path` and start it again once this
/// process has exited (the caller exits right after). macOS: a zip of the `.app`, put
/// in place of the running bundle. Windows: the installer, run silently.
pub fn install_and_restart(path: &Path) -> Result<()> {
    let exe = std::env::current_exe()?;
    #[cfg(target_os = "macos")]
    {
        let bundle = exe
            .ancestors()
            .find(|p| p.extension().is_some_and(|e| e == "app"))
            .ok_or_else(|| anyhow!("this app is not running from a bundle"))?
            .to_path_buf();
        let out = path.with_extension("unzipped");
        let _ = std::fs::remove_dir_all(&out);
        let ok = std::process::Command::new("ditto").arg("-x").arg("-k").arg(path).arg(&out).status()?.success();
        if !ok {
            bail!("could not unpack the update");
        }
        let new = std::fs::read_dir(&out)?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|e| e == "app"))
            .ok_or_else(|| anyhow!("the update holds no app"))?;
        let q = |p: &Path| format!("'{}'", p.display().to_string().replace('\'', "'\\''"));
        let script = format!(
            "sleep 2; rm -rf {old}.old; mv {old} {old}.old && mv {new} {old} && rm -rf {old}.old; open {old}",
            old = q(&bundle),
            new = q(&new)
        );
        std::process::Command::new("sh").args(["-c", &script]).spawn()?;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let line = format!(
            "ping -n 3 127.0.0.1 >nul & \"{}\" /S & start \"\" \"{}\"",
            path.display(),
            exe.display()
        );
        std::process::Command::new("cmd")
            .raw_arg(format!("/S /C \"{line}\""))
            .creation_flags(crate::CREATE_NO_WINDOW | 0x0000_0008) // no window, detached
            .spawn()?;
    }
    // Linux: an AppImage (its path in $APPIMAGE) is replaced by the new one, made
    // executable, and started again. Installed any other way (the .deb), by hand.
    #[cfg(target_os = "linux")]
    {
        let _ = exe;
        let Some(image) = std::env::var_os("APPIMAGE").map(std::path::PathBuf::from) else {
            bail!("this copy was not started as an AppImage; download the new version from the download page and install it");
        };
        let q = |p: &Path| format!("'{}'", p.display().to_string().replace('\'', "'\\''"));
        let script = format!(
            "sleep 2; cp {new} {img}.new && chmod +x {img}.new && mv {img}.new {img} && setsid {img} >/dev/null 2>&1 &",
            new = q(path),
            img = q(&image)
        );
        std::process::Command::new("sh").args(["-c", &script]).spawn()?;
    }
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    {
        let _ = (path, exe);
        bail!("updates are installed by hand on this platform");
    }
    #[allow(unreachable_code)]
    Ok(())
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect())
}

/// Confirm a downloaded file is this platform's artifact from the last verified notice.
pub fn check_download(path: &Path) -> Result<Manifest> {
    let m = VERIFIED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .ok_or_else(|| anyhow!("no verified update notice yet"))?;
    check_against(path, &m)?;
    Ok(m)
}

fn check_against(path: &Path, m: &Manifest) -> Result<()> {
    let art = m
        .for_this_platform()
        .ok_or_else(|| anyhow!("release {} has no build for {}", m.version, platform()))?;
    let got = sha256_file(path)?;
    if !got.eq_ignore_ascii_case(art.sha256.trim()) {
        bail!("SHA-256 mismatch: file is {got}, the signed manifest says {}", art.sha256);
    }
    Ok(())
}

// ---- release tooling (run offline by whoever holds the release key) ----

fn b64() -> base64::engine::general_purpose::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

/// A new release key: (private seed, base64) and its public key (base64).
pub fn keygen() -> (String, String) {
    let k = DeviceKey::generate();
    (b64().encode(k.to_seed()), k.public_b64())
}

/// Sign manifest bytes with a base64 release seed; returns the base64 signature.
pub fn sign(seed_b64: &str, manifest: &[u8]) -> Result<String> {
    let seed: [u8; 32] = b64()
        .decode(seed_b64.trim())?
        .as_slice()
        .try_into()
        .map_err(|_| anyhow!("release key must be a 32-byte seed"))?;
    Ok(DeviceKey::from_seed(&seed).sign_b64(manifest))
}

pub fn public_of(seed_b64: &str) -> Result<String> {
    let seed: [u8; 32] = b64()
        .decode(seed_b64.trim())?
        .as_slice()
        .try_into()
        .map_err(|_| anyhow!("release key must be a 32-byte seed"))?;
    Ok(DeviceKey::from_seed(&seed).public_b64())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(version: &str, sha: &str) -> String {
        serde_json::to_string(&Manifest {
            version: version.into(),
            protocol: 2,
            notes: Some("test".into()),
            artifacts: vec![Artifact { platform: platform(), url: "https://x/y".into(), sha256: sha.into() }],
        })
        .unwrap()
    }

    #[test]
    fn signature_must_match_key_and_bytes() {
        let (seed, public) = keygen();
        let m = manifest("9.9.9", "00");
        let sig = sign(&seed, m.as_bytes()).unwrap();
        assert_eq!(verify(&m, &sig, &public).unwrap().version, "9.9.9");
        assert_eq!(public_of(&seed).unwrap(), public);

        let tampered = m.replace("9.9.9", "9.9.8");
        assert!(verify(&tampered, &sig, &public).is_err());
        let (_, other) = keygen();
        assert!(verify(&m, &sig, &other).is_err());
        assert!(verify(&m, "not base64", &public).is_err());
    }

    #[test]
    fn versions_compare_numerically() {
        assert!(is_newer("0.0.10", "0.0.9"));
        assert!(is_newer("v1.0", "0.9.9"));
        assert!(!is_newer("0.0.1", "0.0.1"));
        assert!(!is_newer("0.0.1", "0.0.1.0"));
        assert!(!is_newer("0.0.1", "0.1"));
    }

    #[test]
    fn download_hash_is_checked_against_this_platform() {
        let dir = std::env::temp_dir().join(format!("c2ly-upd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("pkg.bin");
        std::fs::write(&file, b"release bytes").unwrap();
        let sha = sha256_file(&file).unwrap();

        let good: Manifest = serde_json::from_str(&manifest("1.0.0", &sha.to_uppercase())).unwrap();
        assert!(check_against(&file, &good).is_ok());
        let bad: Manifest = serde_json::from_str(&manifest("1.0.0", "deadbeef")).unwrap();
        assert!(check_against(&file, &bad).unwrap_err().to_string().contains("mismatch"));
        let mut elsewhere = good.clone();
        elsewhere.artifacts[0].platform = "plan9-mips".into();
        assert!(check_against(&file, &elsewhere).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
