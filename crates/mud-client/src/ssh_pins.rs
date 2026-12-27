//! Host-managed SSH pins, shared by profiles and separate from OpenSSH.
use crate::{host_dir, storage::regular};
use std::fs;
use std::io;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub(super) fn path(home: &Path) -> io::Result<PathBuf> {
    migrate_into(home, host_dir::open(home, "ssh")?)
}

#[cfg(test)]
fn prepare(home: &Path, config: &Path) -> io::Result<PathBuf> {
    migrate_into(home, host_dir::prepare(home, config, "ssh")?)
}

fn migrate_into(home: &Path, dir: PathBuf) -> io::Result<PathBuf> {
    let old = home.join("known_hosts");
    let pins = dir.join("known_hosts");
    match regular(&pins, false) {
        Ok(_file) => {
            #[cfg(unix)]
            _file.set_permissions(fs::Permissions::from_mode(0o600))?;
            if old.try_exists()? {
                eprintln!(
                    "Using {} and ignoring legacy SSH pins in {}",
                    pins.display(),
                    old.display()
                );
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => migrate(&old, &pins, &dir)?,
        Err(e) => return Err(e),
    }
    Ok(pins)
}

fn migrate(old: &Path, pins: &Path, dir: &Path) -> io::Result<()> {
    let mut source = match regular(old, false) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    // Profiles may live on a different filesystem. Publish a complete private
    // copy without replacing a pin file created by a concurrent connection.
    #[cfg(not(target_os = "emscripten"))]
    source.try_lock_shared()?;
    let mut staged = tempfile::NamedTempFile::new_in(dir)?;
    io::copy(&mut source, &mut staged)?;
    staged.as_file().sync_all()?;
    match crate::storage::publish_new(staged, pins) {
        Ok(_) => {
            drop(source);
            fs::remove_file(old)?;
        }
        Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => {
            eprintln!(
                "Using {} and ignoring legacy SSH pins in {}",
                pins.display(),
                old.display()
            );
        }
        Err(e) => return Err(e.error),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_pins_once_and_keeps_existing_host_pins_on_conflict() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("profile");
        let config = root.path().join("config");
        fs::create_dir(&home).unwrap();
        let old = home.join("known_hosts");
        fs::write(&old, "original").unwrap();
        let path = prepare(&home, &config).unwrap();
        assert_eq!(path, config.join("mist/ssh/known_hosts").canonicalize().unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), "original");
        assert!(!old.exists());
        fs::write(&old, "conflict").unwrap();
        assert_eq!(prepare(&home, &config).unwrap(), path);
        assert_eq!(fs::read_to_string(&path).unwrap(), "original");
        assert_eq!(fs::read_to_string(&old).unwrap(), "conflict");
    }

    #[cfg(unix)]
    #[test]
    fn private_directory_and_file_even_for_existing_pins() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("mist/ssh");
        fs::create_dir_all(&dir).unwrap();
        let pins = dir.join("known_hosts");
        fs::write(&pins, "original").unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        fs::set_permissions(&pins, fs::Permissions::from_mode(0o644)).unwrap();
        prepare(&root.path().join("profile"), root.path()).unwrap();
        assert_eq!(fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(fs::metadata(&pins).unwrap().permissions().mode() & 0o777, 0o600);
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlinks_and_config_inside_profile() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("profile");
        fs::create_dir(&home).unwrap();
        assert!(prepare(&home, &home).is_err());
        let other = root.path().join("other");
        fs::write(&other, "private").unwrap();
        std::os::unix::fs::symlink(&other, home.join("known_hosts")).unwrap();
        assert!(prepare(&home, root.path()).is_err());
        assert_eq!(fs::read_to_string(other).unwrap(), "private");
    }
}
