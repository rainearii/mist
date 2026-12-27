//! Unix has no DPAPI. The private folder keeps other users out, but a script in
//! the game can write files as the player. It cannot change a file's mode, and
//! every file it creates stays writable. So remembered access is a file that
//! was read-only from the start, and turning it off makes that file writable.
use super::{pairing::private, Config, Preferences, Result};
use std::{
    fs::{self, File, Permissions},
    io::{self, Read, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

const MODE: u32 = 0o400;

pub(super) fn bridge_key(config: &Config) -> Result<String> {
    Ok(config.token.to_string())
}

pub(super) fn read_bridge_key(path: &Path) -> Result<zeroize::Zeroizing<String>> {
    super::pairing::read(path)
}

pub(super) fn bridge_file(port: u16) -> String {
    format!("loopback-{port}.key")
}

pub(super) struct Grant {
    scope: String,
    path: PathBuf,
    // Kept open, so that access can be withdrawn even if the file was renamed.
    file: Option<File>,
}

impl Grant {
    pub(super) fn open(dir: &Path, scope: String) -> Result<Self> {
        let path = dir.join(format!("profile-{scope}.grant"));
        let file = match crate::storage::regular(&path, false) {
            Ok(file) => Some(file),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        Ok(Self { scope, path, file })
    }

    pub(super) fn read(&self) -> Result<Option<Preferences>> {
        let Some(file) = &self.file else {
            return Ok(None);
        };
        private(&file.metadata()?, MODE)?;
        let mut bytes = Vec::new();
        file.take(4096).read_to_end(&mut bytes)?;
        let (scope, settings): (String, Preferences) = serde_json::from_slice(&bytes)?;
        if scope != self.scope {
            return Err("remembered for another profile".into());
        }
        Ok(Some(settings))
    }

    pub(super) fn save(&mut self, settings: Preferences) -> Result<()> {
        let mut next = tempfile::Builder::new()
            .permissions(Permissions::from_mode(MODE))
            .tempfile_in(self.path.parent().ok_or("missing MCP directory")?)?;
        private(&next.as_file().metadata()?, MODE)?;
        next.write_all(&serde_json::to_vec(&(&self.scope, settings))?)?;
        next.as_file().sync_all()?;
        self.remove()?;
        self.file = Some(next.persist(&self.path)?);
        Ok(())
    }

    /// Withdraws the loaded file and the one now in its place, then deletes that.
    pub(super) fn remove(&mut self) -> Result<()> {
        let withdraw = |file: &File| file.set_permissions(Permissions::from_mode(0o600));
        if let Some(file) = &self.file {
            withdraw(file)?;
        }
        if let Ok(file) = crate::storage::regular(&self.path, false) {
            withdraw(&file)?;
        }
        match fs::remove_file(&self.path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e.into()),
            _ => (),
        }
        self.file = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn open(dir: &Path) -> Result<Grant> {
        Grant::open(dir, "one".into())
    }

    fn saved(dir: &Path) -> Grant {
        let mut grant = open(dir).unwrap();
        let settings = serde_json::from_str(r#"{"enabled":true,"port":4000,"remember":true}"#).unwrap();
        grant.save(settings).unwrap();
        grant
    }

    #[test]
    fn a_grant_that_a_script_could_write_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let grant = saved(dir.path());
        assert!(open(dir.path()).unwrap().read().unwrap().is_some());
        // What io.open can do: the same bytes in a new, writable file.
        let bytes = fs::read(&grant.path).unwrap();
        fs::rename(&grant.path, dir.path().join("kept")).unwrap();
        fs::write(&grant.path, bytes).unwrap();
        assert!(open(dir.path()).unwrap().read().is_err());
        fs::remove_file(&grant.path).unwrap();
        symlink(dir.path().join("kept"), &grant.path).unwrap();
        assert!(open(dir.path()).is_err());
    }

    #[test]
    fn a_grant_does_not_move_to_another_profile() {
        let dir = tempfile::tempdir().unwrap();
        let grant = saved(dir.path());
        let other = Grant::open(dir.path(), "two".into()).unwrap().path;
        fs::rename(&grant.path, other).unwrap();
        assert!(Grant::open(dir.path(), "two".into()).unwrap().read().is_err());
    }

    #[test]
    fn a_withdrawn_grant_that_was_moved_away_stays_withdrawn() {
        let dir = tempfile::tempdir().unwrap();
        let mut grant = saved(dir.path());
        let kept = dir.path().join("kept");
        fs::rename(&grant.path, &kept).unwrap();
        grant.remove().unwrap();
        fs::rename(&kept, &grant.path).unwrap();
        assert!(open(dir.path()).unwrap().read().is_err());
    }

    #[test]
    fn a_grant_put_in_place_after_loading_is_withdrawn_too() {
        let dir = tempfile::tempdir().unwrap();
        let mut late = open(dir.path()).unwrap();
        let _other = saved(dir.path());
        let copy = File::open(&late.path).unwrap();
        late.remove().unwrap();
        assert!(!late.path.exists());
        assert!(private(&copy.metadata().unwrap(), MODE).is_err());
    }
}
