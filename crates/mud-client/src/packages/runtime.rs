//! Local runtime installs are exact files the operator approved before any
//! Lua ran. Save their digests across profile resets. A download or file
//! replacement cannot change which bytes the package parser will consume.
use super::{Package, Path, PathBuf, Result};
use crate::{assets::digest, storage::regular};
use mud_core::script_path;
use std::{collections::HashMap, io::Read};

pub(crate) fn archive(path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    regular(path, false)?
        .take(mud_package::MAX_ARCHIVE + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > mud_package::MAX_ARCHIVE {
        return Err("package archive exceeds 48 MiB".into());
    }
    Ok(bytes)
}

/// Packages that scripts may install, by exact path and digest.
#[derive(Clone, Default)]
pub struct Allowed(HashMap<String, (PathBuf, String)>);

impl Allowed {
    /// Records the file's digest now. `open` refuses it if the file changes later.
    pub fn pin(&mut self, supplied: PathBuf) -> Result<()> {
        let path = std::path::absolute(&supplied)?;
        let bytes = archive(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let sha256 = digest(&bytes);
        for alias in [&supplied, &path] {
            alias.to_str().ok_or("package path must be UTF-8")?;
            self.0.insert(script_path(alias), (path.clone(), sha256.clone()));
        }
        Ok(())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn contains(&self, name: &str) -> bool {
        self.0.contains_key(&script_path(name.as_ref()))
    }

    pub(super) fn open(&self, name: &str) -> mlua::Result<Package> {
        let (path, expected) = self
            .0
            .get(&script_path(name.as_ref()))
            .ok_or_else(|| mlua::Error::runtime("package not authorized"))?;
        let bytes = archive(path).map_err(|e| mlua::Error::runtime(e.to_string()))?;
        if digest(&bytes) != *expected {
            return Err(mlua::Error::runtime("package SHA-256 changed since launch"));
        }
        crate::package_list::parse_local(path, &bytes).map_err(|e| mlua::Error::runtime(e.to_string()))
    }
}
