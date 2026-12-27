//! Explicit offline maintenance. The startup archive supplies a trusted inventory,
//! never scripts to execute. Existing directories always survive in their entirety.
use super::{
    art::checked_read,
    assets::{Bundle, Manifest},
    downloads::MARKER,
    Result,
};
use mud_package::Package;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

fn check_marker(home: &Path, bundle: &Bundle) -> Result<()> {
    let marker = format!("{}/{MARKER}", bundle.name);
    let bytes = checked_read(home, &marker, Some(bundle.sha256.len()))
        .map_err(|e| format!("cannot read installed marker for {} ({e})", bundle.name))?;
    if bytes != bundle.sha256.as_bytes() {
        return Err(format!("installed marker for {} differs from the trusted manifest", bundle.name).into());
    }
    Ok(())
}

fn compare(home: &Path, expected: &Package) -> Result<()> {
    for (file, data) in &expected.files {
        let relative = format!("{}/{file}", expected.name);
        let bytes =
            checked_read(home, &relative, Some(data.len())).map_err(|e| format!("cannot verify {relative} ({e})"))?;
        if bytes != *data {
            return Err(format!("contents differ from the verified archive for {relative}").into());
        }
    }
    Ok(())
}

fn stage(root: &Path, bundle: &Bundle, package: &Package) -> io::Result<()> {
    fs::create_dir(root)?;
    for (file, data) in &package.files {
        let output = root.join(file);
        fs::create_dir_all(output.parent().unwrap())?;
        fs::File::create_new(output)?.write_all(data)?;
    }
    fs::File::create_new(root.join(MARKER))?.write_all(bundle.sha256.as_bytes())
}

// Atomic exchange publishes a complete replacement while preserving every
// original file (including unknown extras). No fallback to a clobbering rename.
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
fn move_to_backup(home: &Path, name: &str, backup: &Path, exchange: bool) -> io::Result<()> {
    use rustix::fs::{open, renameat_with, Mode, OFlags, RenameFlags};
    let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::RDONLY;
    let original = open(home, flags, Mode::empty())?;
    let target = open(backup, flags, Mode::empty())?;
    let operation = if exchange {
        RenameFlags::EXCHANGE
    } else {
        RenameFlags::NOREPLACE
    };
    renameat_with(original, name, target, name, operation)?;
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
fn move_to_backup(_: &Path, _: &str, _: &Path, _: bool) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "atomic asset maintenance is unavailable on this platform",
    ))
}

fn preserve(home: &Path, bundle: &Bundle, replacement: Option<&Package>) -> Result<PathBuf> {
    let backup = tempfile::Builder::new()
        .prefix(&format!(".mud-backup-{}-", bundle.name))
        .tempdir_in(home)?;
    let target = backup.path().join(&bundle.name);
    if let Some(package) = replacement {
        stage(&target, bundle, package)?;
        check_marker(backup.path(), bundle)?;
        compare(backup.path(), package)?;
    }
    // Recheck after potentially slow staging. Disable cleanup *before*
    // putting anything from the user's profile inside this directory.
    check_marker(home, bundle)?;
    let path = backup.keep();
    move_to_backup(home, &bundle.name, &path, replacement.is_some()).map_err(|e| {
        format!(
            "atomic move failed ({e}), staging directory retained at {}",
            path.display()
        )
    })?;
    Ok(target)
}

/// Lists, verifies, repairs or removes artwork. The package's own manifest says which files are right.
pub fn run(home: &Path, package: &Path, source: Option<&Path>, action: &str, name: &str) -> Result<()> {
    let trusted = Package::open(package)?;
    let index = trusted
        .files
        .get("asset-manifest.json")
        .ok_or("package has no asset manifest")?;
    let manifest = Manifest::parse(index)?;
    if action == "list" {
        for bundle in manifest.bundles() {
            let state = match home.join(&bundle.name).symlink_metadata() {
                Err(err) if err.kind() == io::ErrorKind::NotFound => "absent",
                Ok(_) if check_marker(home, bundle).is_ok() => "marked",
                _ => "unverified",
            };
            println!("{}\t{state}\t{} files", bundle.name, bundle.files.len());
        }
        return Ok(());
    }
    let bundle = manifest
        .bundles()
        .find(|b| b.name == name)
        .ok_or("unknown asset bundle")?;
    check_marker(home, bundle)?;
    match action {
        "verify" | "repair" => {
            let source = source.ok_or("asset verification and repair require --asset-dir")?;
            let archive = checked_read(source, &format!("{name}.mpackage"), Some(bundle.bytes))
                .map_err(|e| format!("cannot read {name}.mpackage from local mirror ({e})"))?;
            let expected = bundle.verify(&archive)?;
            if let Err(error) = compare(home, &expected) {
                if action == "verify" {
                    return Err(error);
                }
                let path = preserve(home, bundle, Some(&expected))?;
                println!("Repaired {name} ({error}). Original saved at {}", path.display());
            } else {
                println!("Verified {name} ({} declared files)", expected.files.len());
            }
        }
        "remove" => {
            let path = preserve(home, bundle, None)?;
            println!("Removed {name}. Original saved at {}", path.display());
        }
        _ => return Err("expected verify, repair or remove".into()),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::digest;
    use tempfile::TempDir;
    use zip::{write::SimpleFileOptions, ZipWriter};

    fn zip(path: &Path, entries: &[(&str, &[u8])]) {
        let mut z = ZipWriter::new(fs::File::create(path).unwrap());
        for (filename, data) in entries {
            z.start_file(*filename, SimpleFileOptions::default()).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }

    struct Fixture {
        root: TempDir,
        home: PathBuf,
        trusted: PathBuf,
        mirror: PathBuf,
        installed: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let home = root.path().join("profile");
            let installed = home.join("Logo");
            let mirror = root.path().join("Logo.mpackage");
            let trusted = root.path().join("Demo.mpackage");
            zip(
                &mirror,
                &[("Logo.xml", b"<MudletPackage/>"), ("art/icon.svg", b"<svg/>")],
            );
            let bytes = fs::read(&mirror).unwrap();
            let sha = digest(&bytes);
            let index = serde_json::to_vec(&serde_json::json!({
                "base":"https://example.invalid/",
                "artwork":[{"name":"Logo","bytes":bytes.len(),"sha256":sha,"files":{"art/icon.svg":6}}]
            }))
            .unwrap();
            zip(
                &trusted,
                &[("Demo.xml", b"<MudletPackage/>"), ("asset-manifest.json", &index)],
            );
            fs::create_dir_all(installed.join("art")).unwrap();
            fs::write(installed.join(MARKER), sha).unwrap();
            fs::write(installed.join("art/icon.svg"), b"<svg/>").unwrap();
            fs::write(installed.join("notes"), b"mine").unwrap();
            Self {
                root,
                home,
                trusted,
                mirror,
                installed,
            }
        }
        fn apply(&self, action: &str) -> Result<()> {
            run(&self.home, &self.trusted, Some(self.root.path()), action, "Logo")
        }
        fn backups(&self) -> Vec<PathBuf> {
            fs::read_dir(&self.home)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .filter(|p| *p != self.installed)
                .map(|p| p.join("Logo"))
                .collect()
        }
    }

    #[test]
    fn verifies_contents_and_refuses_invalid_mirrors_or_unmarked_targets() {
        let f = Fixture::new();
        f.apply("verify").unwrap();
        f.apply("repair").unwrap();
        assert!(f.backups().is_empty());
        let icon = f.installed.join("art/icon.svg");
        fs::write(&icon, b"broken").unwrap();
        assert!(f.apply("verify").is_err());
        let mut bytes = fs::read(&f.mirror).unwrap();
        bytes[0] ^= 1;
        fs::write(&f.mirror, bytes).unwrap();
        assert!(f.apply("repair").is_err());
        fs::write(f.installed.join(MARKER), "0".repeat(64)).unwrap();
        assert!(f.apply("remove").is_err());
        fs::remove_file(f.installed.join(MARKER)).unwrap();
        assert!(f.apply("remove").is_err());
        assert!(run(&f.home, &f.trusted, None, "remove", "../Logo").is_err());
        assert_eq!(fs::read(icon).unwrap(), b"broken");
        assert!(f.backups().is_empty());
    }

    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    #[test]
    fn repair_exchanges_the_whole_tree_and_removal_preserves_it() {
        let f = Fixture::new();
        fs::write(f.installed.join("art/icon.svg"), b"broken").unwrap();
        f.apply("repair").unwrap();
        f.apply("verify").unwrap();
        let original = f.backups().pop().unwrap();
        assert_eq!(fs::read(original.join("notes")).unwrap(), b"mine");
        assert_eq!(fs::read(original.join("art/icon.svg")).unwrap(), b"broken");
        assert!(!f.installed.join("notes").exists());
        run(&f.home, &f.trusted, None, "remove", "Logo").unwrap();
        assert!(!f.installed.exists());
        let backups = f.backups();
        assert_eq!(backups.len(), 2);
        let saved = backups.iter().find(|p| **p != original).unwrap();
        fs::rename(saved, &f.installed).unwrap();
        f.apply("verify").unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn refuses_links_instead_of_following_them() {
        use std::os::unix::fs::symlink;
        let f = Fixture::new();
        let outside = f.root.path().join("outside");
        fs::rename(&f.installed, &outside).unwrap();
        symlink(&outside, &f.installed).unwrap();
        assert!(f.apply("remove").is_err());
        assert!(f.apply("repair").is_err());
        fs::remove_file(&f.installed).unwrap();
        fs::create_dir(&f.installed).unwrap();
        let marker = f.installed.join(MARKER);
        symlink(outside.join(MARKER), &marker).unwrap();
        assert!(f.apply("remove").is_err());
        fs::remove_file(&marker).unwrap();
        fs::copy(outside.join(MARKER), marker).unwrap();
        symlink(outside.join("art"), f.installed.join("art")).unwrap();
        assert!(f.apply("verify").is_err());
        assert_eq!(fs::read(outside.join("art/icon.svg")).unwrap(), b"<svg/>");
        assert!(f.backups().is_empty());
    }
}
