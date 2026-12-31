//! The portable version gives its programs a home folder inside the pack. A browser that
//! inherits it opens without the player's bookmarks and logins, so it is started with this.
//! The desktop program includes this file too.

#[cfg(windows)]
pub fn restore(cmd: &mut std::process::Command) -> std::io::Result<()> {
    use std::{ffi::OsString, io, os::windows::ffi::OsStringExt, ptr::null_mut};
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        Security::{TOKEN_DUPLICATE, TOKEN_QUERY},
        System::{
            Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock},
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
    };
    let mut token = null_mut();
    let mut block = null_mut();
    // SAFETY: use only the current process token. Windows owns the double-NUL
    // terminated UTF-16 block until DestroyEnvironmentBlock. Command copies
    // each pair and inherits no session credentials or portable overrides.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let result = CreateEnvironmentBlock(&mut block, token, 0);
        let error = io::Error::last_os_error();
        CloseHandle(token);
        if result == 0 {
            return Err(error);
        }
        cmd.env_clear();
        let mut start = block.cast::<u16>();
        while *start != 0 {
            let mut len = 0;
            while *start.add(len) != 0 {
                len += 1;
            }
            let entry = std::slice::from_raw_parts(start, len);
            if let Some(pos) = entry.iter().position(|c| *c == b'=' as u16).filter(|i| *i > 0) {
                let name = OsString::from_wide(&entry[..pos]);
                let value = OsString::from_wide(&entry[pos + 1..]);
                if name.eq_ignore_ascii_case("USERPROFILE") {
                    cmd.current_dir(&value);
                }
                if !name.to_string_lossy().to_ascii_uppercase().starts_with("MUD_") {
                    cmd.env(name, value);
                }
            }
            start = start.add(len + 1);
        }
        DestroyEnvironmentBlock(block);
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn restore(cmd: &mut std::process::Command) -> std::io::Result<()> {
    for name in [
        "XDG_CACHE_HOME",
        "XDG_STATE_HOME",
        "TMPDIR",
        "TEMP",
        "TMP",
        "APPDATA",
        "LOCALAPPDATA",
        "USERPROFILE",
    ] {
        cmd.env_remove(name);
    }
    // mud-portable keeps the player's own values under these names.
    for (name, kept) in [
        ("HOME", "MIST_USER_HOME"),
        ("XDG_DATA_HOME", "MIST_USER_DATA"),
        ("XDG_CONFIG_HOME", "MIST_USER_CONFIG"),
    ] {
        match std::env::var_os(kept) {
            Some(value) => cmd.env(name, value),
            None => cmd.env_remove(name),
        };
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn the_real_profile_replaces_the_portable_one() {
    let mut cmd = std::process::Command::new("mist-client.exe");
    cmd.env("MUD_DESKTOP_RESIZE_KEY", "private");
    for name in ["APPDATA", "LOCALAPPDATA", "USERPROFILE"] {
        cmd.env(name, "redirected");
    }
    crate::user_environment::restore(&mut cmd).unwrap();
    for name in ["APPDATA", "LOCALAPPDATA", "USERPROFILE"] {
        let value = cmd
            .get_envs()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .unwrap()
            .1
            .unwrap();
        assert!(std::path::Path::new(value).is_absolute());
    }
    assert!(!cmd
        .get_envs()
        .any(|(k, _)| k.eq_ignore_ascii_case("MUD_DESKTOP_RESIZE_KEY")));
}

#[cfg(not(windows))]
#[test]
fn the_real_home_replaces_the_portable_one() {
    // Another process, so that no other test sees these variables.
    const INSIDE: &str = "MIST_TEST_RESTORE";
    if std::env::var_os(INSIDE).is_none() {
        let name = std::thread::current().name().unwrap().to_owned();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([&name, "--exact"])
            .env(INSIDE, "1")
            .env("HOME", "/pack/home")
            .env("XDG_CONFIG_HOME", "/pack/config")
            .env("XDG_CACHE_HOME", "/pack/cache")
            .env("MIST_USER_HOME", "/home/player")
            .env_remove("MIST_USER_CONFIG")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let mut cmd = std::process::Command::new("sh");
    cmd.args(["-c", "echo $HOME ${XDG_CONFIG_HOME-none} ${XDG_CACHE_HOME-none}"]);
    restore(&mut cmd).unwrap();
    assert_eq!(cmd.output().unwrap().stdout, b"/home/player none none\n");
}
