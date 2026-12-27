//! Before Windows 11 24H2 a double-click creates a console for our CLI bootstrap.
//! Newer Windows reads mist.manifest and starts it without one. Keep shells and
//! redirected output intact.
use std::{
    io::{self, IsTerminal},
    os::windows::{io::AsRawHandle, process::CommandExt},
    process::{Command, Stdio},
};

#[link(name = "kernel32")]
extern "system" {
    fn GetConsoleProcessList(processes: *mut u32, count: u32) -> u32;
    fn FreeConsole() -> i32;
    fn AllocConsole() -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(owner: *mut std::ffi::c_void, text: *const u16, title: *const u16, flags: u32) -> i32;
}

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn attached() -> (u32, u32) {
    let mut processes = [0; 2];
    // SAFETY: the buffer has space for two process IDs. The function returns
    // the total number attached even when they don't fit.
    let count = unsafe { GetConsoleProcessList(processes.as_mut_ptr(), 2) };
    (count, processes[0])
}

/// Opens a console window if this program was started without one.
pub fn need_console() {
    if attached().0 == 0 {
        // SAFETY: takes no pointers. Without a console it only creates one for this process.
        unsafe { AllocConsole() };
    }
}

/// Makes sure a start from the desktop has no console. True if there is none to print to.
pub fn detach() -> bool {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if super::prints(&args) {
        // Redirected output has its reader already.
        if io::stdout().as_raw_handle().is_null() {
            need_console();
        }
        return false;
    }
    let (count, first) = attached();
    if count == 0 {
        return io::stderr().as_raw_handle().is_null();
    }
    if !super::from_desktop(&args)
        || !io::stdin().is_terminal()
        || !io::stdout().is_terminal()
        || !io::stderr().is_terminal()
    {
        return false;
    }
    // SAFETY: only detach this process, and only from its own console.
    count == 1 && first == std::process::id() && unsafe { FreeConsole() != 0 }
}

/// Starts the child without a console of its own and without our closed handles.
pub fn prepare_gui(child: &mut Command) {
    // Detached console handles are no longer usable. A console-subsystem
    // development build of the desktop should not allocate another window.
    child
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
}

/// Without a console of ours, Windows would open a window for the terminal program. Whoever
/// started us that way reads its redirected output instead.
pub fn share_console(child: &mut Command) {
    if attached().0 == 0 {
        child.creation_flags(CREATE_NO_WINDOW);
    }
}

/// Shows a start error in a message box, for when there is no console to print to.
pub fn report(error: &dyn std::error::Error) {
    let title: Vec<u16> = "Portable M*st\0".encode_utf16().collect();
    let text: Vec<u16> = format!("Could not start the portable client.\n\n{error}\0")
        .encode_utf16()
        .collect();
    // SAFETY: both buffers are NUL-terminated and live through the call.
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), 0x10);
    }
}
