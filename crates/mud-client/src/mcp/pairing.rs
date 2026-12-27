//! Per-peer keys live outside the saved connection and its script storage.
use super::*;
use std::{
    fs,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

#[cfg(unix)]
pub(super) fn private(meta: &fs::Metadata, mode: u32) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    if meta.uid() != rustix::process::geteuid().as_raw() || meta.mode() & 0o777 != mode {
        return Err("Check MCP key ownership and permissions".into());
    }
    Ok(())
}

/// The user's own folder for keys and remembered access. Never part of a profile or a portable copy.
pub(super) fn directory(create: bool) -> Result<PathBuf> {
    #[cfg(windows)]
    let dir = {
        let dir = local::directory()?;
        if create {
            fs::create_dir_all(&dir)?;
        }
        dir
    };
    #[cfg(unix)]
    let dir = {
        // Portable launchers redirect HOME into the portable copy and pass on the real one.
        let portable = env::var_os("MUD_PORTABLE_DATA").map(PathBuf::from);
        let home = if portable.is_some() {
            PathBuf::from(
                env::var_os("MUD_MCP_HOME")
                    .or_else(|| env::var_os("MIST_USER_HOME"))
                    .ok_or("Set MUD_MCP_HOME to your private home directory")?,
            )
        } else {
            dirs::home_dir().ok_or("Missing home directory")?
        };
        if !home.is_absolute() {
            return Err("Expected absolute home directory".into());
        }
        // Resolve links: a home that leads into the portable copy would travel with it.
        if let Some(data) = portable {
            if home.canonicalize()?.starts_with(data.canonicalize()?) {
                return Err("MCP keys must stay outside the portable folder".into());
            }
        }
        checked(home.join(".mist-mcp"), create)?
    };
    Ok(dir)
}

/// Refuses a link, or a directory that others could open. One that does not exist yet is fine.
#[cfg(unix)]
pub(super) fn checked(dir: PathBuf, create: bool) -> Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    if create {
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e.into()),
            _ => (),
        }
    }
    match dir.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound && !create => (),
        Err(e) => return Err(e.into()),
        Ok(meta) if !meta.is_dir() => return Err("Invalid MCP directory".into()),
        Ok(meta) => private(&meta, 0o700)?,
    }
    Ok(dir)
}

pub(super) fn path(peer: Ipv4Addr) -> Result<PathBuf> {
    Ok(directory(true)?.join(format!("tailnet-{peer}.key")))
}

/// Devices with a saved key. The key itself is checked when it is used.
pub(super) fn peers() -> Result<Vec<Ipv4Addr>> {
    let mut found = Vec::new();
    match fs::read_dir(directory(false)?) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e.into()),
        Ok(entries) => {
            for entry in entries {
                let name = entry?.file_name();
                let ip: Option<Ipv4Addr> = name
                    .to_str()
                    .and_then(|n| n.strip_prefix("tailnet-")?.strip_suffix(".key")?.parse().ok());
                found.extend(ip);
            }
        }
    }
    found.sort_unstable();
    Ok(found)
}

fn validate(token: &str) -> Result<()> {
    if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Expected a generated 64-digit hex pairing key".into());
    }
    Ok(())
}

/// Replaces the key file whole. Private to the user on Unix, sealed with DPAPI on Windows.
pub(super) fn save(path: &Path, token: &str) -> Result<()> {
    validate(token)?;
    let mut file = tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing key directory")?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.as_file().set_permissions(fs::Permissions::from_mode(0o600))?;
        private(&file.as_file().metadata()?, 0o600)?;
        file.write_all(token.as_bytes())?;
    }
    #[cfg(windows)]
    file.write_all(&local::dpapi(token.as_bytes(), Some("mist-tailnet-v1"), true)?)?;
    file.persist(path)?;
    Ok(())
}

/// The bytes of a key file. Refuses one that is not a regular file. On Unix also a link, or one that others could read.
pub(super) fn contents(path: &Path) -> Result<Zeroizing<Vec<u8>>> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use rustix::fs::OFlags;
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    #[cfg(unix)]
    private(&meta, 0o600)?;
    if !meta.is_file() || meta.len() > 4096 {
        return Err("Invalid MCP pairing file".into());
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(4097));
    file.take(4097).read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub(super) fn read(path: &Path) -> Result<Zeroizing<String>> {
    let bytes = contents(path)?;
    #[cfg(windows)]
    let bytes = local::dpapi(&bytes, Some("mist-tailnet-v1"), false)?;
    checked_key(&bytes)
}

pub(super) fn checked_key(bytes: &[u8]) -> Result<Zeroizing<String>> {
    let token = std::str::from_utf8(bytes)?;
    validate(token)?;
    Ok(Zeroizing::new(token.to_owned()))
}

#[cfg(all(test, unix))]
#[test]
fn private_key_rejects_shared_files_and_links() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let dir = tempfile::tempdir().unwrap();
    let key = dir.path().join("pair");
    let link = dir.path().join("alias");
    let c = Config::fresh(1).unwrap();
    save(&key, &c.token).unwrap();
    assert_eq!(*read(&key).unwrap(), *c.token);
    symlink(&key, &link).unwrap();
    assert!(read(&link).is_err());
    fs::set_permissions(&key, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(read(&key).is_err());
}

#[cfg(all(test, unix))]
#[test]
fn directory_must_be_a_private_folder() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("keys");
    assert_eq!(checked(dir.clone(), false).unwrap(), dir);
    assert!(!dir.exists());
    checked(dir.clone(), true).unwrap();
    checked(dir.clone(), false).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o750)).unwrap();
    assert!(checked(dir.clone(), true).is_err());
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    let link = root.path().join("link");
    symlink(&dir, &link).unwrap();
    assert!(checked(link, true).is_err());
}
