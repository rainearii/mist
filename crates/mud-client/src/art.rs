//! Resolve manifest paths exactly. A trusted startup package may also draw
//! runtime SVGs in its profile directory or one named child.
use crate::{assets::Manifest, glb};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

/// Clones share their mounts, so a package installed while the client runs
/// can add its art to what the page reads.
#[derive(Clone)]
pub struct Art {
    home: PathBuf,
    prefix: String,
    mounts: Arc<RwLock<Mounts>>,
}

#[derive(Default)]
struct Mounts {
    images: HashMap<String, Image>,
    generated: HashMap<String, PathBuf>,
    embedded: HashMap<String, (&'static str, Vec<u8>)>,
    lazy: HashMap<String, mud_package::LazyImages>,
    /// By `Package/file`. Only map_shaders.rs hands these out.
    shaders: HashMap<String, Shader>,
    fonts: crate::package_fonts::Fonts,
}

#[derive(Clone)]
pub struct Shader {
    pub package: String,
    pub digest: String,
    pub source: String,
}

struct Image {
    bundle: String,
    digest: String,
    file: String,
    size: usize,
    mime: &'static str,
}

impl Art {
    pub fn new(home: &Path) -> Self {
        Self {
            home: home.into(),
            prefix: key(&home.to_string_lossy()).into_owned(),
            mounts: Arc::default(),
        }
    }

    /// Everything a package brings except its asset manifest.
    pub fn mount(&self, package: &mud_package::Package) {
        self.unmount(&package.name);
        self.allow_generated(&package.name);
        if let Some(images) = &package.lazy {
            self.mount_images(&package.name, images.clone());
        }
        for (file, data) in &package.files {
            self.mount_artwork(&package.name, file, data);
            self.mount_shader(&package.name, file, data);
            self.mounts.write().unwrap().fonts.add(&package.name, file, data);
        }
    }

    pub fn fonts<T>(&self, read: impl FnOnce(&crate::package_fonts::Fonts) -> T) -> T {
        read(&self.mounts.read().unwrap().fonts)
    }

    pub fn unmount(&self, package: &str) {
        let folder = format!("{}/{package}", self.prefix);
        let mut mounts = self.mounts.write().unwrap();
        mounts.generated.remove(&folder);
        mounts.lazy.remove(package);
        mounts.fonts.remove(package);
        mounts.shaders.retain(|_, shader| shader.package != package);
        mounts
            .embedded
            .retain(|path, _| !path.strip_prefix(&folder).is_some_and(|rest| rest.starts_with('/')));
    }

    fn allow_generated(&self, package_name: &str) {
        if safe_stem(package_name) {
            self.mounts.write().unwrap().generated.insert(
                format!("{}/{}", self.prefix, package_name),
                self.home.join(package_name),
            );
        }
    }

    // Match only reviewed archive entries. Never look up a nested disk path.
    fn mount_artwork(&self, package: &str, file: &str, data: &[u8]) {
        let Some((_, ext)) = file.rsplit_once('.') else { return };
        let mime = if ext.eq_ignore_ascii_case("png")
            && data.starts_with(b"\x89PNG\r\n\x1a\n")
            && data.len() <= 4 * 1024 * 1024
        {
            "image/png"
        } else if ext.eq_ignore_ascii_case("svg") && data.len() <= 4 * 1024 * 1024 && embedded_svg(data) {
            "image/svg+xml"
        } else if ext.eq_ignore_ascii_case("glb") && data.len() <= glb::MAX_BYTES {
            glb::MIME
        } else {
            return;
        };
        self.mounts
            .write()
            .unwrap()
            .embedded
            .insert(format!("{}/{package}/{file}", self.prefix), (mime, data.to_vec()));
    }

    // Every directive is refused, so a shader cannot rewrite the code around
    // it or ask for an extension.
    fn mount_shader(&self, package: &str, file: &str, data: &[u8]) {
        let text = |c: &u8| matches!(c, b'\t' | b'\n' | b'\r' | b' '..=b'~') && *c != b'#';
        if !file.to_ascii_lowercase().ends_with(".frag")
            || data.len() > 16 * 1024
            || data.trim_ascii().is_empty()
            || !data.iter().all(text)
        {
            return;
        }
        let shader = Shader {
            package: package.into(),
            digest: Sha256::digest(data).iter().map(|byte| format!("{byte:02x}")).collect(),
            source: String::from_utf8_lossy(data).into_owned(),
        };
        self.mounts
            .write()
            .unwrap()
            .shaders
            .insert(format!("{package}/{file}"), shader);
    }

    pub fn shader(&self, path: &str) -> Option<Shader> {
        self.mounts.read().unwrap().shaders.get(path).cloned()
    }

    fn mount_images(&self, package: &str, images: mud_package::LazyImages) {
        self.mounts.write().unwrap().lazy.insert(package.to_owned(), images);
    }

    fn generated_svg(mounts: &Mounts, path: &str) -> io::Result<(&'static str, Vec<u8>)> {
        let (prefix, file) = path.rsplit_once('/').ok_or(io::ErrorKind::NotFound)?;
        let (root, relative) = if let Some(root) = mounts.generated.get(prefix) {
            (root, file)
        } else {
            let (package, folder) = prefix.rsplit_once('/').ok_or(io::ErrorKind::NotFound)?;
            if !safe_stem(folder) {
                return Err(io::ErrorKind::NotFound.into());
            }
            let root = mounts.generated.get(package).ok_or(io::ErrorKind::NotFound)?;
            (root, &path[package.len() + 1..])
        };
        // Portrait generators preserve the input image extension before .svg.
        let stem = file.strip_suffix(".svg").ok_or(io::ErrorKind::NotFound)?;
        if stem.len() > 200 || !stem.split('.').all(safe_stem) {
            return Err(io::ErrorKind::NotFound.into());
        }
        let bytes = checked_read(root, relative, None)?;
        // TsunamiUI emits UTF-8 with the root element first, no XML prologue.
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| io::ErrorKind::InvalidData)?
            .trim();
        let rest = text.strip_prefix("<svg").ok_or(io::ErrorKind::InvalidData)?;
        if !rest.starts_with([' ', '\n', '\r', '\t', '/', '>']) || !(text.ends_with("</svg>") || text.ends_with("/>")) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(("image/svg+xml", bytes))
    }

    /// Lists a manifest's images and models so that the page can read them. Nothing is opened yet.
    pub fn register(&self, index: &[u8]) -> io::Result<()> {
        let manifest = Manifest::parse(index)?;
        for bundle in manifest.bundles() {
            for (file, &size) in &bundle.files {
                let mime = match file.rsplit_once('.') {
                    Some((_, "png")) => "image/png",
                    Some((_, "svg")) => "image/svg+xml",
                    Some((_, ext)) if ext.eq_ignore_ascii_case("glb") && size <= glb::MAX_BYTES => glb::MIME,
                    _ => continue,
                };
                let key = format!("{}/{}/{}", self.prefix, bundle.name, file);
                self.mounts.write().unwrap().images.insert(
                    key,
                    Image {
                        bundle: bundle.name.clone(),
                        digest: bundle.sha256.clone(),
                        file: file.clone(),
                        size,
                        mime,
                    },
                );
            }
        }
        Ok(())
    }

    /// A downloaded image must have its listed size, in a folder marked with the manifest's digest.
    pub fn read(&self, path: &str) -> io::Result<(&'static str, Vec<u8>)> {
        let normalized = key(path);
        let path = normalized.as_ref();
        if path == ":/icons/mudlet.png" {
            return Ok(("image/png", include_bytes!("../../../desktop/icons/icon.png").to_vec()));
        }
        let mounts = self.mounts.read().unwrap();
        if let Some(image) = mounts.embedded.get(path) {
            return checked_art(image.0, image.1.clone());
        }
        if let Some((package, file)) = path
            .strip_prefix(&self.prefix)
            .and_then(|relative| relative.strip_prefix('/'))
            .and_then(|relative| relative.split_once('/'))
        {
            if let Some(archive) = mounts
                .lazy
                .get(package)
                .filter(|images| images.file_size(file).is_some())
            {
                let data = archive.read(file)?;
                if !data.starts_with(b"\x89PNG\r\n\x1a\n") {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                return Ok(("image/png", data));
            }
        }
        let Some(image) = mounts.images.get(path) else {
            return Self::generated_svg(&mounts, path);
        };
        let root = self.home.join(&image.bundle);
        let marker = checked_read(&root, ".mud-asset-sha256", Some(64))?;
        if marker != image.digest.as_bytes() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        checked_art(image.mime, checked_read(&root, &image.file, Some(image.size))?)
    }
}

fn checked_art(mime: &'static str, data: Vec<u8>) -> io::Result<(&'static str, Vec<u8>)> {
    if mime == glb::MIME {
        glb::validate(&data).map_err(|reason| io::Error::new(io::ErrorKind::InvalidData, reason))?;
    }
    Ok((mime, data))
}

// These bytes are served only through the authenticated, sandboxed art
// endpoint and used as images. Allow export headers, but no DTDs.
fn embedded_svg(data: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(data) else {
        return false;
    };
    if text.contains("<!DOCTYPE") {
        return false;
    }
    let mut text = text.trim_start_matches('\u{feff}').trim();
    if let Some(declaration) = text.strip_prefix("<?xml") {
        let Some((_, body)) = declaration.split_once("?>") else {
            return false;
        };
        text = body.trim_start();
    }
    while let Some(comment) = text.strip_prefix("<!--") {
        let Some((_, body)) = comment.split_once("-->") else {
            return false;
        };
        text = body.trim_start();
    }
    text.strip_prefix("<svg")
        .is_some_and(|rest| rest.starts_with([' ', '\n', '\r', '\t', '/', '>']))
        && (text.ends_with("</svg>") || text.ends_with("/>"))
}

// Lua uses native separators for label backgrounds and forward slashes
// for inline artwork. Keep filesystem access rooted in the original PathBuf.
fn key(path: &str) -> std::borrow::Cow<'_, str> {
    if cfg!(windows) && path.contains('\\') {
        return path.replace('\\', "/").into();
    }
    path.into()
}

fn safe_stem(name: &str) -> bool {
    if name.is_empty()
        || name.len() > 200
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    {
        return false;
    }
    let upper = name.to_ascii_uppercase();
    !matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !matches!(
            upper.as_bytes(),
            [b'C', b'O', b'M', b'0'..=b'9'] | [b'L', b'P', b'T', b'0'..=b'9']
        )
}

// Use directory handles at every step so renaming a directory to a symlink
// cannot redirect a request outside the installed bundle.
#[cfg(unix)]
fn open(root: &Path, path: &str) -> io::Result<File> {
    use rustix::fs::{open, openat, Mode, OFlags};
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
    let mut parent = open(root, flags | OFlags::DIRECTORY, Mode::empty())?;
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        let mode = if parts.peek().is_some() {
            flags | OFlags::DIRECTORY
        } else {
            flags
        };
        parent = openat(&parent, part, mode, Mode::empty())?;
    }
    Ok(parent.into())
}

#[cfg(not(unix))]
fn open(root: &Path, path: &str) -> io::Result<File> {
    let mut current = root.to_owned();
    for part in path.split('/') {
        if !current.symlink_metadata()?.is_dir() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        current.push(part);
    }
    if !current.symlink_metadata()?.is_file() || !current.canonicalize()?.starts_with(root.canonicalize()?) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    File::open(current)
}

/// The manifest parser has already validated every relative component.
/// Use the same no-follow walk as the renderer, without loading the image.
pub(super) fn matches_size(root: &Path, path: &str, expected: usize) -> bool {
    open(root, path)
        .and_then(|file| file.metadata())
        .is_ok_and(|meta| meta.is_file() && meta.len() == expected as u64)
}

/// The file must be regular and have the expected size, or at most 2 MiB if none is given.
pub(super) fn checked_read(root: &Path, path: &str, expected: Option<usize>) -> io::Result<Vec<u8>> {
    let file = open(root, path)?;
    let meta = file.metadata()?;
    let allowed = match expected {
        Some(size) => meta.len() == size as u64,
        None => meta.len() <= 2 * 1024 * 1024,
    };
    if !meta.is_file() || !allowed {
        return Err(io::ErrorKind::InvalidData.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if meta.nlink() != 1 {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    let size = meta.len() as usize;
    let mut data = Vec::with_capacity(size);
    file.take(size as u64 + 1).read_to_end(&mut data)?;
    if data.len() != size {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn bounded_svg_in_authorized_package_or_one_child() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let root = home.join("TsunamiUI");
        fs::create_dir_all(root.join("nested")).unwrap();
        let svg = b"<svg xmlns='http://www.w3.org/2000/svg'></svg>";
        for file in ["hpOrb.svg", "popup-x_2.svg", "nested/test.svg", "wrong.png"] {
            fs::write(root.join(file), svg).unwrap();
        }
        let path = |name: &str| format!("{}/TsunamiUI/{name}", home.display());
        let art = Art::new(home);
        assert!(art.read(&path("hpOrb.svg")).is_err());
        art.allow_generated("TsunamiUI");
        art.allow_generated("TsunamiUI/nested");
        assert_eq!(art.read(&path("hpOrb.svg")).unwrap().1.as_slice(), svg);
        assert!(art.read(&path("popup-x_2.svg")).is_ok());
        assert!(art.read(&path("nested/test.svg")).is_ok());
        fs::create_dir_all(root.join("nested/deeper")).unwrap();
        fs::write(root.join("nested/deeper/test.svg"), svg).unwrap();
        let png = b"\x89PNG\r\n\x1a\nembedded";
        let header = b"<?xml version='1.0'?>\n<!-- painted -->\n<svg xmlns='http://www.w3.org/2000/svg'></svg>";
        art.mount_artwork("TsunamiUI", "custom/assets/header.svg", header);
        assert_eq!(
            art.read(&path("custom/assets/header.svg")).unwrap(),
            ("image/svg+xml", header.to_vec())
        );
        for bad in [b"<html/>".as_slice(), b"<!DOCTYPE svg><svg/>", b"<svgx/>", b"<svg>"] {
            art.mount_artwork("TsunamiUI", "custom/assets/bad.svg", bad);
            assert!(art.read(&path("custom/assets/bad.svg")).is_err());
        }
        art.mount_artwork("TsunamiUI", "nested/image.png", png);
        fs::write(root.join("nested/image.png"), b"shadow").unwrap();
        assert_eq!(art.read(&path("nested/image.png")).unwrap().1, png);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("nested"), root.join("alias")).unwrap();
            assert!(art.read(&path("alias/test.svg")).is_err());
        }
        for name in [
            "nested/deeper/test.svg",
            "./hpOrb.svg",
            "wrong.png",
            "nested/../hpOrb.svg",
            "../TsunamiUI/hpOrb.svg",
        ] {
            assert!(art.read(&path(name)).is_err());
        }
        let portrait = "framed-dragon-portrait-unknown.png.svg";
        fs::write(root.join(portrait), svg).unwrap();
        assert_eq!(art.read(&path(portrait)).unwrap().1, svg);
        for bad in ["..png.svg", "foo..png.svg", "CON.png.svg", ".hidden.svg"] {
            assert!(Art::generated_svg(&art.mounts.read().unwrap(), &path(bad)).is_err());
        }
        #[cfg(windows)]
        for (name, expected) in [
            ("hpOrb.svg", svg.as_slice()),
            (portrait, svg),
            ("nested/image.png", png),
        ] {
            for slash in ["/", "\\"] {
                let value = path(name).replace(['/', '\\'], slash);
                assert_eq!(art.read(&value).unwrap().1, expected);
            }
        }
        let orb = root.join("hpOrb.svg");
        fs::write(&orb, b"<svgscript/>").unwrap();
        assert!(art.read(&path("hpOrb.svg")).is_err());
        fs::write(&orb, b"<svg/>").unwrap();
        File::options()
            .write(true)
            .open(&orb)
            .unwrap()
            .set_len(2 * 1024 * 1024 + 1)
            .unwrap();
        assert!(checked_read(&root, "hpOrb.svg", None).is_err());
        assert!(art.read(&path("hpOrb.svg")).is_err());
        #[cfg(unix)]
        {
            fs::remove_file(&orb).unwrap();
            std::os::unix::fs::symlink(root.join("nested/test.svg"), &orb).unwrap();
            assert!(art.read(&path("hpOrb.svg")).is_err());
        }
    }

    #[test]
    fn manifest_models_need_an_exact_entry_and_are_checked_on_every_read() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Town");
        fs::create_dir(&root).unwrap();
        let art = Art::new(temp.path());
        let digest = "b".repeat(64);
        let mut sample = glb::tests::sample();
        art.register(
            &serde_json::to_vec(&serde_json::json!({
                "base":"https://example.invalid/",
                "artwork":[{"name":"Town","bytes":100,"sha256":digest,
                    "files":{"gate.glb":sample.len()}}]
            }))
            .unwrap(),
        )
        .unwrap();
        let gate = root.join("gate.glb");
        fs::write(&gate, &sample).unwrap();
        let path = gate.to_string_lossy();
        assert!(art.read(&path).is_err());
        fs::write(root.join(".mud-asset-sha256"), digest).unwrap();
        assert_eq!(art.read(&path).unwrap().0, glb::MIME);
        fs::write(root.join("other.glb"), &sample).unwrap();
        assert!(art.read(&root.join("other.glb").to_string_lossy()).is_err());
        sample[0] = 0;
        fs::write(&gate, sample).unwrap();
        assert!(art.read(&path).is_err());
    }

    #[test]
    fn exact_declared_images_only_with_marker_and_matching_size() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        let root = home.join("Art");
        let icon = root.join("icons/a.svg");
        let marker = root.join(".mud-asset-sha256");
        let key = format!("{}/Art/icons/a.svg", home.display());
        let art = Art::new(home);
        let digest = "a".repeat(64);
        art.register(
            &serde_json::to_vec(&serde_json::json!({
                "base":"https://example.invalid/",
                "artwork":[{"name":"Art","bytes":100,"sha256":digest,
                "files":{"icons/a.svg":6,"map.json":2}}]
            }))
            .unwrap(),
        )
        .unwrap();
        fs::create_dir_all(root.join("icons")).unwrap();
        fs::write(&icon, b"<svg/>").unwrap();
        assert!(art.read(&key).is_err());
        fs::write(&marker, "b".repeat(64)).unwrap();
        assert!(art.read(&key).is_err());
        fs::write(&marker, &digest).unwrap();
        assert_eq!(art.read(&key).unwrap(), ("image/svg+xml", b"<svg/>".to_vec()));
        fs::write(root.join("map.json"), b"{}").unwrap();
        fs::write(root.join("unknown.png"), b"xx").unwrap();
        for name in ["map.json", "unknown.png", "icons/../icons/a.svg", ".mud-asset-sha256"] {
            assert!(art.read(&format!("{}/Art/{name}", home.display())).is_err());
        }
        fs::write(&icon, b"larger!").unwrap();
        assert!(art.read(&key).is_err());
        #[cfg(unix)]
        {
            let outside = tempfile::tempdir().unwrap();
            fs::write(outside.path().join("a.svg"), b"<svg/>").unwrap();
            fs::remove_file(&icon).unwrap();
            std::os::unix::fs::symlink(outside.path().join("a.svg"), &icon).unwrap();
            assert!(art.read(&key).is_err());
            fs::rename(root.join("icons"), root.join("old")).unwrap();
            std::os::unix::fs::symlink(outside.path(), root.join("icons")).unwrap();
            assert!(art.read(&key).is_err());
        }
    }
}
