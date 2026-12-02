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
    if let Ok(contents) = std::fs::read_to_string(path) {
        if !contents.trim().is_empty() {
            return seed_to_key(&contents);
        }
    }
    let key = DeviceKey::generate();
    std::fs::write(path, b64().encode(key.to_seed())).context("write device key file")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(key)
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
}
