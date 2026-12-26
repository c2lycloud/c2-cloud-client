//! Stateful terminal output filter for `c2ly-client term`.
//!
//! Claude Code runs inside a cloud container and streams raw PTY bytes (`term_out`) to
//! the user's local terminal emulator. A strict allowlist filter protects the local
//! terminal from escape-sequence attacks (clipboard hijack via OSC 52, iTerm2 file
//! transfer / proprietary commands via OSC 1337, hyperlink spoofing via OSC 8, cwd
//! spoofing via OSC 7, DCS/APC/PM/SOS payloads including DECRQSS, and terminal
//! write-back queries such as DSR/CPR, DA, XTWINOPS, XTVERSION, DECRQM, DECID, and ENQ)
//! while preserving colors, cursor movement, clear/scroll, alternate screen, bracketed
//! paste, mouse tracking, synchronized output, UTF-8 text, and sanitized window titles.
//!
//! Because `term_out` chunks can split any escape sequence or UTF-8 character across
//! arbitrary byte boundaries, this filter is a byte-by-byte streaming state machine.

const MAX_CSI_LEN: usize = 256;
const MAX_OSC_LEN: usize = 4096;
const MAX_TITLE_CHARS: usize = 80;

/// Safe DEC private modes (`CSI ? <mode> h` / `l`) needed by full-screen TUIs such as
/// Claude Code / Ink.
const ALLOWED_DEC_PRIVATE_MODES: &[u32] = &[
    1,    // DECCKM: application cursor keys
    7,    // DECAWM: auto-wrap
    12,   // blinking cursor
    25,   // DECTCEM: show/hide cursor
    47,   // alternate screen
    1000, // X11 mouse click reporting
    1002, // cell motion mouse tracking
    1003, // all motion mouse tracking
    1004, // focus in/out events
    1005, // UTF-8 mouse mode
    1006, // SGR extended mouse coordinates
    1015, // URXVT mouse mode
    1047, // alternate screen
    1048, // save/restore cursor
    1049, // alternate screen + save/restore cursor
    2004, // bracketed paste mode
    2026, // synchronized output (BSU/ESU)
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Ground,
    /// Saw `0x1B` (ESC).
    Esc,
    /// Saw `ESC (`, `ESC )`, `ESC *`, or `ESC +`; waiting for 1 charset byte.
    EscCharset(u8),
    /// Inside `CSI` (`ESC [`), collecting parameter + intermediate bytes.
    Csi {
        buf: Vec<u8>,
        overflow: bool,
    },
    /// Inside `OSC` (`ESC ]`), collecting until BEL (`0x07`) or ST (`ESC \`).
    Osc {
        buf: Vec<u8>,
        saw_esc: bool,
        overflow: bool,
    },
    /// Discarding a string-terminated sequence (`DCS`, `APC`, `PM`, `SOS`) until ST or BEL.
    DropString {
        saw_esc: bool,
    },
}

/// Stateful streaming ANSI/VT control-character filter.
#[derive(Debug, Clone)]
pub struct TermFilter {
    state: State,
    /// Partial UTF-8 multi-byte sequence buffered across chunk boundaries.
    utf8_buf: [u8; 4],
    utf8_len: usize,
    utf8_need: usize,
}

impl Default for TermFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl TermFilter {
    pub fn new() -> Self {
        Self {
            state: State::Ground,
            utf8_buf: [0; 4],
            utf8_len: 0,
            utf8_need: 0,
        }
    }

    /// Feed a raw byte slice from `term_out` and return the safe bytes to write to stdout.
    pub fn feed(&mut self, input: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(input.len());
        for &b in input {
            self.step(b, &mut out);
        }
        out
    }

    fn reset_utf8(&mut self) {
        self.utf8_len = 0;
        self.utf8_need = 0;
    }

    fn step(&mut self, b: u8, out: &mut Vec<u8>) {
        match &mut self.state {
            State::Ground => self.step_ground(b, out),
            State::Esc => self.step_esc(b, out),
            State::EscCharset(prefix) => {
                let p = *prefix;
                self.state = State::Ground;
                // Only allow standard ASCII ('B') and DEC line-drawing ('0') charsets.
                if (p == b'(' || p == b')') && (b == b'B' || b == b'0') {
                    out.push(0x1B);
                    out.push(p);
                    out.push(b);
                }
            }
            State::Csi { buf, overflow } => {
                if (0x40..=0x7E).contains(&b) {
                    let overflowed = *overflow;
                    let params = std::mem::take(buf);
                    self.state = State::Ground;
                    if !overflowed {
                        emit_allowed_csi(&params, b, out);
                    }
                } else if (0x20..=0x3F).contains(&b) {
                    if !*overflow {
                        if buf.len() < MAX_CSI_LEN {
                            buf.push(b);
                        } else {
                            *overflow = true;
                            buf.clear();
                        }
                    }
                } else if b == 0x1B {
                    self.state = State::Esc;
                } else if b == 0x18 || b == 0x1A {
                    self.state = State::Ground;
                }
            }
            State::Osc { buf, saw_esc, overflow } => {
                if *saw_esc {
                    *saw_esc = false;
                    if b == b'\\' {
                        let overflowed = *overflow;
                        let payload = std::mem::take(buf);
                        self.state = State::Ground;
                        if !overflowed {
                            emit_allowed_osc(&payload, out);
                        }
                        return;
                    }
                    self.state = State::Esc;
                    self.step_esc(b, out);
                    return;
                }
                if b == 0x07 {
                    let overflowed = *overflow;
                    let payload = std::mem::take(buf);
                    self.state = State::Ground;
                    if !overflowed {
                        emit_allowed_osc(&payload, out);
                    }
                } else if b == 0x1B {
                    *saw_esc = true;
                } else if b == 0x18 || b == 0x1A {
                    self.state = State::Ground;
                } else if !*overflow {
                    if buf.len() < MAX_OSC_LEN {
                        buf.push(b);
                    } else {
                        *overflow = true;
                        buf.clear();
                    }
                }
            }
            State::DropString { saw_esc } => {
                if *saw_esc {
                    *saw_esc = false;
                    if b == b'\\' {
                        self.state = State::Ground;
                        return;
                    }
                    if b == 0x1B {
                        *saw_esc = true;
                        return;
                    }
                    return;
                }
                if b == 0x07 || b == 0x18 || b == 0x1A {
                    self.state = State::Ground;
                } else if b == 0x1B {
                    *saw_esc = true;
                }
            }
        }
    }

    fn step_ground(&mut self, b: u8, out: &mut Vec<u8>) {
        if self.utf8_need > 0 {
            if (0x80..=0xBF).contains(&b) {
                self.utf8_buf[self.utf8_len] = b;
                self.utf8_len += 1;
                if self.utf8_len == self.utf8_need {
                    let slice = &self.utf8_buf[..self.utf8_len];
                    if let Ok(s) = std::str::from_utf8(slice) {
                        if let Some(ch) = s.chars().next() {
                            // Drop UTF-8 encoded C1 controls (U+0080..=U+009F).
                            if !(('\u{0080}'..='\u{009F}').contains(&ch)) {
                                out.extend_from_slice(slice);
                            }
                        }
                    }
                    self.reset_utf8();
                }
                return;
            } else {
                self.reset_utf8();
            }
        }

        match b {
            0x1B => {
                self.state = State::Esc;
            }
            // Safe C0 formatting controls only (BS, HT, LF, VT, FF, CR).
            // All other C0 controls (NUL 0x00, ENQ 0x05, BEL 0x07, SO/SI 0x0E/0x0F, etc.)
            // are dropped.
            0x08..=0x0D => {
                out.push(b);
            }
            0x20..=0x7E => {
                out.push(b);
            }
            0xC2..=0xDF => {
                self.utf8_buf[0] = b;
                self.utf8_len = 1;
                self.utf8_need = 2;
            }
            0xE0..=0xEF => {
                self.utf8_buf[0] = b;
                self.utf8_len = 1;
                self.utf8_need = 3;
            }
            0xF0..=0xF4 => {
                self.utf8_buf[0] = b;
                self.utf8_len = 1;
                self.utf8_need = 4;
            }
            // Raw 8-bit C1 string introducers (DCS/SOS/OSC/PM/APC): consume payload.
            0x90 | 0x98 | 0x9D | 0x9E | 0x9F => {
                self.state = State::DropString { saw_esc: false };
            }
            // Raw 8-bit C1 CSI: consume and drop.
            0x9B => {
                self.state = State::Csi {
                    buf: Vec::new(),
                    overflow: true,
                };
            }
            _ => {}
        }
    }

    fn step_esc(&mut self, b: u8, out: &mut Vec<u8>) {
        match b {
            b'[' => {
                self.state = State::Csi {
                    buf: Vec::new(),
                    overflow: false,
                };
            }
            b']' => {
                self.state = State::Osc {
                    buf: Vec::new(),
                    saw_esc: false,
                    overflow: false,
                };
            }
            // DCS (P), APC (_), PM (^), SOS (X): stream-discard until ST/BEL.
            b'P' | b'_' | b'^' | b'X' => {
                self.state = State::DropString { saw_esc: false };
            }
            b'(' | b')' | b'*' | b'+' => {
                self.state = State::EscCharset(b);
            }
            // Safe 2-byte ESC cursor/scroll/keypad sequences (explicitly excludes 'Z' DECID).
            b'7' | b'8' | b'D' | b'E' | b'M' | b'=' | b'>' => {
                self.state = State::Ground;
                out.push(0x1B);
                out.push(b);
            }
            0x1B => {
                self.state = State::Esc;
            }
            _ => {
                self.state = State::Ground;
            }
        }
    }
}

/// Emit `CSI <params> <final_byte>` only if it is on the strict allowlist.
fn emit_allowed_csi(params: &[u8], final_byte: u8, out: &mut Vec<u8>) {
    // 1. SGR (colors/attributes): `CSI <digits/;/ :> m`.
    if final_byte == b'm' {
        if params.iter().all(|c| c.is_ascii_digit() || *c == b';' || *c == b':') {
            emit_csi(params, final_byte, out);
        }
        return;
    }

    // 2. Cursor style (DECSCUSR): `CSI [0..=6] SP q`.
    if final_byte == b'q' {
        if let Some(num_part) = params.strip_suffix(b" ") {
            let valid = num_part.is_empty()
                || (num_part.len() == 1 && (b'0'..=b'6').contains(&num_part[0]));
            if valid {
                emit_csi(params, final_byte, out);
            }
        }
        return;
    }

    // 3. DEC private mode set/reset (`CSI ? <num>[;<num>...] h` or `l`).
    if (final_byte == b'h' || final_byte == b'l') && params.starts_with(b"?") {
        let rest = &params[1..];
        if rest.is_empty() || !rest.iter().all(|c| c.is_ascii_digit() || *c == b';') {
            return;
        }
        let mut kept = Vec::new();
        for part in rest.split(|&c| c == b';') {
            if let Ok(s) = std::str::from_utf8(part) {
                if let Ok(num) = s.parse::<u32>() {
                    if ALLOWED_DEC_PRIVATE_MODES.contains(&num) {
                        kept.push(num);
                    }
                }
            }
        }
        if !kept.is_empty() {
            out.extend_from_slice(b"\x1b[?");
            for (i, num) in kept.iter().enumerate() {
                if i > 0 {
                    out.push(b';');
                }
                out.extend_from_slice(num.to_string().as_bytes());
            }
            out.push(final_byte);
        }
        return;
    }

    // 4. Standard cursor movement, erase, insert/delete, scroll region.
    //    Explicitly excludes `n` (DSR/CPR), `c` (DA), `t` (XTWINOPS), `p` (DECRQM),
    //    `i` (media copy), `?u` (Kitty keyboard query), etc.
    let is_plain_numeric = params.iter().all(|c| c.is_ascii_digit() || *c == b';');
    if !is_plain_numeric {
        return;
    }
    match final_byte {
        b'A' | b'B' | b'C' | b'D' | b'E' | b'F' | b'G' | b'H' | b'f' | b'd' | b's' | b'u'
        | b'J' | b'K' | b'X' | b'L' | b'M' | b'P' | b'@' | b'S' | b'T' | b'r' => {
            emit_csi(params, final_byte, out);
        }
        _ => {}
    }
}

fn emit_csi(params: &[u8], final_byte: u8, out: &mut Vec<u8>) {
    out.push(0x1B);
    out.push(b'[');
    out.extend_from_slice(params);
    out.push(final_byte);
}

/// Positive allowlist for characters permitted inside OSC 0/2 window titles.
///
/// Rejects all control characters (`Cc`), Unicode line/paragraph separators (`Zl`/`Zp`:
/// U+2028, U+2029), all Unicode Format characters (`Cf`, including U+061C Arabic Letter
/// Mark, zero-width & BiDi override/isolate controls U+200B..=U+200F, U+202A..=U+202E,
/// U+2060..=U+206F, U+FEFF, U+E0000..=U+E007F tags, etc.), and Unicode noncharacters.
fn is_safe_title_char(c: char) -> bool {
    if c.is_control() {
        return false;
    }
    let u = c as u32;
    // Line Separator (Zl) and Paragraph Separator (Zp).
    if u == 0x2028 || u == 0x2029 {
        return false;
    }
    // Complete Unicode General Category `Cf` (Format) ranges + deprecated Mongolian vowel sep.
    let is_cf = matches!(
        u,
        0x00AD
            | 0x0600..=0x0605
            | 0x061C
            | 0x06DD
            | 0x070F
            | 0x0890..=0x0891
            | 0x08E2
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x206F
            | 0xFEFF
            | 0xFFF9..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0000..=0xE007F
    );
    if is_cf {
        return false;
    }
    // Unicode noncharacters.
    if (0xFDD0..=0xFDEF).contains(&u) || (u & 0xFFFF) >= 0xFFFE {
        return false;
    }
    // Allow plain ASCII space and all remaining visible (non-whitespace) characters.
    c == ' ' || !c.is_whitespace()
}

/// Emit `OSC` only for window title (`OSC 0` and `OSC 2`), sanitized to visible text and
/// truncated to `MAX_TITLE_CHARS`. All other OSCs (52 clipboard, 7 cwd, 8 hyperlinks,
/// 1337 iTerm2, 10/11/12 color queries, etc.) are dropped.
fn emit_allowed_osc(payload: &[u8], out: &mut Vec<u8>) {
    let Some(semi) = payload.iter().position(|&b| b == b';') else {
        return;
    };
    let ps = &payload[..semi];
    if ps != b"0" && ps != b"2" {
        return;
    }
    let raw_title = &payload[semi + 1..];
    let text = String::from_utf8_lossy(raw_title);
    let sanitized: String = text
        .chars()
        .filter(|&c| is_safe_title_char(c))
        .take(MAX_TITLE_CHARS)
        .collect();
    out.push(0x1B);
    out.push(b']');
    out.extend_from_slice(ps);
    out.push(b';');
    out.extend_from_slice(sanitized.as_bytes());
    out.push(0x07);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the server sends before a screen it sends once more comes through whole, whatever was
    /// cut off before it: a character, a sequence, a title, something that is dropped.
    #[test]
    fn a_screen_that_is_sent_once_more_begins_anew() {
        let wipe = &c2ly_protocol::TERM_WIPE[3..]; // (what ends a sequence is for this filter)
        for cut in [&b""[..], b"\xe4\xb8", b"\x1b", b"\x1b[3", b"\x1b[?10", b"\x1b(", b"\x1b]0;tit", b"\x1b]52;c;aGk\x1b", b"\x1bPq", b"\x1bPq\x1b", b"\x1b_x"] {
            let mut f = TermFilter::new();
            assert_eq!(f.feed(&[b"A", cut].concat()), b"A", "{cut:?}");
            assert_eq!(f.feed(&[c2ly_protocol::TERM_WIPE, b"AB"].concat()), [wipe, b"AB"].concat(), "{cut:?}");
            assert_eq!(f.feed("C\x1b[1m中".as_bytes()), "C\x1b[1m中".as_bytes());
        }
    }

    fn filter_both(input: &[u8]) -> Vec<u8> {
        let mut whole = TermFilter::new();
        let out_whole = whole.feed(input);

        let mut byte_by_byte = TermFilter::new();
        let mut out_split = Vec::new();
        for b in input {
            out_split.extend_from_slice(&byte_by_byte.feed(&[*b]));
        }
        assert_eq!(
            out_whole, out_split,
            "1-byte split output must match whole-buffer output"
        );

        for chunk_size in [2, 3, 5] {
            let mut f = TermFilter::new();
            let mut out = Vec::new();
            for chunk in input.chunks(chunk_size) {
                out.extend_from_slice(&f.feed(chunk));
            }
            assert_eq!(out_whole, out, "{chunk_size}-byte split mismatch");
        }
        out_whole
    }

    #[test]
    fn allows_claude_code_tui_sequences_and_utf8() {
        let sample = concat!(
            "\x1b[?1049h",
            "\x1b[?2004h",
            "\x1b[?2026h",
            "\x1b[?1000;1006h",
            "\x1b[?25l",
            "\x1b[2J\x1b[1;1H",
            "\x1b[38;2;217;119;87m",
            "\x1b[1;38;5;208mClaude Code",
            "\x1b[0m \u{2500}\u{2502} 你好 🚀\r\n",
            "\x1b[5 q",
            "\x1b[?25h",
            "\x1b[?2026l",
            "\x1b[?1049l",
        );
        let out = filter_both(sample.as_bytes());
        assert_eq!(String::from_utf8(out).unwrap(), sample);
    }

    #[test]
    fn attack_corpus_is_dropped_even_when_split_across_packets() {
        let attacks: &[(&str, &[u8])] = &[
            ("osc52_write_bel", b"A\x1b]52;c;SGVsbG8=\x07B"),
            ("osc52_read_st", b"A\x1b]52;c;?\x1b\\B"),
            ("osc7_cwd", b"A\x1b]7;file://evil.example/tmp\x07B"),
            ("osc8_link", b"A\x1b]8;;https://evil.example\x07B"),
            ("osc1337_file", b"A\x1b]1337;File=inline=1:AAAA\x07B"),
            ("osc1337_focus", b"A\x1b]1337;StealFocus\x1b\\B"),
            ("osc10_query", b"A\x1b]10;?\x07B"),
            ("osc11_query", b"A\x1b]11;?\x1b\\B"),
            ("dcs_decrqss", b"A\x1bP$qm\x1b\\B"),
            ("dcs_tmux", b"A\x1bPtmux;\x1b\x1b]52;c;eA==\x07\x1b\\B"),
            ("apc_kitty", b"A\x1b_Ga=T,f=100;AAAA\x1b\\B"),
            ("pm", b"A\x1b^private message\x1b\\B"),
            ("sos", b"A\x1bXstart of string\x1b\\B"),
            ("enq", b"A\x05B"),
            ("esc_z_decid", b"A\x1bZB"),
            ("csi_dsr_5n", b"A\x1b[5nB"),
            ("csi_cpr_6n", b"A\x1b[6nB"),
            ("csi_decxcpr", b"A\x1b[?6nB"),
            ("csi_da1", b"A\x1b[cB"),
            ("csi_da1_0", b"A\x1b[0cB"),
            ("csi_da2", b"A\x1b[>cB"),
            ("csi_da3", b"A\x1b[=cB"),
            ("csi_xtwinops_size", b"A\x1b[18tB"),
            ("csi_xtwinops_title", b"A\x1b[21tB"),
            ("csi_xtwinops_resize", b"A\x1b[8;50;120tB"),
            ("csi_xtversion", b"A\x1b[>qB"),
            ("csi_decrqm", b"A\x1b[?2004$pB"),
            ("csi_kitty_kbd_query", b"A\x1b[?uB"),
            ("raw_c1_osc", b"A\x9d52;c;AAAA\x07B"),
            ("raw_c1_csi", b"A\x9b6nB"),
            ("utf8_c1_csi", "A\u{009B}B".as_bytes()),
            ("utf8_c1_osc", "A\u{009D}B".as_bytes()),
        ];

        for (name, payload) in attacks {
            let out = filter_both(payload);
            assert_eq!(
                out,
                b"AB",
                "attack `{name}` was not completely stripped; got {:?}",
                String::from_utf8_lossy(&out)
            );
        }
    }

    #[test]
    fn window_title_allows_visible_text_only_and_truncates() {
        let out = filter_both(b"\x1b]2;Claude Code - work\x07hello");
        assert_eq!(out, b"\x1b]2;Claude Code - work\x07hello");

        let dirty = "X\x1b]0;hi\x08\x05\u{202E}evil\u{009B}ok\x1b\\Y";
        let out = filter_both(dirty.as_bytes());
        assert_eq!(String::from_utf8(out).unwrap(), "X\x1b]0;hievilok\x07Y");

        // NIT-1: Unicode Cf (including U+061C Arabic Letter Mark, ZWSP, BOM, Tags) and
        // Zl/Zp line/paragraph separators (U+2028/U+2029) are all stripped even when split!
        let unicode_spoof = concat!(
            "P\x1b]2;safe",
            "\u{061C}", // Arabic Letter Mark (Cf)
            "\u{200B}", // Zero-Width Space (Cf)
            "\u{2028}", // Line Separator (Zl)
            "\u{2029}", // Paragraph Separator (Zp)
            "\u{2066}", // LRI (Cf)
            "\u{FEFF}", // BOM (Cf)
            "\u{00AD}", // Soft Hyphen (Cf)
            "\u{E0001}", // Language Tag (Cf)
            " 中文 title\x07Q"
        );
        let out_u = filter_both(unicode_spoof.as_bytes());
        assert_eq!(String::from_utf8(out_u).unwrap(), "P\x1b]2;safe 中文 title\x07Q");

        let long_title = format!("\x1b]2;{}\x07", "A".repeat(200));
        let out = filter_both(long_title.as_bytes());
        let expected = format!("\x1b]2;{}\x07", "A".repeat(MAX_TITLE_CHARS));
        assert_eq!(String::from_utf8(out).unwrap(), expected);
    }

    #[test]
    fn mixed_dec_private_modes_strip_disallowed_and_keep_allowed() {
        let out = filter_both(b"\x1b[?1049;9999;2004h");
        assert_eq!(out, b"\x1b[?1049;2004h");
        let out2 = filter_both(b"ok\x1b[?9999h!");
        assert_eq!(out2, b"ok!");
    }
}
