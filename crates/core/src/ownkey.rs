//! The customer's own key, on this computer: made here, kept in the
//! system's keychain (on Linux in a file; keystore.rs), and never sent. The server is given the two keys derived from it that it
//! works with. The interface is given the recovery code while it is shown, and nothing else.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, MutexGuard};

use anyhow::{anyhow, bail, Context, Result};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use c2ly_protocol::vault::{self, Fault, Head, Master, Ring, Secret, Use};
use c2ly_protocol::{ClientMsg, VaultAsk};
use zeroize::Zeroizing;

/// Said to the interface in these very words, which it translates.
pub const TYPO: &str = "ownkey: typo";
pub const ANOTHER: &str = "ownkey: another";
pub const NONE: &str = "ownkey: none";

/// By version of the recovery code; more than one only while it is being changed. Those of
/// before a new encryption are put aside (`ASIDE`), and go when the new one is proven.
type Kept = BTreeMap<u32, Master>;

/// A key that is put aside bears its version and, from here on up, a number: the later, the higher.
const ASIDE: u32 = 1 << 16;
/// While something is under way, or two keys could be meant: nothing is deleted then.
pub const UNSURE: &str = "ownkey: unsure";

/// With which key something was asked of the server, by the id it was asked with: only the
/// answer to that very question makes a typed code the one that is kept.
struct Asked {
    member: String,
    version: u32,
    key: Master,
}

/// What is not kept yet.
#[derive(Default)]
struct Here {
    /// A new one by account, made and shown, that is not used yet.
    waiting: HashMap<String, Master>,
    asked: HashMap<String, Asked>,
}

/// The one lock for all of this, what is kept included: every function that is called from
/// outside takes it once and first, and none of those inside takes it.
fn here() -> MutexGuard<'static, Here> {
    static HERE: LazyLock<Mutex<Here>> = LazyLock::new(Default::default);
    HERE.lock().unwrap_or_else(|e| e.into_inner())
}

impl Here {
    fn drop_new(&mut self, member: &str) {
        self.waiting.remove(member);
        self.asked.retain(|_, a| a.member != member);
    }
}

fn copy_of(m: &Master) -> Master {
    Master::from_secret(m.secret().clone())
}

fn account(member: &str) -> Result<String> {
    if member.is_empty() || member.len() > 64 || !member.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        bail!("not an account");
    }
    Ok(format!("own-key-{member}"))
}

/// As for the device's own key (identity.rs): a file for headless runs and tests.
fn file(member: &str) -> Result<Option<PathBuf>> {
    let name = account(member)?;
    if cfg!(test) {
        #[cfg(test)]
        return Ok(Some(tests::PLACE.join(name)));
    }
    // Only in a build for trying things out: what customers are given keeps it in the keychain.
    if !cfg!(debug_assertions) {
        return Ok(None);
    }
    Ok(std::env::var("C2LY_KEY_FILE").ok().filter(|p| !p.is_empty()).map(|p| PathBuf::from(format!("{p}.{name}"))))
}

fn read(member: &str) -> Result<Kept> {
    let text = match file(member)? {
        Some(p) => match std::fs::read_to_string(&p) {
            Ok(t) => Some(Zeroizing::new(t)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e).context("reading the key"),
        },
        None => crate::keystore::get(&account(member)?).context("reading the key that is kept on this computer")?,
    };
    let Some(text) = text else { return Ok(Kept::new()) };
    let all: BTreeMap<u32, Secret> = serde_json::from_str(&text).map_err(|_| anyhow!("the kept key is damaged"))?;
    Ok(all.into_iter().map(|(v, s)| (v, Master::from_secret(s))).collect())
}

/// Written, and read again: only a key that is really there may be relied on.
fn write(member: &str, all: &Kept) -> Result<()> {
    if all.is_empty() {
        return delete(member);
    }
    let text = Zeroizing::new(serde_json::to_string(&all.iter().map(|(v, m)| (*v, m.secret())).collect::<BTreeMap<_, _>>())?);
    match file(member)? {
        Some(p) => {
            let part = p.with_extension("part");
            let _ = std::fs::remove_file(&part);
            let mut o = std::fs::OpenOptions::new();
            o.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
            let mut f = o.open(&part)?;
            std::io::Write::write_all(&mut f, text.as_bytes())?;
            f.sync_all()?;
            std::fs::rename(&part, &p)?;
        }
        None => crate::keystore::set(&account(member)?, &text).context("keeping the key on this computer")?,
    }
    let now = read(member)?;
    if now.len() != all.len() || all.iter().any(|(v, m)| now.get(v).is_none_or(|n| n.secret() != m.secret())) {
        bail!("this computer did not keep the key");
    }
    Ok(())
}

/// The versions this computer has the key of.
pub fn have(member: &str) -> Result<Vec<u32>> {
    let _here = here();
    Ok(read(member)?.into_keys().collect())
}

/// Of this account nothing is kept here any more.
pub fn forget(member: &str) -> Result<()> {
    let mut here = here();
    here.drop_new(member);
    delete(member)
}

/// The account leaves this computer: its key goes when the customer has shown that they have
/// its code, and only when it is the one key there can be. What is compared is what goes.
pub fn forget_with(member: &str, code: &str) -> Result<()> {
    let m = parse(code)?;
    let here = here();
    if here.waiting.contains_key(member) || here.asked.values().any(|a| a.member == member) {
        bail!(UNSURE);
    }
    let all = read(member)?;
    match all.len() {
        0 => return Ok(()),
        1 => {}
        _ => bail!(UNSURE),
    }
    if all.values().any(|k| k.secret() != m.secret()) {
        bail!(ANOTHER);
    }
    delete(member)
}

fn delete(member: &str) -> Result<()> {
    match file(member)? {
        Some(p) => match std::fs::remove_file(p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        },
        None => crate::keystore::delete(&account(member)?),
    }
}

/// A new key, not kept and not used yet: its recovery code, to be shown.
pub fn new(member: &str) -> Result<String> {
    account(member)?;
    let m = Master::new().map_err(|e| anyhow!("{e:?}"))?;
    let code = m.code().to_string();
    here().waiting.insert(member.into(), m);
    Ok(code)
}

fn parse(code: &str) -> Result<Master> {
    Master::from_code(code).map_err(|_| anyhow!(TYPO))
}

/// The code as the customer typed it from their own copy: whether it is that of the new key.
/// Then something is really sealed with the one and opened with the other.
pub fn typed(member: &str, code: &str) -> Result<()> {
    let m = parse(code)?;
    let here = here();
    let new = here.waiting.get(member).ok_or_else(|| anyhow!(NONE))?;
    if m.secret() != new.secret() {
        bail!(ANOTHER);
    }
    let words = b"a trial of the recovery code";
    let (mut sealed, mut back) = (vec![], vec![]);
    let head = Head { member: member.into(), version: 1, id: "trial".into() };
    let tried = vault::seal(&mut &words[..], &mut sealed, &new.derive(Use::Backup, member, 1), &head)
        .and_then(|()| vault::open(&mut &sealed[..], &mut back, &m.derive(Use::Backup, member, 1), member, Some("trial")));
    if tried.is_err() || back != words {
        bail!("the trial with this recovery code failed");
    }
    Ok(())
}

/// Thought better of it.
pub fn drop_new(member: &str) {
    here().drop_new(member);
}

/// Whether a typed code is the one that counts now, for the customer who wants to be sure.
pub fn check(member: &str, version: u32, code: &str) -> Result<()> {
    let m = parse(code)?;
    let _here = here();
    match of_version(&read(member)?, version)?.secret() == m.secret() {
        true => Ok(()),
        false => bail!(ANOTHER),
    }
}

fn two(m: &Master, member: &str, version: u32) -> (Secret, Secret) {
    (m.derive(Use::Disk, member, version), m.derive(Use::Backup, member, version))
}

/// Encrypt with the new key. It is kept here first: whatever happens on the way, this computer
/// can open what the server has made with it.
pub fn encrypt(member: &str) -> Result<VaultAsk> {
    let here = here();
    let new = here.waiting.get(member).ok_or_else(|| anyhow!(NONE))?;
    let (disk, backup) = two(new, member, 1);
    // Those there may still be needed, if the server has it otherwise than this app believes.
    let kept = read(member)?;
    let n = kept.keys().max().map_or(0, |k| k / ASIDE) + 1;
    if n > 12 {
        bail!("too many keys of earlier encryptions are kept here; unlock or turn the encryption off first");
    }
    let mut all: Kept = kept.into_iter().map(|(v, m)| (if v < ASIDE { n * ASIDE + v } else { v }, m)).collect();
    all.insert(1, copy_of(new));
    write(member, &all)?;
    Ok(VaultAsk::Encrypt { disk, backup })
}

/// The server has said that it did not encrypt: what was kept here before that counts again.
pub fn encrypt_failed(member: &str) -> Result<()> {
    let mut here = here();
    here.drop_new(member);
    let kept = read(member)?;
    let n = kept.keys().max().map_or(0, |k| k / ASIDE);
    let all: Kept = kept.into_iter().filter(|(v, _)| *v != 1).map(|(v, m)| (if n > 0 && v / ASIDE == n { v % ASIDE } else { v }, m)).collect();
    write(member, &all)
}

/// Where keys of this version are, the one that is used first; then those put aside, the
/// latest first.
fn places(all: &Kept, version: u32) -> Vec<u32> {
    let mut p: Vec<u32> = all.keys().copied().filter(|v| v % ASIDE == version).collect();
    p.sort_by_key(|v| if *v < ASIDE { 0 } else { u32::MAX - v });
    p
}

/// The key that is used for this version.
fn of_version(all: &Kept, version: u32) -> Result<&Master> {
    places(all, version).first().and_then(|p| all.get(p)).ok_or_else(|| anyhow!(NONE))
}

/// The key kept for this version is not the one that counts: the next of those put aside takes
/// its place, and it goes to the end of them. None is deleted.
pub fn next(member: &str, version: u32) -> Result<()> {
    let _here = here();
    let mut all = read(member)?;
    let places = places(&all, version);
    let mut keys: Vec<Master> = places.iter().filter_map(|v| all.remove(v)).collect();
    if keys.len() < 2 {
        bail!(NONE);
    }
    keys.rotate_left(1);
    all.extend(places.into_iter().zip(keys));
    write(member, &all)
}

/// What a key is used for once there is an encryption.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum For {
    Unlock,
    Prove,
    Off,
}

/// With the key kept here, or with a code that was typed; that one is kept once the server has
/// found it right (`accept`). `id`: what this is asked with.
pub fn with(member: &str, id: &str, version: u32, code: Option<&str>, what: For) -> Result<VaultAsk> {
    let m = match code {
        Some(c) => {
            let m = parse(c)?;
            here().asked.insert(id.into(), Asked { member: member.into(), version, key: copy_of(&m) });
            m
        }
        None => {
            let _here = here();
            copy_of(of_version(&read(member)?, version)?)
        }
    };
    let (disk, backup) = two(&m, member, version);
    Ok(match what {
        For::Unlock => VaultAsk::Unlock { version, disk, backup, older: String::new(), auto: None },
        For::Prove => VaultAsk::Prove { version, disk, backup },
        For::Off => VaultAsk::Off { disk },
    })
}

/// The server took what was asked with this id: the code it was asked with is kept from now
/// on, and those of other versions no more.
pub fn accept(member: &str, id: &str) -> Result<()> {
    let mut here = here();
    let one = here.asked.remove(id).filter(|a| a.member == member).ok_or_else(|| anyhow!(NONE))?;
    write(member, &Kept::from([(one.version, one.key)]))
}

/// It did not, or it is not known: what was typed then counts for nothing here.
pub fn reject(id: &str) {
    here().asked.remove(id);
}

/// The key of this version, which is kept here, is known to be the one that counts: those of
/// other versions go. Nothing that was only shown or typed is looked at.
pub fn keep(member: &str, version: u32) -> Result<()> {
    let mut here = here();
    let all = read(member)?;
    let one = copy_of(of_version(&all, version)?);
    here.waiting.remove(member);
    if all.len() == 1 && all.contains_key(&version) {
        return Ok(());
    }
    write(member, &Kept::from([(version, one)]))
}

fn ring_of(text: Option<&str>, m: &Master, member: &str, version: u32) -> Result<Ring> {
    match text {
        None => Ok(Ring::new()),
        Some(t) => vault::unwrap(&B64.decode(t)?, m, member, version).map_err(|e: Fault| anyhow!("the keys of the earlier backups: {e:?}")),
    }
}

/// Change the recovery code to the new one: `version` is that which counts now, `ring` what
/// the server keeps for it. Both keys are kept here until it is known which one counts.
pub fn change(member: &str, version: u32, ring: Option<&str>) -> Result<VaultAsk> {
    let here = here();
    let mut all = read(member)?;
    let next = version.checked_add(1).ok_or_else(|| anyhow!("no more versions"))?;
    let new = copy_of(here.waiting.get(member).ok_or_else(|| anyhow!(NONE))?);
    let old = of_version(&all, version)?;
    let sealed = sealed_ring(old, &new, member, version, ring)?;
    let disk_old = old.derive(Use::Disk, member, version);
    let (disk, backup) = two(&new, member, next);
    all.insert(next, new);
    write(member, &all)?;
    Ok(VaultAsk::CodeBegin { version: next, ring: B64.encode(sealed), disk_old, disk, backup })
}

fn sealed_ring(old: &Master, new: &Master, member: &str, version: u32, ring: Option<&str>) -> Result<Vec<u8>> {
    let ring = vault::ring_for_next(old, member, version, &ring_of(ring, old, member, version)?).map_err(|e| anyhow!("{e:?}"))?;
    vault::wrap(&ring, new, member, version + 1).map_err(|e| anyhow!("{e:?}"))
}

/// The ring as the server says it kept it: only if the new code opens it and every key of an
/// earlier backup is in it may the old code go. `before`: the ring of the code that counts now.
pub fn change_is_kept(member: &str, version: u32, before: Option<&str>, kept: &str) -> Result<VaultAsk> {
    let _here = here();
    let all = read(member)?;
    let (old, new) = (of_version(&all, version)?, all.get(&(version + 1)).ok_or_else(|| anyhow!(NONE))?);
    let wanted = vault::ring_for_next(old, member, version, &ring_of(before, old, member, version)?).map_err(|e| anyhow!("{e:?}"))?;
    if !vault::ring_is(&B64.decode(kept)?, new, member, version + 1, &wanted) {
        bail!("the server did not keep the keys of the earlier backups; the old code still counts");
    }
    Ok(VaultAsk::CodeCommit { version: version + 1 })
}

/// The customer has agreed to that very backup (`VaultAsk::Unlock`).
pub fn from_backup(ask: VaultAsk, which: &str) -> VaultAsk {
    match ask {
        VaultAsk::Unlock { version, disk, backup, auto, .. } => VaultAsk::Unlock { version, disk, backup, older: which.into(), auto },
        other => other,
    }
}

/// Not the customer, but the app by itself, going by that lock (`VaultAsk::Unlock`).
pub fn by_itself(ask: VaultAsk, lock: Option<i64>) -> VaultAsk {
    match ask {
        VaultAsk::Unlock { version, disk, backup, older, .. } => VaultAsk::Unlock { version, disk, backup, older, auto: lock },
        other => other,
    }
}

pub fn send(id: &str, ask: VaultAsk) -> Result<()> {
    crate::chat::send(ClientMsg::Vault { id: id.into(), ask })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Not by the environment, which other tests here change.
    pub(super) static PLACE: LazyLock<PathBuf> = LazyLock::new(|| {
        let d = std::env::temp_dir().join(format!("c2ly-ownkey-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    });

    #[test]
    fn made_typed_used_changed_and_forgotten() {
        let m = "m-own-1";
        assert!(have(m).unwrap().is_empty() && encrypt(m).is_err());
        assert_eq!(with(m, "q", 1, None, For::Unlock).unwrap_err().to_string(), NONE);

        // Typed again from the customer's own copy; nothing is kept before that is asked for.
        let code = new(m).unwrap();
        assert_eq!(typed(m, &code[1..]).unwrap_err().to_string(), TYPO);
        assert_eq!(typed(m, &Master::new().unwrap().code()).unwrap_err().to_string(), ANOTHER);
        typed(m, &format!("  {}\n", code.to_lowercase())).unwrap();
        assert!(have(m).unwrap().is_empty());
        let Ok(VaultAsk::Encrypt { disk, backup }) = encrypt(m) else { panic!() };
        let master = Master::from_code(&code).unwrap();
        assert!(disk == master.derive(Use::Disk, m, 1) && backup == master.derive(Use::Backup, m, 1));
        assert_eq!(have(m).unwrap(), [1]);
        keep(m, 1).unwrap();
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(file(m).unwrap().unwrap()).unwrap().permissions()) & 0o777, 0o600);
        check(m, 1, &code).unwrap();
        assert_eq!(check(m, 1, &Master::new().unwrap().code()).unwrap_err().to_string(), ANOTHER);

        // Twice another code: every earlier backup's key comes along, and is looked for.
        let mut ring: Option<String> = None;
        let mut masters = vec![master];
        for v in 1..=2 {
            let next = Master::from_code(&new(m).unwrap()).unwrap();
            let Ok(VaultAsk::CodeBegin { version, ring: sealed, disk_old, disk, .. }) = change(m, v, ring.as_deref()) else { panic!() };
            assert!(version == v + 1 && disk_old == masters[v as usize - 1].derive(Use::Disk, m, v) && disk == next.derive(Use::Disk, m, v + 1));
            assert_eq!(have(m).unwrap(), [v, v + 1], "both, until it is known which one counts");
            assert!(change_is_kept(m, v, ring.as_deref(), &B64.encode(b"nothing")).is_err());
            assert!(matches!(change_is_kept(m, v, ring.as_deref(), &sealed), Ok(VaultAsk::CodeCommit { version }) if version == v + 1));
            keep(m, v + 1).unwrap();
            assert_eq!(have(m).unwrap(), [v + 1]);
            masters.push(next);
            ring = Some(sealed);
        }
        let all = ring_of(ring.as_deref(), &masters[2], m, 3).unwrap();
        for v in 1..=2u32 {
            let k = vault::backup_key(&masters[2], m, 3, &all, v).unwrap();
            assert!(k == masters[v as usize - 1].derive(Use::Backup, m, v), "{v}");
        }

        // A change that does not come about, wherever it stops: the old one is what is kept,
        // and what opens; the new one that was shown counts for nothing.
        let old = masters.last().unwrap();
        for taken_back in [false, true] {
            let shown = new(m).unwrap();
            if taken_back {
                change(m, 3, ring.as_deref()).unwrap();
            }
            keep(m, 3).unwrap();
            assert!(check(m, 3, &old.code()).is_ok() && check(m, 3, &shown).is_err() && have(m).unwrap() == [3]);
            assert!(matches!(with(m, "u", 3, None, For::Unlock), Ok(VaultAsk::Unlock { disk, .. }) if disk == old.derive(Use::Disk, m, 3)));
            assert_eq!(encrypt(m).unwrap_err().to_string(), NONE, "it is not even waiting any more");
        }

        // Another computer: a typed code is kept only when the server has taken it.
        let other = "m-own-2";
        let (c, wrong) = (Master::new().unwrap().code(), Master::new().unwrap().code());
        assert!(matches!(with(other, "q1", 4, Some(&wrong), For::Unlock), Ok(VaultAsk::Unlock { version: 4, .. })));
        reject("q1");
        assert!(accept(other, "q1").is_err() && keep(other, 4).is_err() && have(other).unwrap().is_empty());
        with(other, "q2", 4, Some(&wrong), For::Unlock).unwrap();
        with(other, "q3", 4, Some(&c), For::Prove).unwrap();
        assert!(accept(m, "q3").is_err(), "another account's");
        with(other, "q3", 4, Some(&c), For::Prove).unwrap();
        accept(other, "q3").unwrap();
        check(other, 4, &c).unwrap();
        assert_eq!(have(other).unwrap(), [4]);
        assert!(matches!(with(other, "q4", 4, None, For::Prove), Ok(VaultAsk::Prove { .. })));
        // The account leaves: only with its code, and never while it is not sure which counts.
        let gone = |code: &str| forget_with(other, code).map_err(|e| e.to_string());
        assert_eq!(gone(&wrong), Err(UNSURE.into()), "one that was asked with is still out");
        for q in ["q1", "q2", "q3", "q4"] {
            reject(q);
        }
        assert_eq!(gone(&wrong), Err(ANOTHER.into()));
        let shown = new(other).unwrap();
        assert_eq!(gone(&c), Err(UNSURE.into()));
        drop_new(other);
        write(other, &Kept::from([(4, Master::from_code(&c).unwrap()), (5, Master::from_code(&shown).unwrap())])).unwrap();
        for code in [&*c, &*shown] {
            assert_eq!(gone(code), Err(UNSURE.into()), "a change that is not known to have ended");
        }
        assert_eq!(have(other).unwrap(), [4, 5]);
        keep(other, 4).unwrap();
        gone(&c).unwrap();
        assert!(have(other).unwrap().is_empty());
        with(other, "q5", 4, Some(&c), For::Prove).unwrap();
        accept(other, "q5").unwrap();

        forget(m).unwrap();
        forget(m).unwrap();
        assert!(have(m).unwrap().is_empty() && have(other).unwrap() == [4], "of that account alone");
        // Asked for once more while there is one already, and refused: that one still counts.
        new(other).unwrap();
        drop_new(other);
        forget(other).unwrap();
        let first = new(other).unwrap();
        encrypt(other).unwrap();
        keep(other, 1).unwrap();
        new(other).unwrap();
        encrypt(other).unwrap();
        assert_eq!(check(other, 1, &first).unwrap_err().to_string(), ANOTHER);
        encrypt_failed(other).unwrap();
        check(other, 1, &first).unwrap();
        assert_eq!(have(other).unwrap(), [1]);
        // Begun twice, and how it ended is not known: all of them stay, and are tried in turn.
        let (second, third) = (new(other).unwrap(), encrypt(other).map(drop).and_then(|()| new(other)).unwrap());
        encrypt(other).unwrap();
        assert_eq!(have(other).unwrap().len(), 3);
        for code in [&third, &second, &first, &third, &second] {
            check(other, 1, code).unwrap();
            next(other, 1).unwrap();
        }
        check(other, 1, &first).unwrap();
        keep(other, 1).unwrap();
        assert!(have(other).unwrap() == [1] && next(other, 1).is_err());
        forget(other).unwrap();
        // Of an earlier code change, put aside when an encryption began anew: found again.
        let third = Master::new().unwrap();
        write(other, &Kept::from([(1, Master::new().unwrap()), (ASIDE + 3, copy_of(&third))])).unwrap();
        check(other, 3, &third.code()).unwrap();
        assert!(matches!(with(other, "q6", 3, None, For::Unlock), Ok(VaultAsk::Unlock { disk, .. }) if disk == third.derive(Use::Disk, other, 3)));
        keep(other, 3).unwrap();
        assert_eq!(have(other).unwrap(), [3]);
        forget(other).unwrap();

        // The first one of all fails, with nothing of before: it ends, and nobody waits after it.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for _ in 0..2 {
                let code = new("m-own-3").unwrap();
                encrypt("m-own-3").unwrap();
                encrypt_failed("m-own-3").unwrap();
                assert!(have("m-own-3").unwrap().is_empty());
                assert_eq!(typed("m-own-3", &code).unwrap_err().to_string(), NONE, "what was shown for it is gone too");
            }
            new("m-own-4").unwrap();
            encrypt("m-own-4").unwrap();
            tx.send(have("m-own-4").unwrap()).unwrap();
        });
        assert_eq!(rx.recv_timeout(std::time::Duration::from_secs(20)).expect("it did not end"), [1]);
        // Many at once, each its own way round.
        std::thread::scope(|s| {
            for n in 0..8 {
                s.spawn(move || {
                    let m = format!("m-own-many-{}", n % 3);
                    for _ in 0..15 {
                        let _ = new(&m).and_then(|c| typed(&m, &c));
                        let _ = encrypt(&m);
                        let _ = change(&m, 1, None);
                        let _ = keep(&m, 1);
                        let _ = encrypt_failed(&m);
                        let _ = forget_with(&m, "x");
                    }
                });
            }
        });
        let _ = std::fs::remove_dir_all(&*PLACE);
        assert!(have("../x").is_err() && have("").is_err());
    }
}
