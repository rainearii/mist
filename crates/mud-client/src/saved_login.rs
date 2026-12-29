//! Game logins kept in the Windows Credential Manager or the Linux system keyring, never in a profile.
//! Shared by the client and the connection manager.
use std::io;
use zeroize::Zeroizing;

/// Whether this system has a credential store that this uses. On Linux it may still be missing
/// or locked, which every call reports.
pub const SUPPORTED: bool = cfg!(any(windows, target_os = "linux"));

/// What the player knows the store as.
pub const PLACE: &str = if cfg!(windows) {
    "Windows Credential Manager"
} else {
    "system keyring"
};

/// For the player: what failed, and outside Windows why.
pub fn failed(what: &str, error: &io::Error) -> String {
    if cfg!(windows) {
        what.into()
    } else {
        format!("{what} {error}")
    }
}

#[derive(Clone)]
pub struct Login {
    pub name: String,
    pub password: Zeroizing<String>,
}

/// One saved login belongs to one profile, server and transport. Changing any
/// of them must never send it elsewhere.
pub fn target(profile: &str, host: &str, port: u16, tls: bool) -> String {
    let scheme = if tls { "tls" } else { "telnet" };
    format!(
        "Mist game login: {} | {scheme}://{}:{port}",
        profile.to_lowercase(),
        host.to_ascii_lowercase()
    )
}

/// The login for a proxy belongs to one profile and one proxy.
pub fn proxy_target(profile: &str, kind: &str, host: &str, port: u16) -> String {
    format!(
        "Mist proxy login: {} | {kind}://{}:{port}",
        profile.to_lowercase(),
        host.to_ascii_lowercase()
    )
}

/// Both are typed into the game as one line each.
pub fn valid(text: &str) -> bool {
    !text.trim().is_empty() && text.chars().count() <= 256 && !text.chars().any(char::is_control)
}

#[cfg(target_os = "linux")]
#[path = "keyring.rs"]
mod store;

#[cfg(not(any(windows, target_os = "linux")))]
mod store {
    use super::*;

    fn unsupported<T>() -> io::Result<T> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "saved passwords are not available here",
        ))
    }
    pub fn name(_: &str) -> io::Result<Option<String>> {
        Ok(None)
    }
    pub fn read(_: &str) -> io::Result<Option<Login>> {
        unsupported()
    }
    pub fn save(_: &str, _: &Login) -> io::Result<()> {
        unsupported()
    }
    pub fn forget(_: &str) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(windows)]
mod store {
    use super::*;
    use std::ptr::null_mut;
    use windows_sys::Win32::Security::Credentials::{
        CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
    };
    use zeroize::Zeroize;

    fn wide(text: &str) -> io::Result<Vec<u16>> {
        if text.contains('\0') {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(text.encode_utf16().chain([0]).collect())
    }

    fn missing(error: &io::Error) -> bool {
        const ERROR_NOT_FOUND: i32 = 1168;
        error.raw_os_error() == Some(ERROR_NOT_FOUND)
    }

    fn open<T>(target: &str, take: impl FnOnce(String, &mut [u8]) -> io::Result<T>) -> io::Result<Option<T>> {
        let target = wide(target)?;
        let mut found: *mut CREDENTIALW = null_mut();
        // SAFETY: target is NUL-terminated and outlives the call. On success
        // Windows returns one allocation, which this function frees.
        if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut found) } == 0 {
            let error = io::Error::last_os_error();
            return if missing(&error) { Ok(None) } else { Err(error) };
        }
        // SAFETY: found points to a CREDENTIALW whose name is NUL-terminated
        // and whose blob has the stated size, both valid until CredFree.
        unsafe {
            let entry = &*found;
            let mut name = String::new();
            if !entry.UserName.is_null() {
                let len = (0..).take_while(|&i| *entry.UserName.add(i) != 0).count();
                name = String::from_utf16_lossy(std::slice::from_raw_parts(entry.UserName, len));
            }
            let blob: &mut [u8] = if entry.CredentialBlob.is_null() {
                &mut []
            } else {
                std::slice::from_raw_parts_mut(entry.CredentialBlob, entry.CredentialBlobSize as usize)
            };
            let result = take(name, blob);
            blob.zeroize();
            CredFree(found.cast());
            result.map(Some)
        }
    }

    pub fn name(target: &str) -> io::Result<Option<String>> {
        open(target, |name, _| Ok(name))
    }

    pub fn read(target: &str) -> io::Result<Option<Login>> {
        open(target, |name, blob| {
            let password = std::str::from_utf8(blob).map_err(|_| io::ErrorKind::InvalidData)?;
            Ok(Login {
                name,
                password: Zeroizing::new(password.to_owned()),
            })
        })
    }

    pub fn save(target: &str, login: &Login) -> io::Result<()> {
        let mut target = wide(target)?;
        let mut name = wide(&login.name)?;
        let mut blob = Zeroizing::new(login.password.as_bytes().to_vec());
        let entry = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            UserName: name.as_mut_ptr(),
            CredentialBlob: blob.as_mut_ptr(),
            CredentialBlobSize: blob.len().try_into().map_err(|_| io::ErrorKind::InvalidInput)?,
            // Stay on this computer: do not roam with a domain profile.
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        // SAFETY: every pointer in entry refers to a buffer that outlives this
        // synchronous call. The unset ones are null.
        if unsafe { CredWriteW(&entry, 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn forget(target: &str) -> io::Result<()> {
        let target = wide(target)?;
        // SAFETY: target is NUL-terminated and outlives the call.
        if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
            let error = io::Error::last_os_error();
            if !missing(&error) {
                return Err(error);
            }
        }
        Ok(())
    }
}

pub use store::{forget, name, read, save};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_belongs_to_one_profile_server_and_transport() {
        let tls = target("Hero", "Game.Example", 4000, true);
        assert_eq!(tls, target("hero", "game.example", 4000, true));
        for other in [
            target("Other", "game.example", 4000, true),
            target("Hero", "game.example.net", 4000, true),
            target("Hero", "game.example", 4001, true),
            target("Hero", "game.example", 4000, false),
        ] {
            assert_ne!(tls, other);
        }
    }

    #[test]
    fn a_login_is_one_line() {
        assert!(valid("p\u{e4}ss word"));
        for text in ["", "  ", "two\nlines", "tab\t", &"x".repeat(257)] {
            assert!(!valid(text), "{text:?}");
        }
    }

    // Writes one throwaway entry under a name no profile can have.
    #[cfg(any(windows, target_os = "linux"))]
    #[cfg_attr(target_os = "linux", ignore = "tools/test_keyring.py runs it with a keyring")]
    #[test]
    fn the_store_keeps_replaces_and_forgets_a_login() {
        let target = target(&format!("test/{}", std::process::id()), "saved.invalid", 1, true);
        assert!(name(&target).unwrap().is_none());
        for password in ["first", "s\u{e9}cond"] {
            let login = Login {
                name: "tester".into(),
                password: Zeroizing::new(password.into()),
            };
            save(&target, &login).unwrap();
            let found = read(&target).unwrap().unwrap();
            assert_eq!((found.name.as_str(), found.password.as_str()), ("tester", password));
        }
        assert_eq!(name(&target).unwrap().as_deref(), Some("tester"));
        // Another name replaces the login, it does not add one.
        let other = Login {
            name: "\u{e4}nother".into(),
            password: Zeroizing::new("third".into()),
        };
        save(&target, &other).unwrap();
        assert_eq!(name(&target).unwrap(), Some(other.name));
        assert_eq!(read(&target).unwrap().unwrap().password.as_str(), "third");
        forget(&target).unwrap();
        assert!(read(&target).unwrap().is_none());
        forget(&target).unwrap();
    }
}
