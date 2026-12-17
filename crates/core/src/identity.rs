//! Device identity storage (M4).
//!
//! The device's Ed25519 private seed is kept in the OS keychain (passkey-style: it
//! never leaves the machine and is not a password the user types). For headless runs
//! and tests, `C2LY_KEY_FILE` selects a plain-file backend instead so nothing prompts
//! for keychain access. Either way the caller gets a [`DeviceKey`]; the server only
//! ever sees the public half.

use anyhow::{anyhow, Context, Result};
use base64::Engine;
use c2ly_protocol::crypto::DeviceKey;

const SERVICE: &str = "com.c2ly.cloud";
const ACCOUNT: &str = "device-key";

fn b64() -> base64::engine::general_purpose::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

fn seed_to_key(encoded: &str) -> Result<DeviceKey> {
    let bytes = b64().decode(encoded.trim()).context("decode stored device seed")?;
    let seed: [u8; 32] = bytes
        .as_slice()
        .try_into()
        .map_err(|_| anyhow!("stored device seed is not 32 bytes"))?;
    Ok(DeviceKey::from_seed(&seed))
}

/// Which of this computer's identities connects: "" for the original one, else a
/// name the app gives a connection. One computer can so be several devices, each its
/// own employee's (an invite registers a fresh identity).
static PROFILE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

pub fn set_profile(name: &str) {
    *PROFILE.lock().unwrap_or_else(|e| e.into_inner()) = name.to_string();
}

/// The keychain account (or key-file suffix) of an identity.
fn account(profile: &str) -> String {
    let clean: String = profile.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(64).collect();
    if clean.is_empty() { ACCOUNT.to_string() } else { format!("{ACCOUNT}-{clean}") }
}

/// Load the device key, creating and persisting one on first use.
pub fn load_or_create() -> Result<DeviceKey> {
    let profile = PROFILE.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match std::env::var("C2LY_KEY_FILE") {
        Ok(path) if !path.is_empty() => {
            let path = if profile.is_empty() { path } else { format!("{path}.{}", account(&profile)) };
            load_or_create_file(&path)
        }
        _ => load_or_create_keychain(&account(&profile)),
    }
}

fn load_or_create_file(path: &str) -> Result<DeviceKey> {
    let p = std::path::Path::new(path);
    match std::fs::symlink_metadata(p) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                anyhow::bail!("refusing to use symlink as device key file: {path}");
            }
            if !meta.file_type().is_file() {
                anyhow::bail!("device key path is not a regular file: {path}");
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = meta.permissions().mode() & 0o777;
                if mode != 0o600 {
                    anyhow::bail!(
                        "device key file {path} has permissions {mode:04o}; must be 0600 (run: chmod 600 {path})"
                    );
                }
            }
            let contents = std::fs::read_to_string(p).context("read device key file")?;
            if !contents.trim().is_empty() {
                return seed_to_key(&contents);
            }
            let key = DeviceKey::generate();
            std::fs::write(p, b64().encode(key.to_seed())).context("write device key file")?;
            Ok(key)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent).context("create parent directory for device key file")?;
            }
            let key = DeviceKey::generate();
            let encoded = b64().encode(key.to_seed());
            #[cfg(unix)]
            {
                use std::io::Write;
                use std::os::unix::fs::OpenOptionsExt;
                let mut f = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(p)
                    .context("create device key file")?;
                f.write_all(encoded.as_bytes()).context("write device key file")?;
                f.sync_all().context("sync device key file")?;
            }
            #[cfg(not(unix))]
            {
                std::fs::write(p, encoded).context("write device key file")?;
            }
            Ok(key)
        }
        Err(e) => Err(e).context("stat device key file"),
    }
}

fn load_or_create_keychain(account: &str) -> Result<DeviceKey> {
    let entry = keyring::Entry::new(SERVICE, account).context("open OS keychain entry")?;
    match entry.get_password() {
        Ok(seed) => seed_to_key(&seed),
        Err(keyring::Error::NoEntry) => {
            let key = DeviceKey::generate();
            entry
                .set_password(&b64().encode(key.to_seed()))
                .context("store device key in OS keychain")?;
            Ok(key)
        }
        Err(e) => Err(e).context("read device key from OS keychain"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_profile_is_its_own_identity() {
        let dir = std::env::temp_dir().join(format!("c2ly-id-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let base = dir.join("key").to_string_lossy().to_string();
        let a = load_or_create_file(&base).unwrap();
        let b = load_or_create_file(&format!("{base}.{}", account("p17"))).unwrap();
        assert_ne!(a.device_id(), b.device_id());
        assert_eq!(load_or_create_file(&base).unwrap().device_id(), a.device_id());
        assert_eq!(account(""), "device-key");
        assert_eq!(account("p1/../x"), "device-key-p1x");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn key_file_rejects_loose_permissions_and_symlinks() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("c2ly-id-perm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let key_path = dir.join("companion.key");
        let key_str = key_path.to_string_lossy().to_string();
        let created = load_or_create_file(&key_str).unwrap();
        let mode = std::fs::symlink_metadata(&key_path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "newly created key file must be 0600");
        assert_eq!(load_or_create_file(&key_str).unwrap().device_id(), created.device_id());

        // Loosen permissions -> must refuse to start.
        std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o644)).unwrap();
        let err = match load_or_create_file(&key_str) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("expected 0644 refusal"),
        };
        assert!(err.contains("0600"), "expected 0600 refusal, got: {err}");

        // Restore 0600 -> works again.
        std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(load_or_create_file(&key_str).unwrap().device_id(), created.device_id());

        // Symlink -> must refuse.
        let link_path = dir.join("link.key");
        std::os::unix::fs::symlink(&key_path, &link_path).unwrap();
        let sym_err = match load_or_create_file(&link_path.to_string_lossy()) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("expected symlink refusal"),
        };
        assert!(sym_err.contains("symlink"), "expected symlink refusal, got: {sym_err}");

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
