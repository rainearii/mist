//! An explicitly trusted list of local startup archives. The digest detects
//! changes to a listed file, but does not authenticate the list itself.
use super::Result;
use crate::{assets::digest, package_manager::valid_name, storage::Storage};
use mud_core::hidden;
use mud_lua::package_offer::same_name;
use mud_package::Package;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::OpenOptions,
    io::Read,
    path::{Component, Path, PathBuf},
};

const MAX_PACKAGES: usize = 128;
const MAX_EXPANDED: usize = 256 * 1024 * 1024;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    packages: Vec<Entry>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    name: String,
    path: PathBuf,
    sha256: String,
}

// Keep the runtime paths absolute. Portable manifests alone can reference
// archives relative to the data directory, regardless of the list location.
impl Manifest {
    fn save(mut self, storage: &mut Storage, root: Option<&Path>) -> Result<()> {
        if let Some(root) = root {
            for entry in &mut self.packages {
                if let Ok(path) = entry.path.strip_prefix(root) {
                    if !path.as_os_str().is_empty()
                        && path.components().all(|part| matches!(part, Component::Normal(_)))
                    {
                        entry.path = path.to_owned();
                    }
                }
            }
        }
        storage.save(&serde_json::to_vec_pretty(&self)?)?;
        Ok(())
    }
}

fn is_xml(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("xml"))
}

/// A MUSHclient world has its own import, so say where that is.
fn refuse_world(path: &Path) -> Result<()> {
    if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("mcl")) {
        return Err(
            "this is a MUSHclient world, not a package. To add its connection, open More → MUSHclient world… \
                    in the desktop app's connection window. To add its triggers, aliases and timers, use Import XML in the \
                    automation editor"
                .into(),
        );
    }
    Ok(())
}

// Mudlet can emit this empty doctype after the declaration. Keep DTD
// parsing disabled. No external identifiers or entity definitions qualify.
fn automation_xml(path: &Path, bytes: &[u8]) -> Result<Package> {
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("invalid XML filename")?;
    if bytes.len() > 16 * 1024 * 1024 {
        return Err("Mudlet XML exceeds 16 MiB".into());
    }
    let text = std::str::from_utf8(bytes)?.trim_start_matches('\u{feff}').trim_start();
    let package = Package::from_xml(name, text.as_bytes())?;
    if package.scripts.is_empty()
        && package.triggers.is_empty()
        && package.aliases.is_empty()
        && package.timers.is_empty()
        && package.keys.is_empty()
        && package.buttons.is_empty()
    {
        return Err("No supported active automation in this Mudlet XML file.".into());
    }
    Ok(package)
}

/// Interpret local packages consistently across review, startup and approved Lua installs.
/// Parsing happens after any pin check, using exactly the bytes that were checked.
pub(super) fn parse_local(path: &Path, bytes: &[u8]) -> Result<Package> {
    refuse_world(path)?;
    if is_xml(path) {
        automation_xml(path, bytes)
    } else {
        Ok(Package::from_bytes(bytes)?)
    }
}

/// Inspection can use the package manager's indexed PNG reader without
/// changing the limits for startup scripts or pinned package lists.
pub(super) fn inspect_local(path: &Path) -> Result<Package> {
    refuse_world(path)?;
    if !is_xml(path) && path.metadata()?.len() > mud_package::MAX_ARCHIVE {
        return Ok(Package::from_large(std::fs::File::open(path)?)?);
    }
    read_local(path)
}

pub(super) fn read_local(path: &Path) -> Result<Package> {
    refuse_world(path)?;
    if is_xml(path) {
        let mut remaining = MAX_EXPANDED;
        Ok(read(path, None, &mut remaining)?.1)
    } else {
        Ok(Package::open(path)?)
    }
}

/// Reads and parses one archive. A pinned digest must match, and the size comes off the shared budget.
pub(crate) fn read(path: &Path, expected: Option<&str>, remaining: &mut usize) -> Result<(String, Package)> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > mud_package::MAX_ARCHIVE {
        return Err("expected a regular archive of at most 48 MiB".into());
    }
    let mut bytes = Vec::new();
    file.take(mud_package::MAX_ARCHIVE + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > mud_package::MAX_ARCHIVE {
        return Err("archive exceeds 48 MiB".into());
    }
    let sha256 = digest(&bytes);
    if expected.is_some_and(|pin| !pin.eq_ignore_ascii_case(&sha256)) {
        return Err("package SHA-256 changed. Verify the archive before updating it with --package".into());
    }
    // The caller installs this exact parsed copy, even if the path changes.
    if is_xml(path) {
        *remaining = remaining
            .checked_sub(bytes.len())
            .ok_or("package list exceeds 256 MiB expanded")?;
    }
    let package = parse_local(path, &bytes)?;
    for data in package.files.values() {
        *remaining = remaining
            .checked_sub(data.len())
            .ok_or("package list exceeds 256 MiB expanded")?;
    }
    Ok((sha256, package))
}

/// Remove one reference without opening any of the listed files. This also
/// permits recovery when an archive has moved or no longer exists.
pub fn forget(path: &Path, name: &str) -> Result<()> {
    forget_at(path, name, crate::portable_data()?.as_deref())
}

fn forget_at(path: &Path, name: &str, root: Option<&Path>) -> Result<()> {
    forget_open(Storage::open(path)?, name, root)
}

fn forget_open(mut storage: Storage, name: &str, root: Option<&Path>) -> Result<()> {
    let data = storage.contents().ok_or("package list does not exist")?;
    let mut list: Manifest = serde_json::from_slice(data)?;
    if list.version != 1 {
        return Err("unsupported package list version".into());
    }
    let index = list
        .packages
        .iter()
        .position(|item| item.name == name)
        .ok_or_else(|| format!("package {name} is not in the list"))?;
    list.packages.remove(index);
    list.save(&mut storage, root)
}

/// Explicit packages may repair missing or changed files. Resolve all
/// replacements by name before opening any of the old paths.
pub fn resolve(path: &Path, explicit: &[PathBuf]) -> Result<Vec<(PathBuf, Package)>> {
    resolve_at(path, explicit, crate::portable_data()?.as_deref())
}

fn resolve_at(path: &Path, explicit: &[PathBuf], root: Option<&Path>) -> Result<Vec<(PathBuf, Package)>> {
    Ok(resolve_open(Storage::open(path)?, explicit, root, None, &[])?
        .into_iter()
        .map(|(path, _, package)| (path, package))
        .collect())
}

/// A connected profile can override or suppress entries without changing a
/// shared startup list. Skip overridden archives even if they have vanished.
pub(crate) fn for_profile(
    path: &Path,
    explicit: &[PathBuf],
    overrides: &[String],
) -> Result<Vec<(PathBuf, String, Package)>> {
    resolve_open(
        Storage::open(path)?,
        explicit,
        crate::portable_data()?.as_deref(),
        None,
        overrides,
    )
}

fn check_name(name: &str) -> Result<()> {
    if valid_name(name) {
        return Ok(());
    }
    Err(format!("the package name {name:?} has characters that names cannot have or that are hidden").into())
}

fn resolve_open(
    mut storage: Storage,
    explicit: &[PathBuf],
    root: Option<&Path>,
    expected: Option<&str>,
    overrides: &[String],
) -> Result<Vec<(PathBuf, String, Package)>> {
    let mut list = match storage.contents() {
        Some(data) => serde_json::from_slice::<Manifest>(data)?,
        None => Manifest {
            version: 1,
            packages: Vec::new(),
        },
    };
    if list.version != 1 {
        return Err("unsupported package list version".into());
    }
    if list.packages.len() > MAX_PACKAGES || explicit.len() > MAX_PACKAGES {
        return Err("package list exceeds 128 entries".into());
    }
    let mut indices = HashMap::new();
    for (index, entry) in list.packages.iter_mut().enumerate() {
        if let Some(root) = root {
            if entry.path.is_relative() {
                if entry.path.file_name().is_none()
                    || !entry
                        .path
                        .components()
                        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
                {
                    return Err("invalid relative archive path in portable package list".into());
                }
                entry.path = root.join(&entry.path);
            }
        }
        if !entry.path.is_absolute() || entry.sha256.len() != 64 || !entry.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err("invalid package list path or SHA-256".into());
        }
        if indices.insert(entry.name.clone(), index).is_some() {
            return Err("duplicate name in package list".into());
        }
    }

    let mut remaining = MAX_EXPANDED;
    let mut replacements = HashMap::new();
    for path in explicit {
        let path = std::path::absolute(path)?;
        let (sha256, package) =
            read(&path, expected, &mut remaining).map_err(|err| format!("{}: {err}", path.display()))?;
        let name = package.name.clone();
        if replacements.keys().any(|other: &String| same_name(other, &name)) {
            return Err(format!("duplicate explicit package {name:?}").into());
        }
        replacements.insert(name.clone(), package);
        // On Windows these would be the same file.
        let listed = indices
            .get(&name)
            .copied()
            .or_else(|| list.packages.iter().position(|p| same_name(&p.name, &name)));
        if listed.is_none() {
            check_name(&name)?;
        }
        let entry = Entry {
            name: name.clone(),
            path,
            sha256,
        };
        if let Some(index) = listed {
            list.packages[index] = entry;
        } else {
            if list.packages.len() >= MAX_PACKAGES {
                return Err("package list exceeds 128 entries".into());
            }
            list.packages.push(entry);
        }
    }

    let mut paths = HashSet::new();
    let mut packages = Vec::new();
    for entry in &list.packages {
        if !paths.insert(&entry.path) {
            return Err("duplicate path in package list".into());
        }
        if overrides.iter().any(|name| same_name(name, &entry.name)) {
            continue;
        }
        let package = match replacements.remove(&entry.name) {
            Some(package) => package,
            None => {
                read(&entry.path, Some(&entry.sha256), &mut remaining)
                    .map_err(|err| format!("{}: {err}", entry.path.display()))?
                    .1
            }
        };
        if package.name != entry.name {
            return Err(format!("package name mismatch for {}", entry.path.display()).into());
        }
        packages.push((entry.path.clone(), entry.sha256.to_ascii_lowercase(), package));
    }
    if !explicit.is_empty() {
        list.save(&mut storage, root)?;
    }
    Ok(packages)
}

// The desktop reviews both the list revision and the exact proposed bytes.
// A changed list, including a new list at a formerly absent path, must be
// reviewed again. Storage also checks for races during publication.
pub fn manage(args: &[std::ffi::OsString]) -> Result<()> {
    let (path, action) = args.split_first().ok_or("missing package list")?;
    let result = manage_at(Path::new(path), action, crate::portable_data()?.as_deref())?;
    println!("{result}");
    Ok(())
}

fn preview(package: &Package) -> Vec<String> {
    // Show sample names, never source code, command bodies or host details.
    let short = |s: &str| s.chars().filter(|&c| !hidden(c)).take(80).collect::<String>();
    let mut lines = Vec::new();
    macro_rules! names {
        ($items:expr, $label:literal) => {
            if !$items.is_empty() {
                let mut names = $items
                    .iter()
                    .take(4)
                    .map(|item| short(&item.name))
                    .collect::<Vec<_>>();
                if $items.len() > names.len() {
                    names.push("…".into());
                }
                lines.push(format!("{} · {}", $label, names.join(", ")));
            }
        };
    }
    names!(package.scripts, "Scripts");
    names!(package.triggers, "Triggers");
    names!(package.aliases, "Aliases");
    names!(package.keys, "Keys");
    names!(package.timers, "Timers");
    names!(package.buttons, "Buttons");
    lines.extend(
        package
            .skipped
            .iter()
            .take(4)
            .map(|reason| format!("Skipped · {}", short(reason))),
    );
    lines
}

fn manage_at(path: &Path, args: &[std::ffi::OsString], root: Option<&Path>) -> Result<serde_json::Value> {
    let storage = Storage::open(path)?;
    let revision = storage.contents().map(digest).unwrap_or_else(|| "new".into());
    let unchanged = |value: &std::ffi::OsString| -> Result<()> {
        if value.to_str() != Some(revision.as_str()) {
            return Err("Package list changed. Review again.".into());
        }
        Ok(())
    };
    match args {
        [flag, archive, sha, rev] if flag == "--pin" => {
            unchanged(rev)?;
            let sha = sha.to_str().ok_or("invalid digest")?;
            resolve_open(storage, &[PathBuf::from(archive)], root, Some(sha), &[])?;
            return Ok(serde_json::Value::Null);
        }
        [flag, name, rev] if flag == "--forget" => {
            unchanged(rev)?;
            forget_open(storage, name.to_str().ok_or("invalid package name")?, root)?;
            return Ok(serde_json::Value::Null);
        }
        _ => {}
    }
    let list = match storage.contents() {
        Some(data) => serde_json::from_slice::<Manifest>(data)?,
        None => Manifest {
            version: 1,
            packages: vec![],
        },
    };
    if list.version != 1 || list.packages.len() > MAX_PACKAGES {
        return Err("unsupported package list".into());
    }
    let candidate = match args {
        [] => serde_json::Value::Null,
        [flag, path] if flag == "--review" => {
            let mut remaining = MAX_EXPANDED;
            let (sha, package) = read(Path::new(path), None, &mut remaining)?;
            let xml = is_xml(Path::new(path)).then(|| preview(&package));
            check_name(&package.name)?;
            let replaces = list
                .packages
                .iter()
                .map(|p| &p.name)
                .find(|n| same_name(n, &package.name));
            serde_json::json!({"xml":xml,"name":package.name,"replaces":replaces,"version":package.info.get("version").map(|v|v.chars().filter(|&c| !hidden(c)).take(150).collect::<String>()),
                "sha256":sha,"files":package.files.len(),"scripts":package.scripts.len(),"triggers":package.triggers.len(),"aliases":package.aliases.len(),
                "timers":package.timers.len(),"keys":package.keys.len(),"buttons":package.buttons.len(),"skipped":package.skipped.len()})
        }
        _ => return Err("expected --review PATH, --pin PATH SHA256 REV or --forget NAME REV".into()),
    };
    Ok(serde_json::json!({"revision":revision,"packages":list.packages,"candidate":candidate}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Write};
    use zip::{write::SimpleFileOptions, ZipWriter};

    fn archive(path: &Path, name: &str, code: &str) {
        let mut zip = ZipWriter::new(fs::File::create(path).unwrap());
        zip.start_file(format!("{name}.xml"), SimpleFileOptions::default())
            .unwrap();
        write!(zip, "<MudletPackage><ScriptPackage><Script><name>boot</name><script>{code}</script></Script></ScriptPackage></MudletPackage>").unwrap();
        zip.finish().unwrap();
    }

    #[test]
    fn pinned_profile_reads_only_active_automation_and_checks_original_bytes() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let list = root.join("packages.json");
        let xml = root.join("Harbour.XML");
        let source = r#"<?xml version="1.0"?>
<!DOCTYPE MudletPackage>
<MudletPackage><HostPackage><Host><password>private</password></Host></HostPackage>
<ScriptPackage><Script><name>Login</name><script>error("never during review")</script></Script></ScriptPackage>
<AliasPackage><AliasGroup isActive="no"><Alias><name>Inactive</name></Alias></AliasGroup>
<Alias><name>Test</name><regex>^test$</regex><command>look</command></Alias></AliasPackage></MudletPackage>"#;
        fs::write(&xml, source).unwrap();
        let view = manage_at(&list, &["--review".into(), xml.clone().into()], Some(root)).unwrap();
        assert_eq!(
            view["candidate"]["xml"],
            serde_json::json!(["Scripts · Login", "Aliases · Test"])
        );
        assert!(!view.to_string().contains("private") && !view.to_string().contains("never during review"));
        assert!(!list.exists());
        let args = [
            "--pin".into(),
            xml.clone().into(),
            digest(source.as_bytes()).into(),
            "new".into(),
        ];
        fs::write(&xml, source.replace("private", "changed")).unwrap();
        assert!(manage_at(&list, &args, Some(root)).is_err());
        fs::write(&xml, source).unwrap();
        manage_at(&list, &args, Some(root)).unwrap();
        let entries = resolve_at(&list, &[], Some(root)).unwrap();
        let package = &entries[0].1;
        assert!(package.files.is_empty());
        assert_eq!(package.name, "Harbour");
        assert_eq!(package.aliases[0].command, "look");
        fs::write(&xml, source.replace("look", "inventory")).unwrap();
        assert!(resolve_at(&list, &[], Some(root)).is_err());
        for bad in [
            "<map/>",
            "<MudletPackage/>",
            "<!DOCTYPE MudletPackage SYSTEM 'external'><MudletPackage/>",
        ] {
            assert!(automation_xml(&xml, bad.as_bytes()).is_err());
        }
    }

    #[test]
    fn offline_review_checks_archive_and_list_before_committing() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let list = root.join("packages.json");
        let archive_path = root.join("one.mpackage");
        let review = || manage_at(&list, &["--review".into(), archive_path.clone().into()], Some(root)).unwrap();
        archive(&archive_path, "One", "error('never run')");
        let view = review();
        assert_eq!(view["revision"], "new");
        assert!(!list.exists());
        let args = [
            "--pin".into(),
            archive_path.clone().into(),
            view["candidate"]["sha256"].as_str().unwrap().into(),
            "new".into(),
        ];
        archive(&archive_path, "One", "changed()");
        assert!(manage_at(&list, &args, Some(root)).is_err());
        assert!(!list.exists());
        archive(&archive_path, "One", "error('never run')");
        manage_at(&list, &args, Some(root)).unwrap();
        assert!(manage_at(&list, &args, Some(root)).is_err());
        let saved = review();
        assert_eq!(saved["packages"][0]["path"], "one.mpackage");
        fs::remove_file(archive_path).unwrap();
        manage_at(
            &list,
            &[
                "--forget".into(),
                "One".into(),
                saved["revision"].as_str().unwrap().into(),
            ],
            Some(root),
        )
        .unwrap();
        assert_eq!(
            manage_at(&list, &[], Some(root)).unwrap()["packages"],
            serde_json::json!([])
        );
    }

    #[test]
    fn portable_list_survives_moves_and_keeps_external_archives_pinned() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("original");
        fs::create_dir_all(root.join("lists")).unwrap();
        let list = root.join("lists/startup.json");
        let inside = root.join("game.zip");
        let outside = tmp.path().join("external.zip");
        archive(&inside, "A", "");
        archive(&outside, "B", "");
        resolve_at(&list, &[inside.clone(), outside.clone()], None).unwrap();
        resolve_at(&list, std::slice::from_ref(&outside), Some(&root)).unwrap();
        let saved = fs::read(&list).unwrap();
        let manifest: Manifest = serde_json::from_slice(&saved).unwrap();
        assert_eq!(manifest.packages[0].path, Path::new("game.zip"));
        assert_eq!(manifest.packages[1].path, outside);
        assert!(resolve_at(&list, &[], None).is_err());

        let moved = tmp.path().join("new drive");
        fs::rename(&root, &moved).unwrap();
        let list = moved.join("lists/startup.json");
        let loaded = resolve_at(&list, &[], Some(&moved)).unwrap();
        assert_eq!(loaded[0].0, moved.join("game.zip"));
        assert_eq!(loaded[1].0, outside);
        assert_eq!(fs::read(&list).unwrap(), saved);
        archive(&outside, "B", "changed()");
        assert!(resolve_at(&list, &[], Some(&moved))
            .unwrap_err()
            .to_string()
            .contains("SHA-256"));
        forget_at(&list, "B", Some(&moved)).unwrap();
        assert_eq!(resolve_at(&list, &[], Some(&moved)).unwrap().len(), 1);
    }

    #[test]
    fn portable_relative_paths_cannot_traverse_to_sibling_archives() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("data");
        let list = root.join("startup.json");
        let outside = tmp.path().join("external.zip");
        archive(&outside, "A", "");
        resolve_at(&list, &[outside], Some(&root)).unwrap();
        let mut manifest: Manifest = serde_json::from_slice(&fs::read(&list).unwrap()).unwrap();
        manifest.packages[0].path = "../external.zip".into();
        let saved = serde_json::to_vec_pretty(&manifest).unwrap();
        fs::write(&list, &saved).unwrap();
        assert!(resolve_at(&list, &[], Some(&root)).is_err());
        assert_eq!(fs::read(&list).unwrap(), saved);
    }

    #[test]
    fn startup_order_survives_updates_and_moved_archives() {
        let dir = tempfile::tempdir().unwrap();
        let list = dir.path().join("startup.json");
        let a = dir.path().join("a.zip");
        let b = dir.path().join("b.zip");
        archive(&a, "A", "error('never run during resolution')");
        archive(&b, "B", "");
        resolve(&list, &[a.clone(), b.clone()]).unwrap();
        let saved = fs::read(&list).unwrap();
        let loaded = resolve(&list, &[]).unwrap();
        assert_eq!(loaded[0].1.name, "A");
        archive(&a, "A", "changed()");
        assert!(resolve(&list, &[]).unwrap_err().to_string().contains("SHA-256"));
        assert_eq!(fs::read(&list).unwrap(), saved);
        resolve(&list, std::slice::from_ref(&a)).unwrap();
        assert_eq!(resolve(&list, &[]).unwrap()[0].1.scripts[0].code, "changed()");
        fs::remove_file(&a).unwrap();
        let replacement = dir.path().join("new.zip");
        archive(&replacement, "A", "updated()");
        resolve(&list, std::slice::from_ref(&replacement)).unwrap();
        let restored = resolve(&list, &[]).unwrap();
        assert_eq!(restored[0].0, replacement);
        assert_eq!(restored[1].0, b);
    }

    #[test]
    fn forget_does_not_require_archives_or_delete_files() {
        let dir = tempfile::tempdir().unwrap();
        let list = dir.path().join("startup.json");
        let a = dir.path().join("a.zip");
        let b = dir.path().join("b.zip");
        archive(&a, "A", "");
        archive(&b, "B", "");
        resolve(&list, &[a.clone(), b.clone()]).unwrap();
        fs::remove_file(a).unwrap();
        forget(&list, "B").unwrap();
        assert!(b.is_file());
        assert!(forget(&list, "B").is_err());
        forget(&list, "A").unwrap();
        assert!(resolve(&list, &[]).unwrap().is_empty());
    }

    #[test]
    fn rejects_partial_updates_and_invalid_manifests() {
        let dir = tempfile::tempdir().unwrap();
        let list = dir.path().join("startup.json");
        let a = dir.path().join("a.zip");
        let b = dir.path().join("b.zip");
        archive(&a, "A", "");
        archive(&b, "B", "");
        resolve(&list, std::slice::from_ref(&a)).unwrap();
        let saved = fs::read(&list).unwrap();
        fs::remove_file(a).unwrap();
        assert!(resolve(&list, std::slice::from_ref(&b)).is_err());
        assert_eq!(fs::read(&list).unwrap(), saved);
        assert!(resolve(&list, &[b.clone(), b]).is_err());
        for bad in [
            r#"{"version":2,"packages":[]}"#,
            r#"{"version":1,"packages":[{"name":"B","path":"b.zip","sha256":"bad"}]}"#,
        ] {
            fs::write(&list, bad).unwrap();
            assert!(resolve(&list, &[]).is_err());
            assert_eq!(fs::read_to_string(&list).unwrap(), bad);
        }
    }

    #[test]
    fn a_startup_package_name_is_checked_and_replaces_one_in_other_case() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let list = root.join("packages.json");
        let review = |path: &Path| manage_at(&list, &["--review".into(), path.into()], Some(root));
        let pin = |path: &Path, view: &serde_json::Value| {
            let text = |v: &serde_json::Value| std::ffi::OsString::from(v.as_str().unwrap());
            let args = [
                "--pin".into(),
                path.into(),
                text(&view["candidate"]["sha256"]),
                text(&view["revision"]),
            ];
            manage_at(&list, &args, Some(root))
        };
        let (old, new, bad) = (
            root.join("a.mpackage"),
            root.join("b.mpackage"),
            root.join("c.mpackage"),
        );
        archive(&old, "Mapper", "");
        archive(&new, "mapper", "x=1");
        archive(&bad, "Map\u{200b}per", "");
        let view = review(&old).unwrap();
        assert!(view["candidate"]["replaces"].is_null());
        pin(&old, &view).unwrap();
        let view = review(&new).unwrap();
        assert_eq!(view["candidate"]["replaces"], "Mapper");
        pin(&new, &view).unwrap();
        let names: Vec<_> = resolve_at(&list, &[], Some(root))
            .unwrap()
            .into_iter()
            .map(|p| p.1.name)
            .collect();
        assert_eq!(names, ["mapper"]);
        assert!(!review(&bad).unwrap_err().to_string().contains(hidden));
        let mut zip = ZipWriter::new(fs::File::create(&old).unwrap());
        zip.start_file("config.lua", SimpleFileOptions::default()).unwrap();
        write!(zip, "mpackage = \"Other\"\nversion = \"1.0\u{202e}9.9\"").unwrap();
        zip.start_file("a.xml", SimpleFileOptions::default()).unwrap();
        write!(zip, "<MudletPackage/>").unwrap();
        zip.finish().unwrap();
        assert_eq!(review(&old).unwrap()["candidate"]["version"], "1.09.9");
        let view = serde_json::json!({"revision":view_revision(&list), "candidate":{"sha256":digest(&fs::read(&bad).unwrap())}});
        assert!(pin(&bad, &view).unwrap_err().to_string().contains("hidden"));
    }

    fn view_revision(list: &Path) -> String {
        manage_at(list, &[], None).unwrap()["revision"].as_str().unwrap().into()
    }
}
