//! Only the public key leaves the launcher backend.
use ssh_key::{private::Ed25519Keypair, LineEnding, PrivateKey};
use std::{
    io::{self, Write},
    path::Path,
};
use zeroize::Zeroizing;

/// Creates an Ed25519 key with a passphrase and returns the public key. Never replaces a file.
#[tauri::command]
pub(super) async fn generate_ssh_key(path: String, passphrase: String) -> Result<String, String> {
    let passphrase = Zeroizing::new(passphrase);
    tauri::async_runtime::spawn_blocking(move || generate(&path, &passphrase))
        .await
        .map_err(|_| "The SSH key generator stopped unexpectedly.".to_string())?
}

fn generate(path: &str, passphrase: &str) -> Result<String, String> {
    let private_path = Path::new(path);
    if !private_path.is_absolute()
        || private_path.file_name().is_none()
        || path.chars().any(char::is_control)
        || path.to_ascii_lowercase().ends_with(".pub")
    {
        return Err("Choose an absolute private key filename without .pub.".into());
    }
    #[cfg(windows)]
    if !matches!(private_path.components().next(),
        Some(std::path::Component::Prefix(prefix)) if matches!(prefix.kind(), std::path::Prefix::Disk(_)))
        || path[2..].contains(':')
        || path.ends_with([' ', '.'])
    {
        return Err("Choose a local Windows drive and private key filename.".into());
    }
    if passphrase.trim().is_empty() || passphrase.chars().count() < 12 || passphrase.contains(['\0', '\r', '\n']) {
        return Err("Enter a passphrase of at least 12 characters on one line.".into());
    }
    let public_path = format!("{path}.pub");
    if [private_path, Path::new(&public_path)]
        .iter()
        .any(|p| p.symlink_metadata().is_ok())
    {
        return Err("The private key or .pub file already exists. Choose a new filename.".into());
    }

    let mut seed = Zeroizing::new([0u8; 32]);
    getrandom::fill(&mut *seed).map_err(|_| "System randomness unavailable.")?;
    let key = PrivateKey::new(Ed25519Keypair::from_seed(&seed).into(), "Mist")
        .map_err(|_| "Could not generate an Ed25519 key.")?;
    let public = key
        .public_key()
        .to_openssh()
        .map_err(|_| "Could not encode the public key.")?;
    let encrypted = key
        .encrypt(&mut getrandom::SysRng, passphrase)
        .and_then(|k| k.to_openssh(LineEnding::LF))
        .map_err(|_| "Could not encrypt the private key.")?;

    let directory = private_path.parent().unwrap();
    let write = |data: &[u8]| -> io::Result<_> {
        let mut file = tempfile::Builder::new().make_in(directory, create_private)?;
        file.write_all(data)?;
        file.as_file().sync_all()?;
        Ok(file.into_temp_path())
    };
    let private_file = write(encrypted.as_bytes()).map_err(|e| format!("Cannot save a protected key here. {e}"))?;
    let public_file = write(format!("{public}\n").as_bytes()).map_err(|e| format!("Cannot save public key. {e}"))?;
    private_file
        .persist_noclobber(private_path)
        .map_err(|e| format!("Cannot create private key. {e}"))?;
    public_file
        .persist_noclobber(public_path)
        .map_err(|e| format!("Private key saved, but could not create .pub file. {e}"))?;
    Ok(public)
}

#[cfg(unix)]
fn create_private(path: &Path) -> io::Result<std::fs::File> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)?;
    if file.metadata()?.permissions().mode() & 0o077 != 0 {
        drop(file);
        std::fs::remove_file(path)?;
        return Err(io::Error::other(
            "Choose a filesystem that supports owner-only permissions.",
        ));
    }
    Ok(file)
}

#[cfg(windows)]
fn create_private(path: &Path) -> io::Result<std::fs::File> {
    use std::os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    };
    use std::ptr::null_mut;
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::{Authorization::*, *},
        Storage::FileSystem::{GetVolumeInformationByHandleW, FILE_ALL_ACCESS},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };

    // Keep the empty file exclusively open. Write no key material until a
    // protected, non-inheriting DACL grants access only to the current user.
    let file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .access_mode(FILE_ALL_ACCESS)
        .share_mode(0)
        .open(path)?;
    let secure = || -> io::Result<()> {
        let handle = file.as_raw_handle();
        // SAFETY: All Win32 output pointers refer to live, aligned buffers.
        // The user SID belongs to the token information buffer until SetEntriesInAclW
        // copies it. The returned ACL is freed after SetSecurityInfo returns.
        unsafe {
            let mut flags = 0u32;
            const FILE_PERSISTENT_ACLS: u32 = 8;
            if GetVolumeInformationByHandleW(handle, null_mut(), 0, null_mut(), null_mut(), &mut flags, null_mut(), 0)
                == 0
                || flags & FILE_PERSISTENT_ACLS == 0
            {
                return Err(io::Error::other("Choose an NTFS drive with file permissions."));
            }
            let mut token = null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return Err(io::Error::last_os_error());
            }
            let token = OwnedHandle::from_raw_handle(token);
            let mut user = [0usize; 32];
            let mut len = 0;
            if GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                user.as_mut_ptr().cast(),
                std::mem::size_of_val(&user) as u32,
                &mut len,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let sid = (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid;
            let access = EXPLICIT_ACCESS_W {
                grfAccessPermissions: FILE_ALL_ACCESS,
                grfAccessMode: SET_ACCESS,
                grfInheritance: 0,
                Trustee: TRUSTEE_W {
                    TrusteeForm: TRUSTEE_IS_SID,
                    TrusteeType: TRUSTEE_IS_USER,
                    ptstrName: sid.cast(),
                    ..Default::default()
                },
            };
            let mut acl = null_mut();
            let result = SetEntriesInAclW(1, &access, null_mut(), &mut acl);
            if result != 0 {
                return Err(io::Error::from_raw_os_error(result as i32));
            }
            let result = SetSecurityInfo(
                handle,
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                acl,
                null_mut(),
            );
            LocalFree(acl.cast());
            if result != 0 {
                return Err(io::Error::from_raw_os_error(result as i32));
            }
        }
        Ok(())
    };
    if let Err(e) = secure() {
        drop(file);
        std::fs::remove_file(path)?;
        return Err(e);
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    const TEST_PASS: &str = "disposable test passphrase";

    #[test]
    fn encrypted_pair_matches_and_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("key with spaces");
        let path = file.to_str().unwrap();
        let public = generate(path, TEST_PASS).unwrap();
        assert!(public.starts_with("ssh-ed25519 "));
        assert_eq!(fs::read_to_string(format!("{path}.pub")).unwrap().trim(), public);
        let key = PrivateKey::read_openssh_file(&file).unwrap();
        assert!(key.is_encrypted());
        assert!(key.decrypt("wrong passphrase").is_err());
        assert_eq!(
            key.decrypt(TEST_PASS).unwrap().public_key().to_openssh().unwrap(),
            public
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(file.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
        fs::remove_file(format!("{path}.pub")).unwrap();
        assert!(generate(path, TEST_PASS).is_err());
        assert_eq!(PrivateKey::read_openssh_file(&file).unwrap(), key);
    }

    #[test]
    fn refuse_bad_paths_weak_passphrases_and_existing_public_files() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("id");
        let path = file.to_str().unwrap();
        assert!(generate("relative", TEST_PASS).is_err());
        for pass in ["", "              ", "short", "two lines\nare forbidden"] {
            assert!(generate(path, pass).is_err());
        }
        fs::write(format!("{path}.pub"), "preserve").unwrap();
        assert!(generate(path, TEST_PASS).is_err());
        assert!(!file.exists());
        assert_eq!(fs::read_to_string(format!("{path}.pub")).unwrap(), "preserve");
    }
}
