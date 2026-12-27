//! Seals files with the same current-user DPAPI representation as PowerShell's
//! ConvertFrom-SecureString, which MCP-Bridge.ps1 reads.
use super::{pairing, Config, Preferences, Result};
use crate::storage::Storage;
use std::{
    ffi::OsString,
    io::{self, IsTerminal},
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB},
    System::{
        Com::CoTaskMemFree,
        Console::{FreeConsole, GetConsoleProcessList},
    },
    UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath},
};
use zeroize::{Zeroize, Zeroizing};

// The portable bootstrap redirects LOCALAPPDATA, so use the same Windows
// known folder as MCP-Bridge.ps1, independent of process environment.
pub(in crate::mcp) fn directory() -> Result<PathBuf> {
    let mut ptr = null_mut();
    // SAFETY: SHGetKnownFolderPath returns a COM-allocated, terminated wide
    // string on success. Copy the path before freeing its backing memory.
    unsafe {
        let code = SHGetKnownFolderPath(&FOLDERID_LocalAppData, 0, null_mut(), &mut ptr);
        if code < 0 || ptr.is_null() {
            CoTaskMemFree(ptr.cast());
            return Err("Local application data unavailable".into());
        }
        let mut n = 0;
        while *ptr.add(n) != 0 {
            n += 1;
        }
        let value = OsString::from_wide(std::slice::from_raw_parts(ptr, n));
        CoTaskMemFree(ptr.cast());
        Ok(PathBuf::from(value).join("MudClient").join("MCP"))
    }
}

fn blob(input: &[u8]) -> Result<CRYPT_INTEGER_BLOB> {
    Ok(CRYPT_INTEGER_BLOB {
        cbData: input.len().try_into()?,
        pbData: input.as_ptr().cast_mut(),
    })
}

pub(in crate::mcp) fn dpapi(input: &[u8], scope: Option<&str>, protect: bool) -> Result<Zeroizing<Vec<u8>>> {
    let src = blob(input)?;
    let entropy = scope.map(|s| blob(s.as_bytes())).transpose()?;
    let entropy = entropy.as_ref().map_or(null(), std::ptr::from_ref);
    let mut dst = CRYPT_INTEGER_BLOB::default();
    // SAFETY: input blobs borrow immutable slices throughout this synchronous
    // call. Both functions return a LocalAlloc buffer owned by the caller.
    unsafe {
        let ok = if protect {
            CryptProtectData(
                &src,
                null(),
                entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut dst,
            )
        } else {
            CryptUnprotectData(
                &src,
                null_mut(),
                entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut dst,
            )
        };
        if ok == 0 || dst.pbData.is_null() {
            return Err("Windows data protection unavailable".into());
        }
        let bytes = std::slice::from_raw_parts_mut(dst.pbData, dst.cbData as usize);
        let output = Zeroizing::new(bytes.to_vec());
        bytes.zeroize();
        LocalFree(dst.pbData.cast());
        Ok(output)
    }
}

pub(super) fn bridge_key(config: &Config) -> Result<String> {
    let mut plain = Zeroizing::new(Vec::with_capacity(128));
    for c in config.token.encode_utf16() {
        plain.extend_from_slice(&c.to_le_bytes());
    }
    let encrypted = dpapi(&plain, None, true)?;
    Ok(encrypted.iter().map(|v| format!("{v:02x}")).collect())
}

/// Opens what `bridge_key` sealed.
pub(super) fn read_bridge_key(path: &Path) -> Result<Zeroizing<String>> {
    let hex = pairing::contents(path)?;
    let sealed = std::str::from_utf8(&hex)?
        .trim()
        .as_bytes()
        .chunks(2)
        .map(|pair| Ok(u8::from_str_radix(std::str::from_utf8(pair)?, 16)?))
        .collect::<Result<Vec<_>>>()?;
    let plain = dpapi(&sealed, None, false)?;
    // UTF-16 of ASCII digits. Anything else fails the check of the key.
    let digits = Zeroizing::new(plain.iter().copied().step_by(2).collect::<Vec<_>>());
    pairing::checked_key(&digits)
}

/// An assistant without a console of its own would otherwise leave an empty window open beside the game.
pub(in crate::mcp) fn close_own_console() {
    if io::stdin().is_terminal() {
        return;
    }
    let mut processes = [0; 2];
    // SAFETY: the buffer has space for the two process IDs announced. FreeConsole only detaches this
    // process, from a console that no other process uses.
    unsafe {
        if GetConsoleProcessList(processes.as_mut_ptr(), 2) == 1 {
            FreeConsole();
        }
    }
}

pub(super) fn bridge_file(port: u16) -> String {
    format!("loopback-{port}.dpapi")
}

/// Remembered access. DPAPI ties it to the user and to one scope.
pub(super) struct Grant {
    scope: String,
    file: Storage,
}

impl Grant {
    pub(super) fn open(dir: &Path, scope: String) -> Result<Self> {
        let file = Storage::open(&dir.join(format!("profile-{scope}.dpapi")))?;
        Ok(Self { scope, file })
    }

    pub(super) fn read(&self) -> Result<Option<Preferences>> {
        let Some(bytes) = self.file.contents() else {
            return Ok(None);
        };
        Ok(Some(serde_json::from_slice(&dpapi(bytes, Some(&self.scope), false)?)?))
    }

    pub(super) fn save(&mut self, settings: Preferences) -> Result<()> {
        let bytes = dpapi(&serde_json::to_vec(&settings)?, Some(&self.scope), true)?;
        Ok(self.file.save(&bytes)?)
    }

    pub(super) fn remove(&mut self) -> Result<()> {
        Ok(self.file.remove()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bridge_reads_the_key_that_the_game_sealed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("key");
        let addr = std::net::SocketAddrV4::new(std::net::Ipv4Addr::LOCALHOST, 1);
        let token = "0123456789abcdef".repeat(4);
        let sealed = bridge_key(&Config {
            addr,
            token: Zeroizing::new(token.clone()),
        })
        .unwrap();
        assert!(!sealed.contains(&token));
        std::fs::write(&path, &sealed).unwrap();
        assert_eq!(*read_bridge_key(&path).unwrap(), token);
        for wrong in ["", "xyz", "0102", &sealed[..sealed.len() - 2]] {
            std::fs::write(&path, wrong).unwrap();
            assert!(read_bridge_key(&path).is_err(), "{wrong}");
        }
        assert!(read_bridge_key(&dir.path().join("none")).is_err());
    }
}
