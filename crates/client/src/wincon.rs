//! The Windows console as a terminal for `c2ly-client term`: every key as it is pressed
//! (with the escape sequences a Unix terminal sends), what arrives drawn with its colours
//! and cursor moves, and the window's size. Its modes are put back when this is dropped.

use anyhow::{Context, Result};
use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Console::{
    GetConsoleMode, GetConsoleScreenBufferInfo, GetStdHandle, SetConsoleMode, CONSOLE_MODE,
    CONSOLE_SCREEN_BUFFER_INFO, DISABLE_NEWLINE_AUTO_RETURN, ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT,
    ENABLE_PROCESSED_INPUT, ENABLE_PROCESSED_OUTPUT, ENABLE_VIRTUAL_TERMINAL_INPUT,
    ENABLE_VIRTUAL_TERMINAL_PROCESSING, STD_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};

/// The handle and its mode now; `None` when it is not a console (a file, a pipe).
fn console(which: STD_HANDLE) -> Option<(HANDLE, CONSOLE_MODE)> {
    // SAFETY: plain calls; the mode is only read when the call says it wrote it.
    unsafe {
        let h = GetStdHandle(which);
        let mut mode: CONSOLE_MODE = 0;
        (!h.is_null() && h != INVALID_HANDLE_VALUE && GetConsoleMode(h, &mut mode) != 0).then_some((h, mode))
    }
}

/// Keys one by one and not echoed; Ctrl-C is a key like any other (Claude Code's).
fn raw_input(mode: CONSOLE_MODE) -> CONSOLE_MODE {
    (mode & !(ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT | ENABLE_PROCESSED_INPUT)) | ENABLE_VIRTUAL_TERMINAL_INPUT
}

pub(crate) struct RawTermGuard {
    input: (HANDLE, CONSOLE_MODE),
    output: Option<(HANDLE, CONSOLE_MODE)>,
    restored: bool,
}

impl RawTermGuard {
    pub(crate) fn enter_if_tty() -> Result<Option<Self>> {
        let Some(input) = console(STD_INPUT_HANDLE) else { return Ok(None) };
        let output = console(STD_OUTPUT_HANDLE);
        // Made first: whatever was changed is put back also when the next step fails.
        let guard = Self { input, output, restored: false };
        // SAFETY: both handles were just found to be consoles.
        unsafe {
            if let Some((h, mode)) = output {
                let drawn = mode | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING;
                // (The second flag is not known to every console that knows the first.)
                if SetConsoleMode(h, drawn | DISABLE_NEWLINE_AUTO_RETURN) == 0 && SetConsoleMode(h, drawn) == 0 {
                    return Err(std::io::Error::last_os_error())
                        .context("this console cannot show a terminal: use Windows Terminal, or Windows 10 (1809) or later");
                }
            }
            if SetConsoleMode(input.0, raw_input(input.1)) == 0 {
                return Err(std::io::Error::last_os_error()).context("set the console to read single keys");
            }
        }
        Ok(Some(guard))
    }

    pub(crate) fn restore(&mut self) {
        if !std::mem::replace(&mut self.restored, true) {
            // SAFETY: the modes these consoles had.
            unsafe {
                SetConsoleMode(self.input.0, self.input.1);
                if let Some((h, mode)) = self.output {
                    SetConsoleMode(h, mode);
                }
            }
        }
    }
}

impl Drop for RawTermGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

/// Columns and rows of the window (not of the whole buffer, which may scroll).
pub(crate) fn size() -> Option<(u16, u16)> {
    let (h, _) = console(STD_OUTPUT_HANDLE)?;
    // SAFETY: the structure is plain data, read only when the call says it filled it.
    let i = unsafe {
        let mut i: CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
        if GetConsoleScreenBufferInfo(h, &mut i) == 0 {
            return None;
        }
        i
    };
    let n = |a: i16, b: i16| u16::try_from(i32::from(b) - i32::from(a) + 1).ok().filter(|n| *n > 0);
    Some((n(i.srWindow.Left, i.srWindow.Right)?, n(i.srWindow.Top, i.srWindow.Bottom)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_come_one_by_one_and_other_settings_stay() {
        let was = ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT | ENABLE_PROCESSED_INPUT | 0x80;
        assert_eq!(raw_input(was), ENABLE_VIRTUAL_TERMINAL_INPUT | 0x80);
    }
}
