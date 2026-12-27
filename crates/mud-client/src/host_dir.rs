//! Private folders for what this computer remembers outside any profile, so
//! that sharing or replacing a profile cannot bring its own answers.
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// `mist/<name>` in the host's configuration folder.
pub(super) fn open(home: &Path, name: &str) -> io::Result<PathBuf> {
    #[cfg(windows)]
    let default = dirs::config_local_dir;
    #[cfg(not(windows))]
    let default = dirs::config_dir;
    let config = std::env::var_os("MIST_SSH_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(default)
        .filter(|dir| dir.is_absolute())
        .ok_or_else(|| io::Error::other("an absolute host configuration directory is required"))?;
    prepare(home, &config, name)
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
