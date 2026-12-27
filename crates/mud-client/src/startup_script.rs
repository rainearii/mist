//! The launcher reviews a specific text file. Execute only the bytes checked
//! here, including when a reset or a replay rewind runs the script again.
use crate::{profile_save::review::revision, Result};
use std::{ffi::OsStr, fs, io::Read, path::Path};

const MAX_BYTES: u64 = 2 * 1024 * 1024;

pub fn read(path: &Path, expected: Option<&OsStr>) -> Result<Vec<u8>> {
    let Some(expected) = expected else {
        return Ok(fs::read(path)?);
    };
    let invalid = "startup script changed after review. Review it again before connecting";
    if !path.symlink_metadata()?.is_file() {
        return Err(invalid.into());
    }
    let mut bytes = Vec::new();
    crate::storage::regular(path, false)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES
        || bytes.contains(&0)
        || std::str::from_utf8(&bytes).is_err()
        || Some(revision(&bytes).as_str()) != expected.to_str()
    {
        return Err(invalid.into());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changed_scripts_cannot_run_under_old_approval() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("login.lua");
        let original = b"echo('ready')";
        fs::write(&file, original).unwrap();
        let digest = revision(original);
        assert_eq!(read(&file, Some(digest.as_ref())).unwrap(), original);
        fs::write(&file, b"echo('changed')").unwrap();
        assert!(read(&file, Some(digest.as_ref())).is_err());
        assert_eq!(read(&file, None).unwrap(), b"echo('changed')");
        for bytes in [vec![0], vec![0xff], vec![b' '; MAX_BYTES as usize + 1]] {
            fs::write(&file, &bytes).unwrap();
            assert!(read(&file, Some(revision(&bytes).as_ref())).is_err());
        }
    }
}
