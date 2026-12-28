//! Private folders for what this computer remembers outside any profile, so
//! that sharing or replacing a profile cannot bring its own answers.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// `mist/<name>` in the host's configuration folder.
pub(super) fn open(home: &Path, name: &str) -> io::Result<PathBuf> {
    #[cfg(windows)]
    let default = || dirs::config_local_dir().or_else(|| local_in(std::env::var_os("USERPROFILE")));
    #[cfg(not(windows))]
    let default = dirs::config_dir;
    let config = std::env::var_os("MIST_SSH_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(default)
        .filter(|dir| dir.is_absolute())
        .ok_or_else(|| io::Error::other("an absolute host configuration directory is required"))?;
    prepare(home, &config, name)
}

/// Windows names no local folder until it exists, and a new portable copy has a
/// home of its own without one. `prepare` creates it.
#[cfg(any(windows, test))]
fn local_in(user: Option<std::ffi::OsString>) -> Option<PathBuf> {
    user.map(|user| Path::new(&user).join("AppData").join("Local"))
}

pub(super) fn prepare(home: &Path, config: &Path, name: &str) -> io::Result<PathBuf> {
    let dir = config.join("mist").join(name);
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(&dir)?;
    if !dir.symlink_metadata()?.is_dir() {
        return Err(io::Error::other("expected a configuration directory, not a link"));
    }
    let dir = dir.canonicalize()?;
    match home.canonicalize() {
        Ok(profile) if dir.starts_with(profile.as_path()) => {
            return Err(io::Error::other("host configuration must be outside the profile"));
        }
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    #[cfg(unix)]
    fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_portable_home_gets_its_local_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let user = tmp.path().join("home");
        fs::create_dir(&user).unwrap();
        let config = local_in(Some(user.clone().into())).unwrap();
        let dir = prepare(&tmp.path().join("profile"), &config, "ssh").unwrap();
        assert_eq!(dir, user.join("AppData/Local/mist/ssh").canonicalize().unwrap());
        assert_eq!(local_in(None), None);
    }
}
