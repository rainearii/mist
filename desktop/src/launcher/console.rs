//! The switch for the Windows debug console. The portable starter `mist.exe` opens that
//! window, so the choice is a file next to it, read at the next start.
use super::{updates, Launcher, Result};
use std::{env, fs, io, path::Path};
use tauri::State;

const FAILED: &str = "Could not change the debug console setting. Check that the M*st folder is writable.";

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// Changes the setting if asked and returns it. `open` says whether the console opened at
/// this start. Starters up to release 132 open it unless `disable-debug.txt` exists, and
/// updates never replace the starter, so turning it off writes that file too.
fn switch(root: &Path, open: bool, change: Option<bool>) -> io::Result<bool> {
    let (enable, disable) = (root.join("enable-debug.txt"), root.join("disable-debug.txt"));
    match change {
        Some(true) => {
            fs::write(&enable, "")?;
            remove(&disable)?;
        }
        Some(false) => {
            fs::write(&disable, "")?;
            remove(&enable)?;
        }
        None => {}
    }
    Ok(!disable.is_file() && (open || enable.is_file()))
}

/// Reads or changes the setting. None where there is no debug console.
#[tauri::command(async)]
pub fn debug_console(state: State<Launcher>, change: Option<bool>) -> Result<Option<bool>> {
    if !cfg!(windows) {
        return Ok(None);
    }
    let Some(root) = updates::root(&state) else {
        return Ok(None);
    };
    let open = env::var_os("MUD_DEBUG_CONSOLE_ACTIVE").is_some_and(|v| v == "1");
    switch(&root, open, change).map(Some).map_err(|_| FAILED.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_console_setting_survives_a_restart_with_old_and_new_starters() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let files = || ["enable-debug.txt", "disable-debug.txt"].map(|name| root.join(name).is_file());
        assert!(!switch(root, false, None).unwrap());
        // An old starter opened the console without being asked.
        assert!(switch(root, true, None).unwrap());
        assert_eq!(files(), [false, false]);
        for _ in 0..2 {
            assert!(!switch(root, true, Some(false)).unwrap());
            assert_eq!(files(), [false, true]);
            assert!(!switch(root, true, None).unwrap());
        }
        for _ in 0..2 {
            assert!(switch(root, false, Some(true)).unwrap());
            assert_eq!(files(), [true, false]);
            assert!(switch(root, false, None).unwrap());
        }
        assert!(switch(&root.join("missing"), false, Some(true)).is_err());
    }
}
