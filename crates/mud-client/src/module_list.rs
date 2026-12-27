//! Explicitly trusted startup modules. Validate both phases before running
//! the first module and activate only the copies whose bytes we verified.
use crate::{assets::digest, packages::modules, storage::Storage, Options, Result};
use mud_package::Package;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    path::{Component, Path, PathBuf},
};

const MAX_MODULES: usize = 128;
const MAX_EXPANDED: usize = 256 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    modules: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    path: PathBuf,
    sha256: String,
    preload: bool,
}

impl Manifest {
    fn open(storage: &Storage) -> Result<Self> {
        let Some(data) = storage.contents() else {
            return Ok(Self {
                version: 1,
                modules: Vec::new(),
            });
        };
        let list: Self = serde_json::from_slice(data)?;
        if list.version != 1 || list.modules.len() > MAX_MODULES {
            return Err("unsupported module list version or more than 128 entries".into());
        }
        Ok(list)
    }

    fn save(mut self, storage: &mut Storage, root: Option<&Path>) -> Result<()> {
        if let Some(root) = root {
            for entry in &mut self.modules {
                if let Ok(relative) = entry.path.strip_prefix(root) {
                    if relative.file_name().is_some()
                        && relative.components().all(|p| matches!(p, Component::Normal(_)))
                    {
                        entry.path = relative.to_owned();
                    }
                }
            }
        }
        storage.save(&serde_json::to_vec_pretty(&self)?)?;
        Ok(())
    }
}

/// Removes the entry only. The module file stays.
pub fn forget(path: &Path, name: &str) -> Result<()> {
    let mut storage = Storage::open(path)?;
    let mut list = Manifest::open(&storage)?;
    let index = list
        .modules
        .iter()
        .position(|e| e.name == name)
        .ok_or_else(|| format!("module {name} is not in the list"))?;
    list.modules.remove(index);
    list.save(&mut storage, crate::portable_data()?.as_deref())
}

pub struct Plan<T> {
    pub before: T,
    pub after: T,
}

type Verified = Vec<(PathBuf, Package)>;

/// `Direct` paths are read when installed. `Verified` ones are already checked and parsed.
pub enum Phase<'a> {
    Direct(&'a [PathBuf]),
    Verified(Verified),
}

impl Phase<'_> {
    pub fn install(self, host: &modules::Modules, lua: &mlua::Lua) -> Result<()> {
        match self {
            Self::Direct(paths) => {
                for path in paths {
                    host.install(lua, path, None)?;
                }
            }
            Self::Verified(items) => {
                for (path, package) in items {
                    host.install_parsed(lua, &path, package)?;
                }
            }
        }
        Ok(())
    }
}

fn load(path: &Path, pin: Option<&str>, remaining: &mut usize) -> Result<(String, Package)> {
    let data = modules::bytes(path)?;
    let hash = digest(&data);
    if pin.is_some_and(|pin| !pin.eq_ignore_ascii_case(&hash)) {
        return Err("module SHA-256 changed. Verify before supplying --module or --preload-module again".into());
    }
    let package = modules::parse(path, &data)?;
    let size = package.files.values().map(Vec::len).sum::<usize>().max(data.len());
    *remaining = remaining
        .checked_sub(size)
        .ok_or("module list exceeds 256 MiB expanded")?;
    Ok((hash, package))
}

pub fn resolve(options: &Options, initial: bool) -> Result<Plan<Phase<'_>>> {
    let Some(path) = &options.module_list else {
        return Ok(Plan {
            before: Phase::Direct(&options.preload_modules),
            after: Phase::Direct(&options.modules),
        });
    };
    // A profile reset or replay rewind must never silently approve edits.
    let plan = pinned(path, initial.then_some(options))?;
    Ok(Plan {
        before: Phase::Verified(plan.before),
        after: Phase::Verified(plan.after),
    })
}

/// Checks every listed module and prints the list, without running any.
pub fn verify(path: &Path) -> Result<()> {
    let plan = pinned(path, None)?;
    println!("Verified {} modules", plan.before.len() + plan.after.len());
    for (phase, items) in [("preload", plan.before), ("regular", plan.after)] {
        for (path, package) in items {
            println!(
                "{phase}\t{}\t{}",
                package.name.escape_default(),
                path.to_string_lossy().escape_default()
            );
        }
    }
    Ok(())
}

fn pinned(path: &Path, explicit: Option<&Options>) -> Result<Plan<Verified>> {
    let root = crate::portable_data()?;
    let mut storage = Storage::open(path)?;
    if storage.contents().is_none() && !explicit.is_some_and(|o| !o.preload_modules.is_empty() || !o.modules.is_empty())
    {
        return Err("module list does not exist".into());
    }
    let mut list = Manifest::open(&storage)?;
    let mut names = HashSet::new();
    for entry in &mut list.modules {
        if !names.insert(entry.name.clone()) {
            return Err("duplicate name in module list".into());
        }
        if !entry.path.is_absolute() {
            let root = root.as_ref().ok_or("relative module path outside portable mode")?;
            if entry.path.file_name().is_none() || !entry.path.components().all(|p| matches!(p, Component::Normal(_))) {
                return Err("invalid portable module path".into());
            }
            entry.path = root.join(&entry.path);
        }
    }

    let mut remaining = MAX_EXPANDED;
    let mut changes = HashMap::new();
    if let Some(options) = explicit {
        for (preload, paths) in [(true, &options.preload_modules), (false, &options.modules)] {
            for path in paths {
                let (sha256, package) =
                    load(path, None, &mut remaining).map_err(|e| format!("{}: {e}", path.display()))?;
                let name = package.name.clone();
                if changes.insert(name.clone(), package).is_some() {
                    return Err(format!("duplicate explicit module {name}").into());
                }
                let entry = Entry {
                    name,
                    path: path.clone(),
                    sha256,
                    preload,
                };
                if let Some(old) = list.modules.iter_mut().find(|e| e.name == entry.name) {
                    *old = entry;
                } else {
                    if list.modules.len() >= MAX_MODULES {
                        return Err("module list exceeds 128 entries".into());
                    }
                    list.modules.push(entry);
                }
            }
        }
    }

    let save = !changes.is_empty();
    let mut paths = HashSet::new();
    let (mut before, mut after) = (Vec::new(), Vec::new());
    for entry in &list.modules {
        if !paths.insert(&entry.path) {
            return Err("duplicate path in module list".into());
        }
        let package = match changes.remove(&entry.name) {
            Some(package) => package,
            None => {
                load(&entry.path, Some(&entry.sha256), &mut remaining)
                    .map_err(|e| format!("{}: {e}", entry.path.display()))?
                    .1
            }
        };
        if package.name != entry.name {
            return Err(format!("module name mismatch for {}", entry.path.display()).into());
        }
        let phase = if entry.preload { &mut before } else { &mut after };
        phase.push((entry.path.clone(), package));
    }
    if save {
        list.save(&mut storage, root.as_deref())?;
    }
    Ok(Plan { before, after })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn reset_and_rewind_do_not_reapprove_original_arguments() {
        let dir = tempfile::tempdir().unwrap();
        let module = dir.path().join("Boot.xml");
        let list = dir.path().join("modules.json");
        let args = [
            "localhost".into(),
            "1234".into(),
            "--module-list".into(),
            list.clone().into_os_string(),
            "--module".into(),
            module.clone().into_os_string(),
        ];
        let options = crate::parse(args.into_iter()).unwrap().unwrap();
        fs::write(&module, "<MudletPackage/>").unwrap();
        resolve(&options, true).unwrap();
        let original = fs::read(&list).unwrap();
        fs::write(module, "<MudletPackage> </MudletPackage>").unwrap();
        let error = resolve(&options, false).err().unwrap();
        assert!(error.to_string().contains("SHA-256 changed"));
        assert_eq!(fs::read(&list).unwrap(), original);
    }
}
