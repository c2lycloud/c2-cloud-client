//! Text files as Windows leaves them: a UTF-8 byte-order mark (Notepad, PowerShell's
//! `-Encoding UTF8`), UTF-16 (PowerShell 5's `>` and `Out-File`), or the "ANSI" code
//! page of the machine that wrote it: GBK on Chinese Windows, Windows-1252 on French
//! (Notepad's "ANSI", Excel's CSV). The agent reads and
//! edits the text without the mark, and a file goes back in the encoding it came in,
//! so an edit never turns a file's encoding into something its tools no longer read.
//! Writes wait a moment for a file another program holds open (Windows refuses them
//! while, say, an editor has it mapped).

use anyhow::{anyhow, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enc {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    /// Chinese Windows' code page (936).
    Gbk,
    /// Western Windows' code page (French, English).
    Win1252,
}

/// The text of a file's bytes, and how they were encoded.
pub fn decode(bytes: &[u8]) -> Result<(String, Enc)> {
    let utf16 = |rest: &[u8], le: bool| -> Result<String> {
        if rest.len() % 2 != 0 {
            return Err(anyhow!("not a text file (odd-length UTF-16)"));
        }
        let units = rest.chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) });
        char::decode_utf16(units).collect::<Result<String, _>>().map_err(|_| anyhow!("not a text file (invalid UTF-16)"))
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => Ok((String::from_utf8(rest.to_vec()).map_err(|_| anyhow!("not a text file (invalid UTF-8)"))?, Enc::Utf8Bom)),
        [0xFF, 0xFE, rest @ ..] => Ok((utf16(rest, true)?, Enc::Utf16Le)),
        [0xFE, 0xFF, rest @ ..] => Ok((utf16(rest, false)?, Enc::Utf16Be)),
        _ => match String::from_utf8(bytes.to_vec()) {
            Ok(t) => Ok((t, Enc::Utf8)),
            Err(_) => legacy(bytes).ok_or_else(|| anyhow!("not a text file (not UTF-8, GBK or Windows-1252); use read_bytes for binary files")),
        },
    }
}

/// Text in a Windows "ANSI" code page, when it is text at all (no NUL or other stray
/// control bytes). Chinese is told from French by its bytes: GBK's common characters
/// are pairs of bytes both from A1 to FE, where an accented French letter is one high
/// byte between plain ones ("crème": e8 6d). Mostly such pairs: GBK; else Windows-1252.
fn legacy(bytes: &[u8]) -> Option<(String, Enc)> {
    if bytes.iter().any(|&b| b == 0 || (b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0c))) {
        return None;
    }
    let hi = |b: u8| (0xA1..=0xFE).contains(&b);
    let (mut pairs, mut lone, mut i) = (0usize, 0usize, 0);
    while i < bytes.len() {
        if bytes[i] < 0x80 {
            i += 1;
        } else if i + 1 < bytes.len() && hi(bytes[i]) && hi(bytes[i + 1]) {
            pairs += 1;
            i += 2;
        } else {
            lone += 1;
            i += 1;
        }
    }
    if pairs > 0 && lone * 10 <= pairs {
        if let Some(t) = encoding_rs::GBK.decode_without_bom_handling_and_without_replacement(bytes) {
            return Some((t.into_owned(), Enc::Gbk));
        }
    }
    Some((encoding_rs::WINDOWS_1252.decode_without_bom_handling(bytes).0.into_owned(), Enc::Win1252))
}

/// `text` in `enc`, mark included.
pub fn encode(text: &str, enc: Enc) -> Vec<u8> {
    match enc {
        Enc::Utf8 => text.as_bytes().to_vec(),
        Enc::Utf8Bom => [&[0xEF, 0xBB, 0xBF][..], text.as_bytes()].concat(),
        Enc::Utf16Le => [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect(),
        Enc::Utf16Be => [0xFE, 0xFF].into_iter().chain(text.encode_utf16().flat_map(u16::to_be_bytes)).collect(),
        // Text GBK cannot hold (an emoji, some rare characters) is not mangled into
        // entities: the file becomes UTF-8 with a BOM, which Windows tools read too.
        Enc::Gbk => match encoding_rs::GBK.encode(text) {
            (b, _, false) => b.into_owned(),
            (_, _, true) => encode(text, Enc::Utf8Bom),
        },
        Enc::Win1252 => match encoding_rs::WINDOWS_1252.encode(text) {
            (b, _, false) => b.into_owned(),
            (_, _, true) => encode(text, Enc::Utf8Bom),
        },
    }
}

/// Windows' answers for a file another program holds: in use (32), locked (33), mapped
/// into memory (1224).
#[cfg(windows)]
fn held(e: &std::io::Error) -> bool {
    matches!(e.raw_os_error(), Some(32 | 33 | 1224))
}
#[cfg(not(windows))]
fn held(_: &std::io::Error) -> bool {
    false
}

/// How often, and how long apart, a write to a held file is tried again.
const HELD_TRIES: u64 = 6;
const HELD_PAUSE_MS: u64 = 250;

/// Write a file, trying again for a moment while another program holds it; then say
/// so plainly instead of the system's riddle.
pub async fn write(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    let mut tries = 0;
    loop {
        match tokio::fs::write(path, bytes).await {
            Ok(()) => return Ok(()),
            Err(e) if held(&e) && tries + 1 < HELD_TRIES => {
                tries += 1;
                tokio::time::sleep(std::time::Duration::from_millis(HELD_PAUSE_MS * tries)).await;
            }
            Err(e) if held(&e) => {
                return Err(anyhow!(
                    "{} is open in another program, which keeps it from being changed ({e}); ask the user to close it there \
                     (or stop that program), then try again — or write the result to a new file",
                    path.display()
                ))
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// A text file's contents and encoding.
pub async fn read(path: &std::path::Path) -> Result<(String, Enc)> {
    decode(&tokio::fs::read(path).await?)
}

/// The encoding an existing file is in (plain UTF-8 for a new or unreadable one).
pub async fn enc_of(path: &std::path::Path) -> Enc {
    match tokio::fs::read(path).await {
        Ok(b) => decode(&b).map(|d| d.1).unwrap_or(Enc::Utf8),
        Err(_) => Enc::Utf8,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_encoding_round_trips_without_the_mark_in_the_text() {
        for enc in [Enc::Utf8, Enc::Utf8Bom, Enc::Utf16Le, Enc::Utf16Be] {
            let bytes = encode("Bonjour 幸福\r\n", enc);
            let (text, got) = decode(&bytes).unwrap();
            assert_eq!((text.as_str(), got), ("Bonjour 幸福\r\n", enc));
            assert!(!text.starts_with('\u{feff}'));
        }
        assert_eq!(&encode("a", Enc::Utf8Bom)[..3], &[0xEF, 0xBB, 0xBF]);
        assert!(decode(&[0x00, 0xFF, 0x80]).is_err());
    }

    #[test]
    fn gbk_files_are_read_and_written_back_in_gbk() {
        let (bytes, _, _) = encoding_rs::GBK.encode("发票,金额\r\n幸福餐厅,12.5\r\n");
        let (text, enc) = decode(&bytes).unwrap();
        assert_eq!((text.as_str(), enc), ("发票,金额\r\n幸福餐厅,12.5\r\n", Enc::Gbk));
        assert_eq!(encode(&text, Enc::Gbk), bytes.into_owned());
        // What GBK cannot hold goes back as UTF-8 with a BOM rather than mangled.
        assert_eq!(&encode("好 😀", Enc::Gbk)[..3], &[0xEF, 0xBB, 0xBF]);
        // French "ANSI" is not taken for Chinese, and goes back as it came.
        let (fr, _, _) = encoding_rs::WINDOWS_1252.encode("Crème brûlée;12,50 €\r\n");
        let (text, enc) = decode(&fr).unwrap();
        assert_eq!((text.as_str(), enc), ("Crème brûlée;12,50 €\r\n", Enc::Win1252));
        assert_eq!(encode(&text, Enc::Win1252), fr.into_owned());
        // Binary is still not text.
        assert!(decode(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00]).is_err());
    }
}
