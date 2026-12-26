//! Where this computer keeps its secrets, by name: the system's keychain on macOS and
//! Windows. Linux has none that is always there: the kernel's own store, used until 0.1.67,
//! is in memory only and is empty after every restart of the computer (this computer was then
//! a new one to the server, and the customer's own key was gone). There it is a file that only
//! this user can read, as ssh keeps its keys.

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

use crate::identity::SERVICE;

/// The one place secrets are in, or the two on Linux: those of before are carried over.
trait Store {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<String>>>;
    fn set(&self, name: &str, secret: &str) -> Result<()>;
    fn delete(&self, name: &str) -> Result<()>;
    /// What is kept, or what `make` gives when nothing is: whoever asks at the same time gets
    /// the same.
    fn get_or(&self, name: &str, make: &dyn Fn() -> Zeroizing<String>) -> Result<Zeroizing<String>> {
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = self.get(name)? {
            return Ok(s);
        }
        self.set(name, &make())?;
        self.get(name)?.context("the key was not kept")
    }
}

/// The system's own. On Linux it is only asked for what was kept there before.
struct System;

/// Whether this kernel has a store for keys at all: some are made without. Then nothing was ever
/// kept there. Any other answer says nothing of that, "not permitted" neither: a container may
/// keep this program away from what the same user has put there outside of it. (Whoever runs it
/// where that is never permitted names a file for the device's key, `C2LY_KEY_FILE`; the customer's
/// own key has no such way in what customers are given.) `ask`: keyctl(2).
#[cfg(any(target_os = "linux", all(test, unix)))]
fn one_by(ask: &dyn Fn(i32, i32, i32) -> std::io::Result<()>) -> Result<bool> {
    const GET_KEYRING_ID: i32 = 0;
    const GET_PERSISTENT: i32 = 22;
    const SESSION: i32 = -3;
    match ask(GET_KEYRING_ID, SESSION, 0) {
        Err(e) if matches!(e.raw_os_error(), Some(libc::ENOSYS | libc::EOPNOTSUPP)) => return Ok(false),
        r => r.context("the kernel's store for keys cannot be read now")?,
    }
    // What outlives a session is in a ring of its own. `keyring` goes on without a word when it
    // cannot have it, and then finds nothing.
    match ask(GET_PERSISTENT, -1, SESSION) {
        Err(e) if matches!(e.raw_os_error(), Some(libc::ENOSYS | libc::EINVAL | libc::EOPNOTSUPP)) => Ok(true),
        r => r.map(|()| true).context("the kernel's store for keys cannot be read now"),
    }
}
#[cfg(target_os = "linux")]
fn there_is_one() -> Result<bool> {
    one_by(&|op, a, b| {
        let [op, a, b] = [op, a, b].map(libc::c_long::from);
        // SAFETY: both calls take and give numbers only.
        match unsafe { libc::syscall(libc::SYS_keyctl, op, a, b, 0 as libc::c_long, 0 as libc::c_long) } {
            -1 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        }
    })
}
#[cfg(not(target_os = "linux"))]
fn there_is_one() -> Result<bool> {
    Ok(true)
}

impl Store for System {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<String>>> {
        if !there_is_one()? {
            return Ok(None);
        }
        match keyring::Entry::new(SERVICE, name).context("open OS keychain entry")?.get_password() {
            Ok(t) => Ok(Some(t.into())),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e).context("read from the OS keychain"),
        }
    }
    fn set(&self, name: &str, secret: &str) -> Result<()> {
        keyring::Entry::new(SERVICE, name).and_then(|e| e.set_password(secret)).context("store in the OS keychain")
    }
    fn delete(&self, name: &str) -> Result<()> {
        if !there_is_one()? {
            return Ok(());
        }
        match keyring::Entry::new(SERVICE, name).context("open OS keychain entry")?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e).context("delete from the OS keychain"),
        }
    }
}

/// A folder of its own, one file for each.
struct Files(PathBuf);

impl Files {
    /// `$XDG_DATA_HOME` (else `~/.local/share`)`/<this app>/keys`
    fn here() -> Result<Files> {
        let var = |n| std::env::var_os(n).map(PathBuf::from).filter(|p| p.is_absolute());
        let data = var("XDG_DATA_HOME").or_else(|| Some(var("HOME")?.join(".local/share"))).context("no home folder to keep the key in")?;
        Ok(Files(data.join(SERVICE).join("keys")))
    }
    fn at(&self, name: &str) -> Result<PathBuf> {
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            bail!("not a name to keep something under");
        }
        Ok(self.0.join(name))
    }
}

/// Held while something is looked for and then written: also another program of ours that runs
/// at the same time waits. Let go when it is dropped, or when the program ends in any way.
struct Lock(#[allow(dead_code)] std::fs::File);

impl Files {
    /// The folder, this user's only, and on the disk.
    fn folder(&self) -> Result<()> {
        let made: Vec<&Path> = self.0.ancestors().take_while(|d| !d.exists()).collect();
        std::fs::create_dir_all(&self.0).and_then(|_| private(&self.0, 0o700)).context("making the folder for the key")?;
        for up in made.iter().filter_map(|d| d.parent()) {
            settled(up).context("making the folder for the key")?;
        }
        Ok(())
    }
    fn lock(&self) -> Result<Lock> {
        self.folder()?;
        let mut o = std::fs::OpenOptions::new();
        o.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::custom_flags(std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600), libc::O_NOFOLLOW);
        // (No name of a key begins with a dot.)
        let f = o.open(self.0.join(".lock")).context("opening the lock of the keys")?;
        #[cfg(unix)]
        // SAFETY: the descriptor is open as long as `f` is.
        while unsafe { libc::flock(std::os::fd::AsRawFd::as_raw_fd(&f), libc::LOCK_EX) } != 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() != std::io::ErrorKind::Interrupted {
                return Err(e).context("waiting for the lock of the keys");
            }
        }
        Ok(Lock(f))
    }
}

/// For this user only, also if it was made otherwise.
fn private(path: &Path, mode: u32) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if std::fs::metadata(path)?.permissions().mode() & 0o777 != mode {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
        }
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
    Ok(())
}

/// What was done in a folder is on the disk, also when the power goes right after.
fn settled(dir: &Path) -> std::io::Result<()> {
    if cfg!(unix) { std::fs::File::open(dir)?.sync_all() } else { Ok(()) }
}

impl Store for Files {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<String>>> {
        let p = self.at(name)?;
        match std::fs::symlink_metadata(&p) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).context("looking for the kept key"),
            Ok(m) if !m.file_type().is_file() => bail!("{} is not a plain file", p.display()),
            Ok(_) => private(&self.0, 0o700).and_then(|_| private(&p, 0o600)).context("making the kept key this user's only")?,
        }
        Ok(Some(std::fs::read_to_string(&p).context("reading the kept key")?.into()))
    }
    /// The old one stays until the new one is on the disk as a whole.
    fn set(&self, name: &str, secret: &str) -> Result<()> {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let p = self.at(name)?;
        self.folder()?;
        if std::fs::symlink_metadata(&p).is_ok_and(|m| !m.file_type().is_file()) {
            bail!("{} is not a plain file", p.display());
        }
        let part = self.0.join(format!("{name}.{}.{}.part", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        let put = || -> std::io::Result<()> {
            let mut o = std::fs::OpenOptions::new();
            o.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
            let mut f = o.open(&part)?;
            std::io::Write::write_all(&mut f, secret.as_bytes())?;
            f.sync_all()?;
            std::fs::rename(&part, &p)?;
            settled(&self.0)
        };
        let done = put();
        if done.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        done.context("keeping the key")
    }
    fn delete(&self, name: &str) -> Result<()> {
        match std::fs::remove_file(self.at(name)?) {
            Ok(()) => settled(&self.0).context("deleting the kept key"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e).context("deleting the kept key"),
        }
    }
}

/// Kept in files; what is only in `before` yet is carried over when it is asked for.
struct Moved<B> {
    now: Files,
    before: B,
}

impl<B: Store> Moved<B> {
    /// With the lock: nothing is written or deleted between the looks and what is done then.
    /// What cannot be read now is an error, never "nothing": a new key would take its place.
    fn look(&self, name: &str, _held: &Lock) -> Result<Option<Zeroizing<String>>> {
        if let Some(s) = self.now.get(name)? {
            return Ok(Some(s));
        }
        let Some(s) = self.before.get(name)? else { return Ok(None) };
        self.now.set(name, &s)?;
        Ok(Some(s))
    }
}

impl<B: Store> Store for Moved<B> {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<String>>> {
        // A file is there as a whole or not at all, and what it says is what counts.
        if let Some(s) = self.now.get(name)? {
            return Ok(Some(s));
        }
        self.look(name, &self.now.lock()?)
    }
    fn set(&self, name: &str, secret: &str) -> Result<()> {
        let _held = self.now.lock()?;
        self.now.set(name, secret)
    }
    /// The one of before first: were it left when the other is gone, it would come back. The
    /// kernel may still find it for a moment after it was deleted.
    fn delete(&self, name: &str) -> Result<()> {
        let _held = self.now.lock()?;
        self.before.delete(name)?;
        for wait in 0.. {
            if self.before.get(name)?.is_none() {
                break;
            }
            if wait == 40 {
                bail!("the key that was kept before could not be deleted");
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        self.now.delete(name)
    }
    fn get_or(&self, name: &str, make: &dyn Fn() -> Zeroizing<String>) -> Result<Zeroizing<String>> {
        let held = self.now.lock()?;
        if let Some(s) = self.look(name, &held)? {
            return Ok(s);
        }
        self.now.set(name, &make())?;
        self.now.get(name)?.context("the key was not kept")
    }
}

/// The folder with the keys, where they are files.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn folder() -> Option<PathBuf> {
    Files::here().ok().map(|f| f.0)
}

fn store() -> Result<Box<dyn Store>> {
    if cfg!(target_os = "linux") {
        return Ok(Box::new(Moved { now: Files::here()?, before: System }));
    }
    Ok(Box::new(System))
}

pub(crate) fn get(name: &str) -> Result<Option<Zeroizing<String>>> {
    store()?.get(name)
}
/// What is kept, or what `make` gives, kept from now on.
pub(crate) fn get_or(name: &str, make: &dyn Fn() -> Zeroizing<String>) -> Result<Zeroizing<String>> {
    store()?.get_or(name, make)
}
pub(crate) fn set(name: &str, secret: &str) -> Result<()> {
    store()?.set(name, secret)
}
pub(crate) fn delete(name: &str) -> Result<()> {
    store()?.delete(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &dyn Store, name: &str) -> Option<String> {
        s.get(name).unwrap().map(|t| t.to_string())
    }

    #[test]
    fn a_file_is_kept_whole_replaced_and_deleted() {
        let dir = crate::test_tmp::TestDir::new("c2ly-keys");
        let f = Files(dir.join("a").join("keys"));
        assert_eq!(text(&f, "device-key"), None);
        f.delete("device-key").unwrap();
        f.set("device-key", "one").unwrap();
        f.set("device-key-p17", "other").unwrap();
        f.set("device-key", "two").unwrap();
        assert_eq!((text(&f, "device-key"), text(&f, "device-key-p17")), (Some("two".into()), Some("other".into())));
        assert_eq!(std::fs::read_dir(&f.0).unwrap().count(), 2, "nothing half-written is left");
        f.delete("device-key").unwrap();
        assert_eq!((text(&f, "device-key"), text(&f, "device-key-p17")), (None, Some("other".into())));
        for bad in ["", "../x", "a/b", "a.part"] {
            assert!(f.set(bad, "x").is_err() && f.get(bad).is_err() && f.delete(bad).is_err(), "{bad:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn it_is_this_users_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::test_tmp::TestDir::new("c2ly-keys-mode");
        let f = Files(dir.join("keys"));
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        std::fs::create_dir_all(&f.0).unwrap();
        std::fs::set_permissions(&f.0, std::fs::Permissions::from_mode(0o755)).unwrap();
        f.set("k", "s").unwrap();
        let p = f.0.join("k");
        assert_eq!((mode(&f.0), mode(&p)), (0o700, 0o600));
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::set_permissions(&f.0, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!((text(&f, "k"), mode(&p), mode(&f.0)), (Some("s".into()), 0o600, 0o700));
        std::os::unix::fs::symlink(&p, f.0.join("link")).unwrap();
        assert!(f.get("link").is_err() && f.set("link", "x").is_err());
        drop(f.lock().unwrap());
        assert_eq!(mode(&f.0.join(".lock")), 0o600);
    }

    #[test]
    fn what_the_kernel_had_is_carried_over_and_does_not_come_back() {
        let dir = crate::test_tmp::TestDir::new("c2ly-keys-moved");
        let s = Moved { now: Files(dir.join("now")), before: Files(dir.join("before")) };
        s.before.set("k", "old").unwrap();
        assert_eq!(text(&s, "k").as_deref(), Some("old"));
        // The computer was started again: only the file is left.
        s.before.delete("k").unwrap();
        assert_eq!(text(&s, "k").as_deref(), Some("old"));
        // What is written since is what counts, whatever the one of before says.
        s.before.set("k", "old").unwrap();
        s.set("k", "new").unwrap();
        assert_eq!(text(&s, "k").as_deref(), Some("new"));
        s.delete("k").unwrap();
        assert_eq!((text(&s, "k"), text(&s.before, "k")), (None, None));
    }

    /// What was kept before, in memory; the next `fail` questions are not answered. A look
    /// waits, after it has read, for `slow`.
    #[derive(Default)]
    struct Kernel {
        kept: std::sync::Mutex<Option<String>>,
        fail: std::sync::Mutex<u32>,
        lasts: std::sync::Mutex<u32>,
        /// Becomes `fail` with the next deletion.
        blind: std::sync::Mutex<Option<u32>>,
        slow: Option<(std::sync::Barrier, std::time::Duration)>,
    }
    impl Kernel {
        fn with(s: &str) -> Kernel {
            Kernel { kept: std::sync::Mutex::new(Some(s.into())), ..Kernel::default() }
        }
        fn fails(&self) -> Result<()> {
            if once(&self.fail) { bail!("not now") } else { Ok(()) }
        }
    }
    impl Store for Kernel {
        fn get(&self, _: &str) -> Result<Option<Zeroizing<String>>> {
            self.fails()?;
            if once(&self.lasts) {
                return Ok(Some("deleted".to_string().into()));
            }
            let s = self.kept.lock().unwrap().clone().map(Into::into);
            if let (Some(_), Some((at, time))) = (&s, &self.slow) {
                at.wait();
                std::thread::sleep(*time);
            }
            Ok(s)
        }
        fn set(&self, _: &str, _: &str) -> Result<()> { panic!("nothing is kept there any more") }
        fn delete(&self, _: &str) -> Result<()> {
            self.fails()?;
            *self.kept.lock().unwrap() = None;
            if let Some(n) = self.blind.lock().unwrap().take() {
                fail(self, n);
            }
            Ok(())
        }
    }
    fn once(left: &std::sync::Mutex<u32>) -> bool {
        let mut n = left.lock().unwrap();
        let any = *n > 0;
        *n -= u32::from(any);
        any
    }
    fn fail(k: &Kernel, times: u32) {
        *k.fail.lock().unwrap() = times;
    }

    #[test]
    fn what_cannot_be_read_just_now_is_not_taken_for_nothing() {
        // A new key was made and kept, and the one of before never looked for again.
        let dir = crate::test_tmp::TestDir::new("c2ly-keys-now");
        let s = Moved { now: Files(dir.join("now")), before: Kernel::with("old") };
        let make = || -> Zeroizing<String> { "new".to_string().into() };
        fail(&s.before, 2);
        assert!(s.get("k").is_err() && s.get_or("k", &make).is_err());
        assert!(!s.now.0.join("k").exists());
        assert_eq!(s.get_or("k", &make).unwrap().as_str(), "old");
        assert_eq!(text(&s, "k").as_deref(), Some("old"));
        // And a deletion that was not one is said to be none, and is done when asked again.
        s.set("k", "two").unwrap();
        fail(&s.before, 1);
        assert!(s.delete("k").is_err());
        assert_eq!(text(&s, "k").as_deref(), Some("two"));
        // Deleted there, but it is not known: the look after it fails, or finds it still.
        s.before.blind.lock().unwrap().replace(1);
        assert!(s.delete("k").is_err());
        assert_eq!(text(&s, "k").as_deref(), Some("two"));
        *s.before.lasts.lock().unwrap() = 41;
        assert!(s.delete("k").is_err());
        assert_eq!(text(&s, "k").as_deref(), Some("two"));
        *s.before.lasts.lock().unwrap() = 3;
        s.delete("k").unwrap();
        assert_eq!(text(&s, "k"), None, "nor does it come back in the moment the kernel still finds it");
        assert_eq!(s.get_or("k", &make).unwrap().as_str(), "new");
    }

    #[cfg(unix)]
    #[test]
    fn what_is_written_or_deleted_while_the_old_one_is_carried_over_counts() {
        // What had been read before was written over the newer one, or after the deletion.
        for delete in [false, true] {
            let dir = crate::test_tmp::TestDir::new("c2ly-keys-both");
            let slow = Some((std::sync::Barrier::new(2), std::time::Duration::from_millis(300)));
            let s = Moved { now: Files(dir.join("now")), before: Kernel { slow, ..Kernel::with("old") } };
            std::thread::scope(|t| {
                let first = t.spawn(|| text(&s, "k"));
                s.before.slow.as_ref().unwrap().0.wait(); // (it has read the old one)
                if delete { s.delete("k").unwrap() } else { s.set("k", "new").unwrap() }
                assert_eq!(first.join().unwrap().as_deref(), Some("old"));
            });
            assert_eq!(s.now.get("k").unwrap().as_ref().map(|x| x.as_str()), if delete { None } else { Some("new") });
        }
    }

    #[cfg(unix)]
    #[test]
    fn only_a_kernel_without_a_store_has_kept_nothing() {
        // "Not permitted" was taken for that, and a new key made while the old one was there.
        let no = |n: i32| move || std::io::Result::<()>::Err(std::io::Error::from_raw_os_error(n));
        let by = |id: &dyn Fn() -> std::io::Result<()>, lasting: &dyn Fn() -> std::io::Result<()>| {
            one_by(&|op, a, b| match (op, a, b) {
                (0, -3, 0) => id(),
                (22, -1, -3) => lasting(),
                other => panic!("{other:?}"),
            })
        };
        let yes = || Ok(());
        assert!(by(&yes, &yes).unwrap());
        for n in [libc::ENOSYS, libc::EOPNOTSUPP] {
            assert!(!by(&no(n), &|| panic!("asked for nothing")).unwrap());
            assert!(by(&yes, &no(n)).unwrap());
        }
        assert!(by(&yes, &no(libc::EINVAL)).unwrap());
        for n in [libc::EPERM, libc::EACCES, libc::EIO, libc::ENOMEM, libc::EDQUOT] {
            assert!(by(&no(n), &yes).is_err() && by(&yes, &no(n)).is_err(), "{n}");
        }
    }

    /// Not a test by itself: one program of several that all make the key at the same time.
    #[test]
    fn one_of_several_programs() {
        let Some(dir) = std::env::var_os("C2LY_TEST_KEYS") else { return };
        let s = Moved { now: Files(dir.into()), before: Kernel::default() };
        let id = std::process::id();
        for n in 0..20 {
            println!("KEPT {n} {}", s.get_or(&format!("k{n}"), &|| id.to_string().into()).unwrap().as_str());
        }
    }

    #[cfg(unix)]
    #[test]
    fn all_who_make_it_at_the_same_time_get_the_same() {
        let dir = crate::test_tmp::TestDir::new("c2ly-keys-first");
        let all: Vec<_> = (0..6)
            .map(|_| {
                std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "keystore::tests::one_of_several_programs", "--nocapture"])
                    .env("C2LY_TEST_KEYS", dir.join("keys"))
                    .stdout(std::process::Stdio::piped())
                    .spawn()
                    .unwrap()
            })
            .collect();
        let said: Vec<Vec<String>> = all
            .into_iter()
            .map(|p| String::from_utf8(p.wait_with_output().unwrap().stdout).unwrap().lines().filter_map(|l| Some(l.split_once("KEPT ")?.1.to_string())).collect())
            .collect();
        assert_eq!(said[0].len(), 20);
        assert!(said.iter().all(|s| *s == said[0]), "{said:?}");
    }
}
