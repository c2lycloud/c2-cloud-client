//! The key a customer keeps themself, and what is made with it. The app
//! makes the key and never lets it go; the server is given only what is derived from it for
//! one use. Both ends share the formats here.
//!
//! - The recovery code is the key itself, written out, with a check that finds a slip.
//! - A key for one use is bound to the use, the customer and the version of the key.
//! - A sealed file is a plain header and blocks of 1 MB, each authenticated together with the
//!   header, its place and whether it is the last: cutting, swapping, joining or relabelling
//!   any of it is found, and the block is named.
//! - A ring holds the backup keys of the earlier versions, sealed under the current one, so
//!   that the newest code opens every backup there is.

use std::collections::BTreeMap;
use std::fmt;
use std::io::{Read, Write};

use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use ring::digest::{digest, SHA256};
use ring::hkdf::{Salt, HKDF_SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

/// 32 secret bytes: wiped when dropped, never shown.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret([u8; 32]);

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl Secret {
    pub fn of(bytes: [u8; 32]) -> Secret {
        Secret(bytes)
    }

    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

/// On the line between the app and the server only, as base64.
impl Serialize for Secret {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use base64::Engine;
        s.serialize_str(&Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(self.0)))
    }
}

impl<'de> Deserialize<'de> for Secret {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Secret, D::Error> {
        use base64::Engine;
        let text = Zeroizing::new(String::deserialize(d)?);
        let bytes = Zeroizing::new(base64::engine::general_purpose::STANDARD.decode(text.as_bytes()).map_err(|_| serde::de::Error::custom("not a key"))?);
        Ok(Secret(bytes.as_slice().try_into().map_err(|_| serde::de::Error::custom("not a key"))?))
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

/// What a key is derived for. The server is given `Disk` and `Backup`, never `Ring`: with it
/// it could read the keys of every earlier version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    Disk,
    Backup,
    Ring,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Fault {
    /// The recovery code has a slip in it: said at once, never as "your data is damaged".
    Code,
    /// Not a file of ours, or its beginning is damaged.
    NotSealed,
    /// It belongs to another customer, or is not the one that was asked for.
    NotThisOne,
    /// The first block does not open: another key, or damage at the very beginning.
    KeyOrStart,
    /// Damaged or cut short from this block on (counted from 1; a block is 1 MB).
    From(u64),
    /// The ring does not open with this key.
    Ring,
    Random,
    /// The disk or the line, not the file: nothing is said about the file.
    Io(String),
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Fault::Code => f.write_str("the recovery code has a mistake in it"),
            Fault::NotSealed => f.write_str("this is not a sealed file, or its beginning is damaged"),
            Fault::NotThisOne => f.write_str("this sealed file is another customer's, or not the one asked for"),
            Fault::KeyOrStart => f.write_str("the key does not fit, or the file is damaged at its beginning"),
            Fault::From(n) => write!(f, "the file is damaged or cut short from block {n} on (at about {} MB)", n - 1),
            Fault::Ring => f.write_str("the ring of earlier keys does not open with this key"),
            Fault::Random => f.write_str("the system gave no random bytes"),
            Fault::Io(e) => write!(f, "reading or writing: {e}"),
        }
    }
}
impl std::error::Error for Fault {}

impl From<std::io::Error> for Fault {
    fn from(e: std::io::Error) -> Fault {
        Fault::Io(e.to_string())
    }
}

fn random<const N: usize>() -> Result<[u8; N], Fault> {
    let mut b = [0u8; N];
    SystemRandom::new().fill(&mut b).map_err(|_| Fault::Random)?;
    Ok(b)
}

// ---- the key and its code ----------------------------------------------------------------

/// The customer's own key. Only the app ever has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Master(Secret);

const LETTERS: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
/// 32 bytes of key and 3 of check: 56 letters.
const CODE_LETTERS: usize = 56;

fn check(key: &[u8; 32]) -> [u8; 3] {
    let mut all = Zeroizing::new([0u8; 36]);
    all[..4].copy_from_slice(b"code");
    all[4..].copy_from_slice(key);
    let d = digest(&SHA256, &all[..]);
    [d.as_ref()[0], d.as_ref()[1], d.as_ref()[2]]
}

impl Master {
    pub fn new() -> Result<Master, Fault> {
        Ok(Master(Secret(random()?)))
    }

    /// The key as the customer writes it down: 56 letters and digits in groups of four.
    pub fn code(&self) -> Zeroizing<String> {
        let mut all = Zeroizing::new([0u8; 35]);
        all[..32].copy_from_slice(self.0.bytes());
        all[32..].copy_from_slice(&check(self.0.bytes()));
        let mut out = Zeroizing::new(String::with_capacity(CODE_LETTERS + CODE_LETTERS / 4));
        // Five bytes are eight letters, so 35 bytes are 56 letters with nothing left over.
        for (i, five) in all.chunks(5).enumerate() {
            let n = five.iter().fold(0u64, |n, b| n << 8 | u64::from(*b));
            for k in 0..8 {
                if (i * 8 + k) % 4 == 0 && i + k > 0 {
                    out.push('-');
                }
                out.push(LETTERS[(n >> (35 - 5 * k) & 31) as usize] as char);
            }
        }
        out
    }

    /// Back from the code as somebody typed it: in any case, with or without spaces and
    /// hyphens; 0, 1 and 8 are taken for the letters they look like.
    pub fn from_code(code: &str) -> Result<Master, Fault> {
        let mut bits = Zeroizing::new(Vec::with_capacity(CODE_LETTERS));
        for c in code.chars().filter(|c| !c.is_whitespace() && !matches!(c, '-' | '–' | '—')) {
            let c = match c.to_ascii_uppercase() {
                '0' => 'O',
                '1' => 'I',
                '8' => 'B',
                c => c,
            };
            let at = LETTERS.iter().position(|l| *l as char == c).ok_or(Fault::Code)?;
            if bits.len() == CODE_LETTERS {
                return Err(Fault::Code);
            }
            bits.push(at as u8);
        }
        if bits.len() != CODE_LETTERS {
            return Err(Fault::Code);
        }
        let mut all = Zeroizing::new([0u8; 35]);
        for (i, eight) in bits.chunks(8).enumerate() {
            let n = eight.iter().fold(0u64, |n, b| n << 5 | u64::from(*b));
            for k in 0..5 {
                all[i * 5 + k] = (n >> (32 - 8 * k)) as u8;
            }
        }
        let mut key = [0u8; 32];
        key.copy_from_slice(&all[..32]);
        let master = Master(Secret(key));
        key.zeroize();
        if check(master.0.bytes()) != all[32..] {
            return Err(Fault::Code);
        }
        Ok(master)
    }

    /// For the system's keychain; nowhere else.
    pub fn secret(&self) -> &Secret {
        &self.0
    }

    pub fn from_secret(s: Secret) -> Master {
        Master(s)
    }

    pub fn derive(&self, what: Use, member: &str, version: u32) -> Secret {
        let what = match what {
            Use::Disk => "disk",
            Use::Backup => "backup",
            Use::Ring => "ring",
        };
        expand(&[], self.0.bytes(), &format!("c2ly-vault/1/{what}/{member}/{version}"))
    }
}

fn expand(salt: &[u8], key: &[u8; 32], info: &str) -> Secret {
    let mut out = [0u8; 32];
    let prk = Salt::new(HKDF_SHA256, salt).extract(key);
    // Neither can fail: the length is the one of the algorithm.
    prk.expand(&[info.as_bytes()], HKDF_SHA256).expect("32 bytes").fill(&mut out).expect("32 bytes");
    let s = Secret(out);
    out.zeroize();
    s
}

fn aead(key: &Secret) -> LessSafeKey {
    LessSafeKey::new(UnboundKey::new(&AES_256_GCM, key.bytes()).expect("32 bytes"))
}

// ---- sealed files --------------------------------------------------------------------------

const MAGIC: &[u8; 8] = b"C2VAULT1";
const BLOCK: usize = 1 << 20;
const TAG: usize = 16;
const HEAD_MAX: usize = 1024;

/// What a sealed file says about itself, readable without a key and proven only with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Head {
    pub member: String,
    /// The version of the customer's key it is sealed under.
    pub version: u32,
    /// Its own name, to compare with what the server wrote down about the newest one.
    pub id: String,
}

/// A block's own number: its place, and whether it is the last. Each file has a key of its
/// own, so a number is never used twice under one key.
fn nonce(place: u64, last: bool) -> Nonce {
    let mut n = [0u8; 12];
    n[..8].copy_from_slice(&place.to_be_bytes());
    n[11] = u8::from(last);
    Nonce::assume_unique_for_key(n)
}

/// Fill `buf` as far as the source goes.
fn fill(r: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// Seal all of `from` into `to` with the customer's `Backup` key of `head.version`. An error
/// from `from` leaves a file without its last block: it never passes for a whole one.
pub fn seal(from: &mut impl Read, to: &mut impl Write, key: &Secret, head: &Head) -> Result<(), Fault> {
    let text = serde_json::to_vec(head).map_err(|e| Fault::Io(e.to_string()))?;
    if text.len() > HEAD_MAX {
        return Err(Fault::Io("the header is too long".into()));
    }
    let salt: [u8; 32] = random()?;
    let mut top = Vec::with_capacity(MAGIC.len() + 4 + text.len() + salt.len());
    top.extend_from_slice(MAGIC);
    top.extend_from_slice(&(text.len() as u32).to_be_bytes());
    top.extend_from_slice(&text);
    top.extend_from_slice(&salt);
    to.write_all(&top)?;
    let k = aead(&expand(&salt, key.bytes(), "c2ly-vault/1/file"));
    let (mut now, mut next) = (Zeroizing::new(vec![0u8; BLOCK]), Zeroizing::new(vec![0u8; BLOCK]));
    let mut have = fill(from, &mut now)?;
    let mut place = 0u64;
    loop {
        // The one after, to know whether this is the last.
        let coming = if have == BLOCK { fill(from, &mut next)? } else { 0 };
        let last = coming == 0;
        let tag = k.seal_in_place_separate_tag(nonce(place, last), Aad::from(&top), &mut now[..have]).map_err(|_| Fault::Io("sealing failed".into()))?;
        to.write_all(&now[..have])?;
        to.write_all(tag.as_ref())?;
        if last {
            return Ok(());
        }
        std::mem::swap(&mut now, &mut next);
        have = coming;
        place += 1;
    }
}

fn top_of(from: &mut impl Read) -> Result<(Head, Vec<u8>), Fault> {
    let mut start = [0u8; 12];
    if fill(from, &mut start)? != start.len() || &start[..8] != MAGIC {
        return Err(Fault::NotSealed);
    }
    let len = u32::from_be_bytes([start[8], start[9], start[10], start[11]]) as usize;
    if len > HEAD_MAX {
        return Err(Fault::NotSealed);
    }
    let mut rest = vec![0u8; len + 32];
    if fill(from, &mut rest)? != rest.len() {
        return Err(Fault::NotSealed);
    }
    let head = serde_json::from_slice(&rest[..len]).map_err(|_| Fault::NotSealed)?;
    let mut top = start.to_vec();
    top.extend_from_slice(&rest);
    Ok((head, top))
}

/// What a file says about itself, not proven: only to choose the key to try.
pub fn head_of(from: &mut impl Read) -> Result<Head, Fault> {
    Ok(top_of(from)?.0)
}

/// Open a sealed file into `to`. Each block goes out only once it is proven, but the whole is
/// proven only by `Ok`: whoever calls lays it aside and puts it in place after that.
/// `id`: the one that is wanted, as the server wrote it down; None takes any of this
/// customer's.
pub fn open(from: &mut impl Read, to: &mut impl Write, key: &Secret, member: &str, id: Option<&str>) -> Result<Head, Fault> {
    let (head, top) = top_of(from)?;
    if head.member != member || id.is_some_and(|i| i != head.id) {
        return Err(Fault::NotThisOne);
    }
    let salt = &top[top.len() - 32..];
    let k = aead(&expand(salt, key.bytes(), "c2ly-vault/1/file"));
    let (mut now, mut next) = (Zeroizing::new(vec![0u8; BLOCK + TAG]), Zeroizing::new(vec![0u8; BLOCK + TAG]));
    let mut have = fill(from, &mut now)?;
    let mut place = 0u64;
    loop {
        let coming = if have == now.len() { fill(from, &mut next)? } else { 0 };
        let last = coming == 0;
        let plain = k.open_in_place(nonce(place, last), Aad::from(&top), &mut now[..have]).map_err(|_| if place == 0 { Fault::KeyOrStart } else { Fault::From(place + 1) })?;
        to.write_all(plain)?;
        if last {
            return Ok(head);
        }
        std::mem::swap(&mut now, &mut next);
        have = coming;
        place += 1;
    }
}

// ---- the ring of earlier keys ----------------------------------------------------------------

/// The backup keys of every version before the current one, by version.
pub type Ring = BTreeMap<u32, Secret>;

const RING_MAX: usize = 1000;

fn ring_aad(member: &str, version: u32) -> Vec<u8> {
    format!("c2ly-vault/1/ring/{member}/{version}").into_bytes()
}

/// The ring for the version after `version`: the one there was, and this version's own key.
/// Refused when an earlier version is missing from it: its backups could never be opened again.
pub fn ring_for_next(old: &Master, member: &str, version: u32, ring: &Ring) -> Result<Ring, Fault> {
    if version == 0 || !ring.keys().copied().eq(1..version) {
        return Err(Fault::Ring);
    }
    let mut next = ring.clone();
    next.insert(version, old.derive(Use::Backup, member, version));
    Ok(next)
}

/// Seal a ring for the server to keep, under the key of `version`.
pub fn wrap(ring: &Ring, master: &Master, member: &str, version: u32) -> Result<Vec<u8>, Fault> {
    if ring.len() > RING_MAX {
        return Err(Fault::Ring);
    }
    let mut body = Zeroizing::new(Vec::with_capacity(ring.len() * 36 + TAG));
    for (v, k) in ring {
        body.extend_from_slice(&v.to_be_bytes());
        body.extend_from_slice(k.bytes());
    }
    let n: [u8; 12] = random()?;
    let tag = aead(&master.derive(Use::Ring, member, version))
        .seal_in_place_separate_tag(Nonce::assume_unique_for_key(n), Aad::from(ring_aad(member, version)), &mut body)
        .map_err(|_| Fault::Ring)?;
    let mut out = n.to_vec();
    out.extend_from_slice(&body);
    out.extend_from_slice(tag.as_ref());
    Ok(out)
}

/// Open the ring of `version`. It has to hold every earlier version, or it is refused.
pub fn unwrap(sealed: &[u8], master: &Master, member: &str, version: u32) -> Result<Ring, Fault> {
    if sealed.len() < 12 + TAG || sealed.len() > 12 + TAG + RING_MAX * 36 {
        return Err(Fault::Ring);
    }
    let mut n = [0u8; 12];
    n.copy_from_slice(&sealed[..12]);
    let mut body = Zeroizing::new(sealed[12..].to_vec());
    let plain = aead(&master.derive(Use::Ring, member, version))
        .open_in_place(Nonce::assume_unique_for_key(n), Aad::from(ring_aad(member, version)), &mut body)
        .map_err(|_| Fault::Ring)?;
    if plain.len() % 36 != 0 {
        return Err(Fault::Ring);
    }
    let mut ring = Ring::new();
    for one in plain.chunks(36) {
        let mut k = [0u8; 32];
        k.copy_from_slice(&one[4..]);
        ring.insert(u32::from_be_bytes([one[0], one[1], one[2], one[3]]), Secret(k));
        k.zeroize();
    }
    if ring.len() * 36 != plain.len() || !ring.keys().copied().eq(1..version) {
        return Err(Fault::Ring);
    }
    Ok(ring)
}

/// The app's look at the ring as it came back from the server, before the change of code goes
/// through: the server cannot tell a ring with a key missing, only the app can.
pub fn ring_is(sealed: &[u8], master: &Master, member: &str, version: u32, wanted: &Ring) -> bool {
    unwrap(sealed, master, member, version).is_ok_and(|r| r == *wanted)
}

/// The key of a backup sealed under `version`, for whoever holds the key of `current`.
pub fn backup_key(master: &Master, member: &str, current: u32, ring: &Ring, version: u32) -> Option<Secret> {
    if version == current {
        return Some(master.derive(Use::Backup, member, version));
    }
    ring.get(&version).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: &str = "m-aaaa";

    fn head(id: &str) -> Head {
        Head { member: M.into(), version: 1, id: id.into() }
    }
    fn sealed(body: &[u8], key: &Secret, id: &str) -> Vec<u8> {
        let mut out = vec![];
        seal(&mut &body[..], &mut out, key, &head(id)).unwrap();
        out
    }
    fn opened(file: &[u8], key: &Secret) -> Result<Vec<u8>, Fault> {
        let mut out = vec![];
        open(&mut &file[..], &mut out, key, M, None).map(|_| out)
    }
    /// Bytes that differ from block to block.
    fn body(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 + (i >> 20) * 13 + 5) as u8).collect()
    }

    #[test]
    fn the_code_is_the_key_and_a_slip_is_found() {
        let m = Master::new().unwrap();
        let code = m.code();
        assert_eq!(code.len(), 56 + 13);
        assert!(code.split('-').all(|g| g.len() == 4), "{}", code.len());
        assert_eq!(Master::from_code(&code).unwrap(), m);
        let typed = code.to_lowercase().replace('-', " ").replace('o', "0").replace('i', "1").replace('b', "8");
        assert_eq!(Master::from_code(&typed).unwrap(), m);
        // Every letter of this code taken for every other one.
        let bare: Vec<char> = code.chars().filter(|c| *c != '-').collect();
        for i in 0..bare.len() {
            for l in LETTERS.iter().map(|l| *l as char).filter(|l| *l != bare[i]) {
                let mut wrong = bare.clone();
                wrong[i] = l;
                assert_eq!(Master::from_code(&wrong.iter().collect::<String>()), Err(Fault::Code));
            }
        }
        for bad in ["", "ABCD", &code[..code.len() - 1], &format!("{}A", *code), &code.replace(&code[..1], "9"), "é"] {
            assert_eq!(Master::from_code(bad), Err(Fault::Code));
        }
        assert_eq!(format!("{m:?}"), "Master(Secret(..))", "never in a log");
    }

    /// Fixed for good: a change here would lock every customer out of their data. The values
    /// were made with another implementation (Python's hashlib and hmac).
    #[test]
    fn keys_and_codes_are_what_they_always_were() {
        let m = Master::from_secret(Secret::of(std::array::from_fn(|i| i as u8)));
        let hex = |s: &Secret| s.bytes().iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(*m.code(), "AAAQ-EAYE-AUDA-OCAJ-BIFQ-YDIO-B4IB-CEQT-CQKR-MFYY-DENB-WHA5-DYPT-5LMC");
        assert_eq!(hex(&m.derive(Use::Disk, M, 1)), "ec687f0e298b81727f99c16d31c5b593058942bbbbf3d2b9344ac3749bf0c9ac");
        assert_eq!(hex(&m.derive(Use::Backup, M, 1)), "435cb8c90af291b08fb0e064c7db669df4a6fc2b87c275cae83ad70102f8c502");
        assert_eq!(hex(&m.derive(Use::Ring, M, 2)), "4e953407bf84798f4c43c4906c4b59610d8176fde84153996722ce72f01bdc6e");
        let text = "43325641554c54310000002c7b226d656d626572223a226d2d61616161222c2276657273696f6e223a312c226964223a226669786564227d6465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f80818283f24f04db278733651c8345a9c3dd718bd10a294dd822652af0088bc85a1e";
        let file: Vec<u8> = (0..text.len() / 2).map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).unwrap()).collect();
        assert_eq!(opened(&file, &m.derive(Use::Backup, M, 1)).unwrap(), b"made elsewhere");
    }

    #[test]
    fn every_use_customer_and_version_has_a_key_of_its_own() {
        let m = Master::new().unwrap();
        let mut all = vec![];
        for u in [Use::Disk, Use::Backup, Use::Ring] {
            for who in [M, "m-bbbb"] {
                for v in [1, 2, 12] {
                    all.push(*m.derive(u, who, v).bytes());
                }
            }
        }
        all.push(*m.secret().bytes());
        let n = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), n);
    }

    #[test]
    fn a_sealed_file_comes_back_whole_at_every_length() {
        let key = Master::new().unwrap().derive(Use::Backup, M, 1);
        for n in [0, 1, BLOCK - 1, BLOCK, BLOCK + 1, 2 * BLOCK, 3 * BLOCK + 17] {
            let b = body(n);
            let f = sealed(&b, &key, "one");
            assert!(opened(&f, &key).unwrap() == b, "{n}");
            assert_eq!(head_of(&mut &f[..]).unwrap(), head("one"));
        }
        assert_ne!(sealed(b"same", &key, "one"), sealed(b"same", &key, "one"), "two files never share a key");
        // A source that gives little at a time makes the same file.
        struct Slow<'a>(&'a [u8]);
        impl Read for Slow<'_> {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                let n = b.len().min(60_001);
                self.0.read(&mut b[..n])
            }
        }
        let (b, mut f) = (body(2 * BLOCK + 9), vec![]);
        seal(&mut Slow(&b), &mut f, &key, &head("slow")).unwrap();
        let mut out = vec![];
        open(&mut Slow(&f), &mut out, &key, M, Some("slow")).unwrap();
        assert!(out == b);
    }

    #[test]
    fn whatever_is_done_to_the_file_is_found_and_the_place_named() {
        let key = Master::new().unwrap().derive(Use::Backup, M, 1);
        let b = body(5 * BLOCK + 100);
        let (f, other) = (sealed(&b, &key, "one"), sealed(&body(5 * BLOCK + 100), &key, "two"));
        let start = 12 + serde_json::to_vec(&head("one")).unwrap().len() + 32;
        let step = BLOCK + TAG;
        let at = |i: usize| start + i * step;
        let part = |a: usize, z: usize| f[at(a)..at(z).min(f.len())].to_vec();
        let flip = |i: usize| {
            let mut g = f.clone();
            g[i] ^= 1;
            g
        };
        let cases: Vec<(&str, Vec<u8>, Fault)> = vec![
            ("a byte in the third block", flip(at(2) + 9), Fault::From(3)),
            ("a byte of its tag", flip(at(3) - 1), Fault::From(3)),
            ("a stretch of zeros", [&f[..at(1)], &vec![0; step][..], &f[at(2)..]].concat(), Fault::From(2)),
            ("cut at the edge of a block", f[..at(4)].to_vec(), Fault::From(4)),
            ("cut inside a block", f[..at(4) + 50].to_vec(), Fault::From(5)),
            ("the last byte gone", f[..f.len() - 1].to_vec(), Fault::From(6)),
            ("only the header left", f[..start].to_vec(), Fault::KeyOrStart),
            ("two blocks swapped", [&f[..at(1)], &part(2, 3)[..], &part(1, 2)[..], &f[at(3)..]].concat(), Fault::From(2)),
            ("a block missing", [&f[..at(2)], &f[at(3)..]].concat(), Fault::From(3)),
            ("a block twice", [&f[..at(2)], &part(1, 2)[..], &f[at(2)..]].concat(), Fault::From(3)),
            ("the end of another file", [&f[..at(3)], &other[at(3)..]].concat(), Fault::From(4)),
            ("something after the end", [&f[..], &[7; 40][..]].concat(), Fault::From(6)),
            ("a byte of the salt", flip(start - 1), Fault::KeyOrStart),
            ("nothing", vec![], Fault::NotSealed),
            ("the header cut", f[..start - 5].to_vec(), Fault::NotSealed),
            ("another kind of file", body(4000), Fault::NotSealed),
        ];
        for (what, g, want) in cases {
            assert_eq!(opened(&g, &key).err(), Some(want), "{what}");
        }
        // The header says who and which: changed, it does not open either.
        let text = String::from_utf8_lossy(&f[12..start - 32]).to_string();
        for (from, to, want) in [(r#""version":1"#, r#""version":2"#, Fault::KeyOrStart), (r#""id":"one""#, r#""id":"two""#, Fault::KeyOrStart), (M, "m-bbbb", Fault::NotThisOne)] {
            let g = [&f[..12], text.replace(from, to).as_bytes(), &f[start - 32..]].concat();
            assert_eq!(opened(&g, &key).err(), Some(want), "{to}");
        }
        let (mut out, theirs) = (vec![], text.replace(M, "m-bbbb"));
        let g = [&f[..12], theirs.as_bytes(), &f[start - 32..]].concat();
        assert_eq!(open(&mut &g[..], &mut out, &key, "m-bbbb", None).err(), Some(Fault::KeyOrStart), "relabelled for somebody else");
        assert_eq!(open(&mut &f[..], &mut out, &key, M, Some("two")).err(), Some(Fault::NotThisOne), "an older one in place of the newest");
        assert!(out.is_empty());
        let long = [&MAGIC[..], &u32::MAX.to_be_bytes()[..], &[0; 99][..]].concat();
        assert_eq!(opened(&long, &key).err(), Some(Fault::NotSealed));
        assert_eq!(opened(&f, &Master::new().unwrap().derive(Use::Backup, M, 1)).err(), Some(Fault::KeyOrStart));
    }

    #[test]
    fn a_failing_disk_is_not_called_damage_and_leaves_no_whole_file() {
        struct Breaks(usize);
        impl Read for Breaks {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                if self.0 == 0 {
                    return Err(std::io::Error::other("the disk"));
                }
                let n = b.len().min(self.0);
                b[..n].fill(1);
                self.0 -= n;
                Ok(n)
            }
        }
        let key = Master::new().unwrap().derive(Use::Backup, M, 1);
        for n in [10, BLOCK, 2 * BLOCK + 5] {
            let mut f = vec![];
            assert!(matches!(seal(&mut Breaks(n), &mut f, &key, &head("x")), Err(Fault::Io(_))));
            assert!(opened(&f, &key).is_err(), "{n}");
        }
        let f = sealed(&body(2 * BLOCK), &key, "x");
        let mut from = (&f[..BLOCK + 500]).chain(Breaks(0));
        assert!(matches!(open(&mut from, &mut vec![], &key, M, None), Err(Fault::Io(_))));
    }

    #[test]
    fn the_newest_code_opens_every_earlier_backup() {
        let keys: Vec<Master> = (0..4).map(|_| Master::new().unwrap()).collect();
        let files: Vec<Vec<u8>> = keys
            .iter()
            .enumerate()
            .map(|(i, k)| {
                let v = i as u32 + 1;
                let mut out = vec![];
                seal(&mut format!("version {v}").as_bytes(), &mut out, &k.derive(Use::Backup, M, v), &Head { member: M.into(), version: v, id: v.to_string() }).unwrap();
                out
            })
            .collect();
        let mut kept = wrap(&Ring::new(), &keys[0], M, 1).unwrap();
        for v in 1..4u32 {
            // As the app does it: from the ring the server keeps.
            let ring = unwrap(&kept, &keys[v as usize - 1], M, v).unwrap();
            let next = ring_for_next(&keys[v as usize - 1], M, v, &ring).unwrap();
            kept = wrap(&next, &keys[v as usize], M, v + 1).unwrap();
            assert!(ring_is(&kept, &keys[v as usize], M, v + 1, &next));
        }
        // Only the last code and what the server keeps.
        let last = Master::from_code(&keys[3].code()).unwrap();
        let got = unwrap(&kept, &last, M, 4).unwrap();
        for f in &files {
            let v = head_of(&mut &f[..]).unwrap().version;
            let mut out = vec![];
            open(&mut &f[..], &mut out, &backup_key(&last, M, 4, &got, v).unwrap(), M, None).unwrap();
            assert_eq!(out, format!("version {v}").as_bytes());
        }
        assert_eq!(backup_key(&last, M, 4, &got, 9), None);
        // An old code does not open the new ring, nor does the ring open as another's or as
        // another version; a byte changed is found.
        assert_eq!(unwrap(&kept, &keys[2], M, 4), Err(Fault::Ring));
        assert_eq!(unwrap(&kept, &last, "m-bbbb", 4), Err(Fault::Ring));
        assert_eq!(unwrap(&kept, &last, M, 3), Err(Fault::Ring));
        let mut bent = kept.clone();
        bent[20] ^= 1;
        assert_eq!(unwrap(&bent, &last, M, 4), Err(Fault::Ring));
        assert_eq!(unwrap(&[], &last, M, 4), Err(Fault::Ring));
    }

    #[test]
    fn a_ring_with_a_version_missing_is_refused() {
        let (a, b) = (Master::new().unwrap(), Master::new().unwrap());
        let one = ring_for_next(&a, M, 1, &Ring::new()).unwrap();
        assert_eq!(ring_for_next(&a, M, 2, &Ring::new()), Err(Fault::Ring), "version 1 is not in it");
        assert_eq!(ring_for_next(&a, M, 0, &Ring::new()), Err(Fault::Ring));
        // Sealed properly, but short: the server cannot tell; the app does.
        let short = wrap(&Ring::new(), &b, M, 2).unwrap();
        assert_eq!(unwrap(&short, &b, M, 2), Err(Fault::Ring));
        assert!(!ring_is(&short, &b, M, 2, &one));
        // All versions there, one key wrong.
        let wrong = Ring::from([(1, Secret::of([9; 32]))]);
        assert!(!ring_is(&wrap(&wrong, &b, M, 2).unwrap(), &b, M, 2, &one));
        assert!(ring_is(&wrap(&one, &b, M, 2).unwrap(), &b, M, 2, &one));
    }
}
