//! Native Windows console records. A short cancellable poll keeps keyboard
//! reads on the negotiation task so a secret transition can discard typeahead.
use super::win_keys::Keys;
use std::{collections::VecDeque, io, os::windows::io::AsRawHandle, time::Duration};
use tokio::signal::windows::{ctrl_break, CtrlBreak};
use windows_sys::Win32::{Foundation::HANDLE, System::Console::*};

fn checked(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

pub fn has_console_modes() -> bool {
    let mut mode = 0;
    // SAFETY: both standard handles are borrowed, and mode is writable.
    unsafe {
        GetConsoleMode(io::stdin().as_raw_handle(), &mut mode) != 0
            && GetConsoleMode(io::stdout().as_raw_handle(), &mut mode) != 0
    }
}

pub fn size() -> io::Result<(u16, u16)> {
    let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
    // SAFETY: stdout is borrowed for this call and info is writable.
    checked(unsafe { GetConsoleScreenBufferInfo(io::stdout().as_raw_handle(), &mut info) })?;
    let r = info.srWindow;
    // NAWS needs the visible viewport rather than the scrollback buffer.
    Ok(((r.Right - r.Left + 1) as u16, (r.Bottom - r.Top + 1) as u16))
}

struct Mode {
    handle: HANDLE,
    original: u32,
}

impl Mode {
    fn change(handle: HANDLE, update: impl FnOnce(u32) -> u32) -> io::Result<Self> {
        let mut original = 0;
        // SAFETY: standard console handles belong to the process and stay
        // open for the editor lifetime. GetConsoleMode writes one DWORD.
        checked(unsafe { GetConsoleMode(handle, &mut original) })?;
        checked(unsafe { SetConsoleMode(handle, update(original)) })?;
        Ok(Self { handle, original })
    }
}
impl Drop for Mode {
    fn drop(&mut self) {
        // SAFETY: the borrowed standard handle is still live.
        unsafe {
            SetConsoleMode(self.handle, self.original);
        }
    }
}

pub struct Device {
    input: Mode,
    _output: Mode,
    keys: Keys,
    interrupt: CtrlBreak,
}

impl Device {
    pub fn open() -> io::Result<Self> {
        let interrupt = ctrl_break()?;
        let output = Mode::change(io::stdout().as_raw_handle(), |m| {
            m | ENABLE_PROCESSED_OUTPUT | ENABLE_VIRTUAL_TERMINAL_PROCESSING
        })?;
        let input = Mode::change(io::stdin().as_raw_handle(), |m| {
            // With processed input disabled Ctrl+C is delivered as a key.
            m & !(ENABLE_PROCESSED_INPUT | ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT | ENABLE_VIRTUAL_TERMINAL_INPUT)
        })?;
        let mut device = Self {
            input,
            _output: output,
            keys: Keys::default(),
            interrupt,
        };
        device.flush()?;
        Ok(device)
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.keys = Keys::default();
        // SAFETY: input is a live handle for this console.
        checked(unsafe { FlushConsoleInputBuffer(self.input.handle) })
    }

    pub async fn read(&mut self, pending: &mut VecDeque<u8>) -> io::Result<bool> {
        loop {
            let mut count = 0;
            // SAFETY: input is live and count is a writable DWORD.
            checked(unsafe { GetNumberOfConsoleInputEvents(self.input.handle, &mut count) })?;
            if count != 0 {
                let mut records = [INPUT_RECORD::default(); 32];
                let n = count.min(records.len() as u32);
                // SAFETY: this is the sole console reader. At most n records
                // are written into an array with capacity >= n.
                checked(unsafe { ReadConsoleInputW(self.input.handle, records.as_mut_ptr(), n, &mut count) })?;
                for event in &records[..count as usize] {
                    if u32::from(event.EventType) != KEY_EVENT {
                        continue;
                    }
                    // SAFETY: KEY_EVENT selects the KeyEvent union field and
                    // the W variant above returns the UTF-16 union member.
                    let key = unsafe { event.Event.KeyEvent };
                    if key.bKeyDown != 0 {
                        let unit = unsafe { key.uChar.UnicodeChar };
                        for _ in 0..key.wRepeatCount {
                            self.keys.push(key.wVirtualKeyCode, unit, pending);
                        }
                    }
                }
                if !pending.is_empty() {
                    return Ok(true);
                }
            }
            tokio::select! {
                _ = self.interrupt.recv() => return Ok(false),
                _ = tokio::time::sleep(Duration::from_millis(12)) => {}
            }
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // Discard unsent text before restoring the shell's echo mode.
        let _ = self.flush();
    }
}
