//! Package files that scripts have written to. Mudlet unpacks archives, so
//! packages may save settings over a file they ship. Archives stay mounted
//! here: the first write copies the file into the profile folder, and that
//! copy is used from then on.
//!
//! The list records the digest of each shipped file it replaced. A copy
//! counts only while the archive still ships those same bytes, so neither an
//! unrelated file in the folder nor an old copy can stand in for a new version.
use crate::storage::{self, Storage};
use mlua::{Lua, Table};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const LIST: &str = ".mist-package-files.json";
const LIMIT: usize = 4096;
type List = BTreeMap<String, String>;

fn digest(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn parse(storage: &Storage) -> io::Result<List> {
    Ok(match storage.contents() {
        Some(bytes) => serde_json::from_slice(bytes)?,
        None => List::new(),
    })
}

/// Read once per package, as only listed files need a look at the disk.
pub(super) struct Saved(List);

impl Saved {
    pub(super) fn open(home: &Path) -> Self {
        let list = Storage::open(&home.join(LIST)).and_then(|storage| parse(&storage));
        Self(list.unwrap_or_else(|error| {
            eprintln!("{LIST}: {error}. Files saved by packages are not used");
            List::new()
        }))
    }

    /// Whether the copy on disk replaces this shipped file.
    pub(super) fn replaces(&self, home: &Path, file: &str, shipped: &[u8]) -> bool {
        self.0.get(file).is_some_and(|known| *known == digest(shipped))
            && storage::regular(&home.join(file), false).is_ok()
    }
}

// Pictures, models and shaders are drawn from the reviewed archive, and asset
// lists and nested packages are approved by it. A copy would have no effect.
fn fixed(file: &str) -> bool {
    let name = file.rsplit('/').next().unwrap_or(file).to_ascii_lowercase();
    name == "asset-manifest.json"
        || [".png", ".svg", ".glb", ".frag", ".mpackage"]
            .iter()
            .any(|ext| name.ends_with(ext))
}

/// Where notices about these files go.
pub(super) struct Output(pub(super) std::rc::Weak<RefCell<mud_lua::console::Windows>>);

/// Moves a file that is not this package version's own out of the way.
fn set_aside(path: &Path, data: &[u8]) -> io::Result<Option<PathBuf>> {
    let Ok(found) = path.symlink_metadata() else {
        return Ok(None);
    };
    if found.is_dir() {
        return Err(io::Error::other("a folder has this name"));
    }
    if found.is_file() && found.len() == data.len() as u64 && std::fs::read(path)? == data {
        return Ok(None);
    }
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path
        .extension()
        .map_or_else(String::new, |e| format!(".{}", e.to_string_lossy()));
    let day = crate::backups::today();
    for number in 1..1000 {
        let count = if number > 1 {
            format!("-{number}")
        } else {
            String::new()
        };
        let to = path.with_file_name(format!("{stem}.before-{day}{count}{extension}"));
        if to.symlink_metadata().is_err() {
            std::fs::rename(path, &to)?;
            return Ok(Some(to));
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// A virus scanner may still have the file that this one replaces open.
fn persist(next: tempfile::NamedTempFile, path: &Path) -> io::Result<()> {
    let mut next = Some(next);
    storage::while_in_use(|| match next.take().ok_or(io::ErrorKind::NotFound)?.persist(path) {
        Ok(_) => Ok(()),
        Err(refused) => {
            next = Some(refused.file);
            Err(refused.error)
        }
    })
}

/// Gives the new place of another file that had this name.
fn copy(home: &Path, file: &str, data: &[u8]) -> io::Result<Option<PathBuf>> {
    if fixed(file) {
        return Err(io::Error::other("package resources are read-only"));
    }
    let mut storage = Storage::open(&home.join(LIST))?;
    let mut list = parse(&storage)?;
    let before = serde_json::to_vec_pretty(&list)?;
    list.insert(file.to_owned(), digest(data));
    if list.len() > LIMIT {
        return Err(io::Error::other("too many saved package files"));
    }
    let path = home.join(file);
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(parent)?;
    let mut next = tempfile::NamedTempFile::new_in(parent)?;
    next.write_all(data)?;
    next.as_file().sync_all()?;
    // The list goes first: a listed file that is missing does no harm, but a
    // file that is not listed would be ignored after a restart.
    let list = serde_json::to_vec_pretty(&list)?;
    let aside = set_aside(&path, data)?;
    let saved = match storage.save(&list) {
        Ok(()) => persist(next, &path).map_err(|error| (error, storage.save(&before).is_ok())),
        Err(error) => Err((error, true)),
    };
    if let Err((error, unlisted)) = saved {
        // The other file gets its name back, but never while it is listed:
        // it would then stand in for the package's own.
        if let Some(aside) = aside.filter(|_| unlisted && path.symlink_metadata().is_err()) {
            std::fs::rename(aside, &path)?;
        }
        return Err(error);
    }
    Ok(aside)
}

/// Tells the player that a package took over the name of another file.
fn announce(lua: &Lua, path: &str, aside: Option<PathBuf>) {
    let windows = lua.app_data_ref::<Output>().and_then(|output| output.0.upgrade());
    if let (Some(aside), Some(windows)) = (aside, windows) {
        let message = format!(
            "A package now saves to {path}.\nThe file that was there was renamed to {}\n",
            aside.display()
        );
        crate::attempts::print(&windows, &message);
    }
}

/// Replaces a package's file whether or not the archive ships one.
pub(super) fn replace(lua: &Lua, home: &str, file: &str, data: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    let path = format!("{home}/{file}");
    let files: Table = lua.named_registry_value(mud_lua::profile::PACKAGE_RESOURCES)?;
    let saved: Table = lua.named_registry_value(mud_lua::profile::PACKAGE_SAVED)?;
    if saved.raw_get::<Option<bool>>(path.as_str())? != Some(true) {
        let shipped: Option<mlua::LuaString> = files.raw_get(path.as_str())?;
        let shipped = shipped.map_or_else(Vec::new, |data| data.as_bytes().to_vec());
        let aside = copy(Path::new(home), file, &shipped)?;
        files.raw_set(path.as_str(), mlua::Value::Nil)?;
        saved.raw_set(path.as_str(), true)?;
        announce(lua, &path, aside);
    }
    let path = Path::new(home).join(file);
    let folder = path.parent().ok_or("no folder")?;
    // A script may have removed the folder.
    std::fs::create_dir_all(folder)?;
    let mut next = tempfile::NamedTempFile::new_in(folder)?;
    next.write_all(data)?;
    next.as_file().sync_all()?;
    persist(next, &path)?;
    Ok(())
}

/// Drops the copies in a package folder that is gone from the list.
pub(super) fn forget(home: &Path, name: &str) -> io::Result<()> {
    let mut storage = Storage::open(&home.join(LIST))?;
    let mut list = parse(&storage)?;
    let count = list.len();
    list.retain(|file, _| file.split_once('/').is_none_or(|(folder, _)| folder != name));
    if list.len() == count {
        return Ok(());
    }
    storage.save(&serde_json::to_vec_pretty(&list)?)
}

/// `own(path)` turns a mounted file into an ordinary one on disk, or returns
/// nil and the reason.
pub(super) fn install(lua: &Lua, files: &Table) -> mlua::Result<(mlua::Function, Table)> {
    let saved = lua.create_table()?;
    lua.set_named_registry_value(mud_lua::profile::PACKAGE_SAVED, &saved)?;
    let copy = lua.create_function(|lua, (path, data): (String, mlua::LuaString)| {
        let home: String = lua.globals().get::<mlua::Function>("getMudletHomeDir")?.call(())?;
        let file = path.strip_prefix(&home).and_then(|rest| rest.strip_prefix('/'));
        let result = match file {
            Some(file) => copy(Path::new(&home), file, &data.as_bytes()),
            None => Err(io::Error::other("package resources are read-only")),
        };
        Ok(match result {
            Ok(aside) => {
                announce(lua, &path, aside);
                (Some(true), None)
            }
            Err(error) => (None, Some(error.to_string())),
        })
    })?;
    let own = lua
        .load(
            r#"
            local files, saved, copy = ...
            local type = type
            return function(path)
                local data = files[path]
                if type(data) ~= "string" then return nil, "package resources are read-only" end
                local ok, err = copy(path, data)
                if not ok then return nil, err end
                files[path], saved[path] = nil, true
                return true
            end
        "#,
        )
        .call((files, &saved, copy))?;
    Ok((own, saved))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_save_leaves_the_players_file_where_it_is() {
        // Another window holds the lock, or a folder is in its place.
        for busy in [true, false] {
            let home = tempfile::tempdir().unwrap();
            let lock = home.path().join(format!(".{LIST}.lock"));
            let _held = if busy {
                let file = std::fs::File::create(&lock).unwrap();
                file.lock().unwrap();
                Some(file)
            } else {
                std::fs::create_dir(&lock).unwrap();
                None
            };
            let own = home.path().join("settings.lua");
            std::fs::write(&own, "mine").unwrap();
            copy(home.path(), "settings.lua", b"package").unwrap_err();
            assert_eq!(std::fs::read(&own).unwrap(), b"mine", "busy={busy}");
            assert_eq!(std::fs::read_dir(home.path()).unwrap().count(), 2, "busy={busy}");
        }
    }
}
