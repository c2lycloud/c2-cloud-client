//! OS-level confinement for the agent's `exec` (M4).
//!
//! The device host already refuses path escapes for its own fs tools, but `exec` runs
//! arbitrary programs, so it gets a real OS sandbox: the command may read the system
//! (so normal tools work) but may **not write** anywhere outside the device root. On
//! macOS this uses Seatbelt (`sandbox-exec`); on Linux, `bwrap` (bubblewrap) if present.
//! Where neither is available — or `C2LY_SANDBOX=off` — the command runs unconfined and
//! [`Plan::sandboxed`] is `false`, so the caller can surface that to the operator.
//!
//! M7.9 tightens it: `C2LY_SANDBOX_NET=off` also cuts the command off the network
//! (Seatbelt `deny network*`, bwrap `--unshare-net`); the child never inherits secrets
//! from the client's environment ([`scrub_env`]); and the caller bounds its run time
//! ([`exec_timeout`]). It is still not full isolation (reads and processes are open).

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// How long one `exec` may run before it is killed: `C2LY_EXEC_TIMEOUT` seconds,
/// default 120.
pub fn exec_timeout() -> Duration {
    let secs = std::env::var("C2LY_EXEC_TIMEOUT").ok().and_then(|v| v.parse().ok()).unwrap_or(120);
    Duration::from_secs(secs.max(1))
}

/// The administrator's switch for this device, pushed by the server (on by default).
static SERVER_NET: AtomicBool = AtomicBool::new(true);
/// The device owner's own switch (the desktop toggle); starts from `C2LY_SANDBOX_NET`.
static LOCAL_NET: AtomicBool = AtomicBool::new(true);
static LOCAL_INIT: std::sync::Once = std::sync::Once::new();

fn local_init() {
    LOCAL_INIT.call_once(|| {
        if std::env::var("C2LY_SANDBOX_NET").as_deref() == Ok("off") {
            LOCAL_NET.store(false, Ordering::SeqCst);
        }
    });
}

/// Set by the server's policy frame: whether the administrator lets commands go online.
pub fn set_server_network(allowed: bool) {
    SERVER_NET.store(allowed, Ordering::SeqCst);
}

/// Set by the device owner: whether they let commands go online.
pub fn set_local_network(allowed: bool) {
    local_init();
    LOCAL_NET.store(allowed, Ordering::SeqCst);
}

/// Whether commands may use the network: both the administrator and the device owner
/// must allow it. When it is off and no sandbox can enforce that, `exec` is refused.
pub fn network_allowed() -> bool {
    local_init();
    SERVER_NET.load(Ordering::SeqCst) && LOCAL_NET.load(Ordering::SeqCst)
}

/// Environment variables a command must not see: the client's own settings and
/// anything that looks like a credential.
pub fn is_secret_var(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    n.starts_with("C2LY_")
        || ["KEY", "TOKEN", "SECRET", "PASSWORD", "PASSWD", "CREDENTIAL"].iter().any(|w| n.contains(w))
}

/// Remove secret-looking variables from a command about to be spawned.
pub fn scrub_env(cmd: &mut tokio::process::Command) {
    for (name, _) in std::env::vars_os() {
        if is_secret_var(&name.to_string_lossy()) {
            cmd.env_remove(&name);
        }
    }
}

/// How to actually spawn a requested command.
pub struct Plan {
    pub program: String,
    pub args: Vec<String>,
    pub sandboxed: bool,
}

fn plain(cmd: &str, args: &[String]) -> Plan {
    Plan { program: cmd.to_string(), args: args.to_vec(), sandboxed: false }
}

/// Wrap `cmd args` so writes are confined to `root`. Falls back to running unconfined
/// (with `sandboxed: false`) when no sandbox tool is available or it is disabled.
pub fn wrap(root: &Path, cmd: &str, args: &[String]) -> Plan {
    if std::env::var("C2LY_SANDBOX").as_deref() == Ok("off") {
        return plain(cmd, args);
    }

    #[cfg(target_os = "macos")]
    {
        const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";
        if Path::new(SANDBOX_EXEC).exists() {
            let profile = seatbelt_profile(root, network_allowed());
            let mut a = vec!["-p".to_string(), profile, cmd.to_string()];
            a.extend_from_slice(args);
            return Plan { program: SANDBOX_EXEC.to_string(), args: a, sandboxed: true };
        }
    }

    #[cfg(target_os = "linux")]
    {
        if let Some(bwrap) = find_in_path("bwrap") {
            let mut a = bwrap_args(root, crate::keystore::folder().filter(|d| d.is_dir()).as_deref(), network_allowed());
            a.push(cmd.to_string());
            a.extend_from_slice(args);
            return Plan { program: bwrap, args: a, sandboxed: true };
        }
    }

    plain(cmd, args)
}

/// All of the disk to read, only `root` to write; of the folder with this computer's keys
/// (a file on Linux, see keystore.rs) nothing is to be seen. Later mounts win.
#[cfg(any(target_os = "linux", test))]
fn bwrap_args(root: &Path, keys: Option<&Path>, network: bool) -> Vec<String> {
    let r = root.to_string_lossy();
    let mut a = vec!["--ro-bind", "/", "/", "--dev", "/dev", "--bind", &r, &r];
    let k = keys.map(|k| k.to_string_lossy());
    if let Some(k) = &k {
        a.extend(["--tmpfs", k]);
    }
    a.extend(["--chdir", &r]);
    if !network {
        a.push("--unshare-net");
    }
    a.into_iter().map(str::to_string).collect()
}

/// Seatbelt policy: allow everything, then deny all writes, then re-allow writes under
/// the device root and `/dev`; without network, deny it too. Later rules win.
#[cfg(target_os = "macos")]
fn seatbelt_profile(root: &Path, network: bool) -> String {
    let r = root.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
    let net = if network { "" } else { "(deny network*)\n" };
    format!(
        "(version 1)\n\
         (allow default)\n\
         (deny file-write*)\n\
         (allow file-write* (subpath \"{r}\"))\n\
         (allow file-write* (subpath \"/dev\"))\n\
         {net}"
    )
}

#[cfg(target_os = "linux")]
fn find_in_path(name: &str) -> Option<String> {
    std::env::var("PATH").ok()?.split(':').find_map(|dir| {
        let p = std::path::Path::new(dir).join(name);
        p.exists().then(|| p.to_string_lossy().to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_of_this_computer_are_covered_also_inside_the_root() {
        let a = bwrap_args(Path::new("/home/a"), Some(Path::new("/home/a/.local/share/x/keys")), false).join(" ");
        assert_eq!(a, "--ro-bind / / --dev /dev --bind /home/a /home/a --tmpfs /home/a/.local/share/x/keys --chdir /home/a --unshare-net");
        assert_eq!(bwrap_args(Path::new("/w"), None, true).join(" "), "--ro-bind / / --dev /dev --bind /w /w --chdir /w");
    }
    use std::path::PathBuf;

    // One test: the two cases mutate the same process-wide env var, so they must run
    // sequentially (cargo runs separate test fns on parallel threads).
    #[test]
    fn wrap_behaviour() {
        // Disabled -> runs the command verbatim.
        std::env::set_var("C2LY_SANDBOX", "off");
        let p = wrap(&PathBuf::from("/tmp/root"), "echo", &["hi".to_string()]);
        assert!(!p.sandboxed);
        assert_eq!(p.program, "echo");
        assert_eq!(p.args, vec!["hi".to_string()]);
        std::env::remove_var("C2LY_SANDBOX");

        // Enabled on macOS -> wrapped in sandbox-exec with the root in the profile.
        #[cfg(target_os = "macos")]
        {
            let p = wrap(&PathBuf::from("/tmp/c2ly-root"), "echo", &["hi".to_string()]);
            assert!(p.sandboxed);
            assert!(p.program.ends_with("sandbox-exec"));
            assert_eq!(p.args[0], "-p");
            assert!(p.args[1].contains("/tmp/c2ly-root"));
            assert!(p.args[1].contains("(deny file-write*)"));
            assert!(p.args.contains(&"echo".to_string()));
            assert!(!p.args[1].contains("network"), "network stays on by default");
            assert!(seatbelt_profile(&PathBuf::from("/r"), false).contains("(deny network*)"));
        }
    }

    #[test]
    fn secrets_are_recognised() {
        for v in ["ANTHROPIC_API_KEY", "GITHUB_TOKEN", "aws_secret_access_key", "C2LY_INVITE", "DB_PASSWORD"] {
            assert!(is_secret_var(v), "{v}");
        }
        for v in ["PATH", "HOME", "LANG", "TMPDIR", "CARGO_HOME"] {
            assert!(!is_secret_var(v), "{v}");
        }
    }
}
