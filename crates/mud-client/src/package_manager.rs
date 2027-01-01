//! Connected profile packages. The browser supplies bytes, never a host path.
//! Keep explicit startup lists shared and overlay this profile's choices.
//! Changes take effect by rebuilding the VM on the same game connection.
use crate::{
    assets::digest, backups::Backups, damaged, package_list, packages, storage::Storage, Options, Result, Session,
};
use mud_core::hidden;
use mud_lua::package_offer::same_name;
use mud_package::Package;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
};

const DIRECTORY: &str = ".mist-packages";
const INCOMING: &str = ".mist-incoming-";
const MAX_COUNT: usize = 128;
const MAX_EXPANDED: usize = 256 * 1024 * 1024;

/// What the package window can ask. Changes carry the revision that was reviewed.
pub enum Request {
    List,
    Discard {
        revision: String,
    },
    Large {
        filename: String,
        file: fs::File,
        sha256: String,
    },
    Review {
        filename: String,
        bytes: Vec<u8>,
    },
    Install {
        sha256: String,
        revision: String,
    },
    Remove {
        name: String,
        revision: String,
    },
    Restore {
        name: String,
        revision: String,
    },
    /// What the player asked to be remembered about packages games offer.
    Choices,
    Choose {
        game: String,
        name: String,
        choice: crate::offers::Choice,
    },
    OfferProxy {
        allow: bool,
    },
    Export(Box<crate::package_export::Request>),
    /// Earlier package lists.
    Backups,
    RestoreList {
        name: String,
        revision: String,
    },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pin {
    name: String,
    sha256: String,
    xml: bool,
    enabled: bool,
    // The original --package may be gone by the next launch. Never retain
    // or reopen a path supplied by a browser or a managed manifest.
    original: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    entries: Vec<Pin>,
}

impl Default for Manifest {
    fn default() -> Self {
        Self {
            version: 1,
            entries: Vec::new(),
        }
    }
}

impl Manifest {
    fn read(bytes: &[u8]) -> std::result::Result<Self, String> {
        let manifest: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        let mut names = HashSet::new();
        if manifest.version != 1
            || manifest.entries.len() > MAX_COUNT
            || manifest.entries.iter().any(|p| {
                !stored_name(&p.name)
                    || !names.insert(&p.name)
                    || p.sha256.len() != 64
                    || !p.sha256.bytes().all(|c| c.is_ascii_hexdigit())
            })
        {
            return Err("invalid package list".into());
        }
        Ok(manifest)
    }
}

enum Source {
    Bytes(Vec<u8>),
    Upload(fs::File),
    Stored,
}

struct Review {
    source: Source,
    images: usize,
    pin: Pin,
    details: Value,
    expanded: usize,
}

/// A package already in this profile.
pub struct Existing {
    pub name: String,
    /// Empty if only this session has it.
    pub sha256: String,
    pub running: bool,
}

struct Manager {
    root: PathBuf,
    file: Storage,
    manifest: Manifest,
    loaded: Vec<Value>,
    legacy: HashMap<String, (PathBuf, Pin)>,
    images: HashMap<String, usize>,
    sizes: HashMap<String, usize>,
    revision: String,
    candidate: Option<Review>,
    rollback: Option<Option<Vec<u8>>>,
    warning: Option<String>,
}

fn label(value: Option<&String>) -> String {
    value
        .into_iter()
        .flat_map(|s| s.chars())
        .filter(|&c| !hidden(c))
        .take(512)
        .collect()
}

/// A package name for the player to read. Names from before M*st refused hidden
/// characters show them as codes, so that no two packages look the same.
pub fn shown(name: &str) -> String {
    let mut text = String::new();
    for c in name.chars() {
        if hidden(c) {
            text += &format!("[U+{:04X}]", c as u32);
        } else {
            text.push(c);
        }
    }
    text
}

fn details(p: &Package, sha: &str) -> Value {
    json!({"name":p.name, "label":shown(&p.name), "version":label(p.info.get("version")), "author":label(p.info.get("author")),
        "description":label(p.info.get("description")), "sha256":sha,
        "scripts":p.scripts.len(),"triggers":p.triggers.len(),"timers":p.timers.len(),
        "aliases":p.aliases.len(),"keys":p.keys.len(),"buttons":p.buttons.len(),"files":p.files.len()+p.lazy.as_ref().map_or(0, |i| i.names().count()),
        "skipped":p.skipped.iter().take(32).map(|s|label(Some(s))).collect::<Vec<_>>()})
}

/// A name a new package may have: one that the player can read as it is.
pub fn valid_name(name: &str) -> bool {
    stored_name(name)
        && name.trim() == name
        && !name.contains(|c| hidden(c) || matches!(c, '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}'))
}

/// Packages installed by earlier versions stay listed, so they can be disabled.
fn stored_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 240
        && !name.ends_with(['.', ' '])
        && !name.eq_ignore_ascii_case(DIRECTORY)
        && !name.contains(|c: char| c.is_control() || "<>:\"/\\|?*".contains(c))
}

fn directory(path: &Path) -> Result<()> {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_dir() => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err("The profile package directory must be a local directory, not a link.".into()),
    }
}

// Bind only after capturing the archive details used in the trust dialog.
// A changed archive never inherits values written by an earlier version.
fn bind_info(session: &Session, root: &Path, sha: &str, package: &mut Package) {
    const MAX_BYTES: usize = 65536;
    const MAX_KEYS: usize = 256;
    let id = digest(format!("{}:{sha}", package.name).as_bytes());
    let path = root.join(format!("info-{id}.json"));
    let read = || -> Option<_> {
        let file = Storage::open(&path).ok()?;
        let fields: BTreeMap<String, String> = match file.contents() {
            None => BTreeMap::new(),
            Some(bytes) if bytes.len() <= MAX_BYTES => serde_json::from_slice(bytes).ok()?,
            _ => return None,
        };
        (fields.len() <= MAX_KEYS && !fields.contains_key("mpackage")).then_some((file, fields))
    };
    let mut state = read();
    if let Some((_, fields)) = &state {
        package.info.extend(fields.clone());
        // An XML file has no name of its own in the details.
        if !fields.is_empty() {
            let name = package.name.clone();
            package.info.entry("mpackage".into()).or_insert(name);
        }
    }
    let root = root.to_owned();
    session
        .profile
        .packages
        .borrow_mut()
        .on_info_change(package.name.clone(), move |key, value| {
            let (file, fields) = state.as_mut().ok_or("Cannot read saved package metadata")?;
            if fields.get(key).is_some_and(|old| old == value) {
                return Ok(());
            }
            if key.len() > MAX_BYTES || value.len() > MAX_BYTES {
                return Err("Package metadata too large".into());
            }
            let mut next = fields.clone();
            next.insert(key.to_owned(), value.to_owned());
            let bytes = serde_json::to_vec(&next).map_err(|_| "Cannot encode package metadata")?;
            if bytes.len() > MAX_BYTES || next.len() > MAX_KEYS {
                return Err("Package metadata too large".into());
            }
            ensure_directory(&root).map_err(|_| "Cannot access package directory")?;
            file.save(&bytes)
                .map_err(|_| "Cannot save package metadata. Check permissions or reload the profile.")?;
            *fields = next;
            Ok(())
        });
}

pub(super) fn ensure_directory(root: &Path) -> Result<()> {
    directory(root)?;
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(root)?;
    directory(root)?;
    Ok(())
}

/// An archive that is still being written. The lock tells a later start
/// whether its client is still running.
fn incoming(root: &Path) -> Result<tempfile::NamedTempFile> {
    ensure_directory(root)?;
    let file = tempfile::Builder::new().prefix(INCOMING).tempfile_in(root)?;
    crate::storage::claim(file.as_file())?;
    Ok(file)
}

/// Remove partial archives of killed clients. Another client may be using
/// the same profile, so a file goes only when nobody holds its lock.
fn clear_incoming(root: &Path) {
    for entry in fs::read_dir(root).into_iter().flatten().flatten() {
        if !entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(INCOMING))
        {
            continue;
        }
        let file = crate::storage::regular(&entry.path(), false);
        if file.is_ok_and(|file| crate::storage::abandoned(&file)) {
            if let Err(error) = fs::remove_file(entry.path()) {
                eprintln!("A partial package remains in {} ({error})", entry.path().display());
            }
        }
    }
}

fn path_key(path: &Path) -> Result<String> {
    Ok(digest(std::path::absolute(path)?.as_os_str().as_encoded_bytes()))
}

impl Pin {
    fn path(&self, root: &Path) -> PathBuf {
        // Never use the package or user-supplied filename as a filesystem path.
        root.join(format!("{}.{}", self.sha256, if self.xml { "xml" } else { "mpackage" }))
    }

    fn bytes(&self, root: &Path) -> Result<Vec<u8>> {
        directory(root)?;
        let bytes = packages::archive(&self.path(root))?;
        if digest(&bytes) != self.sha256 {
            return Err(format!("{} has changed since review.", shown(&self.name)).into());
        }
        Ok(bytes)
    }

    fn load(&self, root: &Path) -> Result<(Package, usize)> {
        directory(root)?;
        let path = self.path(root);
        let meta = path.symlink_metadata()?;
        if !meta.is_file() {
            return Err("Expected a regular package file.".into());
        }
        if self.xml || meta.len() <= mud_package::MAX_ARCHIVE {
            let bytes = self.bytes(root)?;
            return Ok((self.parse(&bytes)?, bytes.len()));
        }
        use sha2::{Digest, Sha256};
        let mut options = fs::OpenOptions::new();
        options.read(true);
        // The handle stays open for images. Refuse writers, so the archive
        // cannot change after its digest is checked. Removal still works.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_SHARE_READ: u32 = 1;
            const FILE_SHARE_DELETE: u32 = 4;
            options.share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE);
        }
        let mut file = options.open(path)?;
        let mut hash = Sha256::new();
        let mut buf = vec![0; 128 * 1024];
        let mut bounded = (&mut file).take(mud_package::MAX_LOCAL_ARCHIVE + 1);
        loop {
            let n = bounded.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        if bounded.limit() == 0 || crate::assets::digest_hex(hash.finalize()) != self.sha256 {
            return Err(format!("{} has changed since review.", shown(&self.name)).into());
        }
        file.rewind()?;
        let p = Package::from_reviewed(file)?;
        if p.name != self.name {
            return Err("The package name changed.".into());
        }
        Ok((p, meta.len() as usize))
    }

    fn store_upload(&self, root: &Path, mut file: fs::File) -> Result<()> {
        // The system temp directory can be on another volume. Publish only
        // a complete copy and verify its digest again before scripts run.
        let mut tmp = incoming(root)?;
        // ZIP inspection used a duplicate handle with a shared cursor.
        file.rewind()?;
        let mut input = file.take(mud_package::MAX_LOCAL_ARCHIVE + 1);
        if std::io::copy(&mut input, &mut tmp)? > mud_package::MAX_LOCAL_ARCHIVE {
            return Err("Archive too large.".into());
        }
        tmp.as_file().sync_all()?;
        match crate::storage::publish_new(tmp, &self.path(root)) {
            Ok(_) => Ok(()),
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => self.load(root).map(|_| ()),
            Err(e) => Err(e.error.into()),
        }
    }

    fn store(&self, root: &Path, bytes: &[u8]) -> Result<()> {
        let mut tmp = incoming(root)?;
        tmp.write_all(bytes)?;
        tmp.as_file().sync_all()?;
        match crate::storage::publish_new(tmp, &self.path(root)) {
            Ok(_) => Ok(()),
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => self.bytes(root).map(|_| ()),
            Err(e) => Err(e.error.into()),
        }
    }

    /// Stores the startup package at `path`, so the player can enable it later.
    /// Removal is also a recovery operation for a missing or changed archive.
    /// Never silently approve the new bytes.
    fn keep(&self, root: &Path, path: &Path) -> Result<()> {
        ensure_directory(root)?;
        if let Ok(bytes) = packages::archive(path) {
            if digest(&bytes) == self.sha256 {
                self.store(root, &bytes)?;
            }
        }
        Ok(())
    }

    fn parse(&self, bytes: &[u8]) -> Result<Package> {
        let filename = if self.xml {
            format!("{}.xml", self.name)
        } else {
            "archive.mpackage".into()
        };
        let p = package_list::parse_local(Path::new(&filename), bytes)?;
        if p.name != self.name {
            return Err("The package name changed.".into());
        }
        Ok(p)
    }
}

fn size(package: &Package, xml_bytes: usize) -> usize {
    if package.files.is_empty() {
        xml_bytes
    } else {
        package.files.values().map(Vec::len).sum()
    }
}

/// Replaces a damaged manifest. Startup packages go in as disabled: the player
/// may have disabled them before, and must not find them running again.
fn start_again(
    root: &Path,
    file: &mut Storage,
    manifest: &mut Manifest,
    startup: &HashMap<String, (PathBuf, Pin)>,
) -> Result<PathBuf> {
    if startup.len() > MAX_COUNT {
        return Err("Too many startup packages.".into());
    }
    let mut next = Manifest::default();
    for (path, pin) in startup.values() {
        pin.keep(root, path)?;
        next.entries.push(pin.clone());
    }
    next.entries.sort_by(|a, b| a.name.cmp(&b.name));
    let copy = damaged::replace(file, &serde_json::to_vec_pretty(&next)?)?;
    *manifest = next;
    Ok(copy)
}

/// Replays take only the startup list.
pub fn load(
    session: &Session,
    options: &Options,
    downloads: &mut crate::downloads::Downloads,
    art: &crate::art::Art,
) -> Result<()> {
    let root = std::path::absolute(&options.home)?.join(DIRECTORY);
    if options.replay.is_some() {
        return packages::load(
            session,
            &options.packages,
            options.package_list.as_deref(),
            &options.allowed_packages,
            downloads,
            art,
        );
    }
    directory(&root)?;
    clear_incoming(&root);
    let folders = packages::folders::Home::new(&options.home, &session.profile.windows)?;
    session.profile.packages.borrow_mut().folders = Some(std::rc::Rc::new(folders));
    let path = root.join("manifest.json");
    let mut file = Storage::open(&path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    let mut damage = None;
    let mut manifest = match file.contents().map(|bytes| (bytes, Manifest::read(bytes))) {
        None => Manifest::default(),
        Some((_, Ok(manifest))) => manifest,
        // The player may have disabled any package, so none can start, not
        // even one from the command line.
        Some((bytes, Err(error))) if damaged::newer(bytes, &error) => {
            crate::attempts::notice(session, &format!(
                "Your package list was saved by a newer M*st, or has settings this version does not know.\nFile: {}\nReason: {}\nThis game started without packages. The file is not changed. Update M*st to use your packages.\n",
                path.display(),
                damaged::reason(&error)
            ));
            return Ok(());
        }
        Some((_, Err(error))) => {
            damage = Some(error);
            Manifest::default()
        }
    };
    let overrides: Vec<String> = manifest.entries.iter().map(|p| p.name.clone()).collect();
    let mut explicit = Vec::new();
    for path in &options.packages {
        let key = path_key(path)?;
        if !manifest.entries.iter().any(|p| p.original.as_ref() == Some(&key)) {
            explicit.push(path.clone());
        }
    }
    let startup = || -> Result<Vec<(PathBuf, String, Package)>> {
        if let Some(path) = &options.package_list {
            return package_list::for_profile(path, &explicit, &overrides);
        }
        let mut remaining = MAX_EXPANDED;
        let mut items = Vec::new();
        for path in &explicit {
            let (sha, p) = package_list::read(path, None, &mut remaining)?;
            if !overrides.iter().any(|name| same_name(name, &p.name)) {
                items.push((std::path::absolute(path)?, sha, p));
            }
        }
        Ok(items)
    };
    let mut archives = match startup() {
        Err(error) if options.safe => {
            // Setting a damaged list aside needs every package's name.
            let state = if damage.is_some() {
                "Your package list is damaged too, so packages cannot be changed in this session."
            } else {
                "They are not shown in the Package Manager."
            };
            let reason = damaged::reason(&error.to_string());
            crate::attempts::notice(
                session,
                &format!("The packages from the game's settings cannot be read ({reason}). {state}\n"),
            );
            if damage.is_some() {
                return Ok(());
            }
            Vec::new()
        }
        other => other?,
    };
    let mut sizes = HashMap::new();
    let mut legacy = HashMap::new();
    for (path, sha, p) in &archives {
        let xml = path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("xml"));
        sizes.insert(
            p.name.clone(),
            size(p, if xml { path.metadata()?.len() as usize } else { 0 }),
        );
        legacy.insert(
            p.name.clone(),
            (
                path.clone(),
                Pin {
                    name: p.name.clone(),
                    sha256: sha.clone(),
                    xml,
                    enabled: false,
                    original: Some(path_key(path)?),
                },
            ),
        );
    }
    if let Some(error) = damage {
        let result = start_again(&root, &mut file, &mut manifest, &legacy);
        let outcome = match &result {
            Ok(copy) => format!(
                "Copy of the damaged file: {}\nInstall your packages again in the Package Manager{}. Packages from the game's settings are listed there as disabled.",
                copy.display(),
                if options.web { "" } else { ", which is only in the game window" }
            ),
            Err(e) => format!(
                "The file could not be set aside ({}). It is left as it is, and packages cannot be changed in this session.",
                damaged::reason(&e.to_string())
            ),
        };
        crate::attempts::notice(
            session,
            &format!(
                "Your package list is damaged.\nFile: {}\nReason: {}\nThis game started without packages.\n{outcome}\n",
                path.display(),
                damaged::reason(&error)
            ),
        );
        if result.is_err() {
            return Ok(());
        }
        archives.clear();
        legacy.clear();
        sizes.clear();
    }
    let mut remaining = MAX_EXPANDED
        .checked_sub(sizes.values().sum())
        .ok_or("Package size limit exceeded.")?;
    let mut images = HashMap::new();
    let mut unreadable = Vec::new();
    for pin in manifest.entries.iter().filter(|p| p.enabled) {
        let (package, len) = match pin.load(&root) {
            // Listed all the same, so that the player can disable it.
            Err(_) if options.safe => {
                unreadable.push(json!({"name":pin.name,"label":shown(&pin.name),"sha256":pin.sha256}));
                continue;
            }
            Err(e) => {
                return Err(format!(
                "The package {} cannot be read: {}. Open the game with Safe start, then remove or replace the package.",
                shown(&pin.name),
                damaged::reason(&e.to_string())
            )
                .into())
            }
            Ok(loaded) => loaded,
        };
        images.insert(pin.name.clone(), package.lazy.as_ref().map_or(0, |i| i.size()));
        if images.values().sum::<usize>() as u64 > mud_package::MAX_LOCAL_TOTAL {
            return Err("Profile image limit exceeded.".into());
        }
        let expanded = size(&package, len);
        remaining = remaining.checked_sub(expanded).ok_or("Package size limit exceeded.")?;
        sizes.insert(pin.name.clone(), expanded);
        archives.push((pin.path(&root), pin.sha256.clone(), package));
    }
    if archives.len() > MAX_COUNT {
        return Err("Too many startup packages.".into());
    }
    let mut loaded: Vec<Value> = archives.iter().map(|(_, sha, p)| details(p, sha)).collect();
    loaded.extend(unreadable);
    // Scripts can uninstall packages while these load, so the manager goes in first.
    session.lua.set_app_data(Manager {
        root: root.clone(),
        file,
        manifest,
        loaded,
        legacy,
        sizes,
        images,
        revision: getrandom::u64().map_err(|e| e.to_string())?.to_string(),
        candidate: None,
        rollback: None,
        warning: None,
    });
    let windows = session.profile.windows.clone();
    let web = options.web;
    session.profile.packages.borrow_mut().on_uninstall(move |lua, name| {
        let Some(mut manager) = lua.app_data_mut::<Manager>() else {
            return Ok(());
        };
        let removed = manager.uninstall(name, web).map_err(|e| e.to_string())?;
        if let Some(warning) = manager.warning.take() {
            crate::attempts::print(&windows, &format!("{warning}\n"));
        }
        if removed {
            let name = shown(name);
            let text = format!("A script uninstalled the package “{name}”. To use it again, choose Enable under Installed in the Package Manager.\n");
            crate::attempts::print(&windows, &text);
        }
        Ok(())
    });
    if options.safe {
        return Ok(());
    }
    packages::load_packages(
        session,
        archives.into_iter().map(|(path, sha, mut p)| {
            bind_info(session, &root, &sha, &mut p);
            Ok((path, p))
        }),
        &options.allowed_packages,
        downloads,
        art,
    )
}

impl Manager {
    fn check(&self, revision: &str) -> Result<()> {
        if self.revision != revision {
            return Err("Package selection changed. Reopen the package manager.".into());
        }
        directory(&self.root)?;
        let file = Storage::open(&self.root.join("manifest.json"))?;
        if file.contents() != self.file.contents() {
            return Err("Packages changed on disk. Reload your profile.".into());
        }
        Ok(())
    }

    fn review(&mut self, session: &Session, filename: &str, bytes: Vec<u8>) -> Result<()> {
        self.candidate = None;
        let path = Path::new(filename);
        if path.file_name().and_then(|s| s.to_str()) != Some(filename)
            || filename.contains(['\\', ':', '\0'])
            || bytes.len() as u64 > mud_package::MAX_ARCHIVE
        {
            return Err("Choose a local package up to 48 MiB.".into());
        }
        let p = package_list::parse_local(path, &bytes)?;
        self.prepare(
            session,
            p,
            digest(&bytes),
            path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("xml")),
            bytes.len(),
            Source::Bytes(bytes),
        )
    }

    fn prepare(
        &mut self,
        session: &Session,
        p: Package,
        sha256: String,
        xml: bool,
        len: usize,
        source: Source,
    ) -> Result<()> {
        if !valid_name(&p.name) {
            let name = shown(&p.name);
            return Err(
                format!("The package name “{name}” has characters that names cannot have or that are hidden.").into(),
            );
        }
        let modules = &session.profile.packages.borrow().modules;
        if modules.keys().any(|name| same_name(name, &p.name)) {
            return Err("A module already uses this name.".into());
        }
        let pin = Pin {
            name: p.name.clone(),
            sha256,
            xml,
            enabled: true,
            original: self
                .manifest
                .entries
                .iter()
                .chain(self.legacy.values().map(|(_, pin)| pin))
                .find(|p0| same_name(&p0.name, &p.name))
                .and_then(|p| p.original.clone()),
        };
        let mut details = details(&p, &pin.sha256);
        details["replaces"] = json!(self.replaced(session, &pin).map(|old| shown(&old.name)));
        let expanded = size(&p, len);
        let images = p.lazy.as_ref().map_or(0, |i| i.size());
        packages::check(p)?;
        // Bind the review to the filename too: identical XML bytes can carry different names.
        self.revision = getrandom::u64().map_err(|e| e.to_string())?.to_string();
        self.candidate = Some(Review {
            source,
            images,
            pin,
            details,
            expanded,
        });
        Ok(())
    }

    /// The package that installing `pin` would replace, running or disabled.
    /// Enabling a disabled package again replaces nothing.
    fn replaced(&self, session: &Session, pin: &Pin) -> Option<Existing> {
        let listed = self
            .manifest
            .entries
            .iter()
            .chain(self.legacy.values().map(|(_, pin)| pin));
        let mut found: Vec<_> = listed
            .filter(|p| p.enabled || p.path(&self.root).is_file() || self.legacy.contains_key(&p.name))
            .filter(|p| p.enabled || p.name != pin.name || p.sha256 != pin.sha256)
            .map(|p| (p.name.clone(), p.sha256.clone()))
            .collect();
        let packages = session.profile.packages.borrow();
        found.extend(packages.installed.iter().map(|p| (p.name.clone(), String::new())));
        found.retain(|(name, _)| same_name(name, &pin.name));
        let at = found.iter().position(|(name, _)| *name == pin.name).unwrap_or(0);
        let (name, sha256) = found.into_iter().nth(at)?;
        Some(Existing {
            running: packages.installed.iter().any(|p| p.name == name),
            name,
            sha256,
        })
    }

    fn commit(&mut self, pin: Pin) -> Result<()> {
        let mut next = self.manifest.clone();
        let find = |test: &dyn Fn(&str) -> bool| next.entries.iter().position(|p| test(&p.name));
        let old = find(&|name| name == pin.name).or_else(|| find(&|name| same_name(name, &pin.name)));
        if pin.enabled {
            // Older lists can hold names that differ only in case. They share a folder.
            for other in next.entries.iter_mut().filter(|p| same_name(&p.name, &pin.name)) {
                other.enabled = false;
            }
        }
        if let Some(old) = old {
            next.entries[old] = pin;
        } else {
            if next.entries.len() >= MAX_COUNT {
                return Err("Profile package limit reached.".into());
            }
            next.entries.push(pin);
        }
        self.save(&next)
    }

    fn backups(&self) -> Result<Backups> {
        Ok(Backups::packages(
            self.root.parent().ok_or("Profile folder unavailable.")?,
        ))
    }

    fn save(&mut self, next: &Manifest) -> Result<()> {
        let previous = self.file.contents().map(<[u8]>::to_vec);
        self.warning = self
            .backups()?
            .save(&mut self.file, &serde_json::to_vec_pretty(next)?)?;
        self.rollback = Some(previous);
        Ok(())
    }

    /// An earlier list. The archives it names never leave the package folder,
    /// and the reload checks each of them against its recorded checksum.
    fn restore_list(&mut self, name: &str) -> Result<()> {
        let backups = self.backups()?;
        let list = Manifest::read(&backups.read(name)?)
            .map_err(|e| format!("This backup cannot be read. Nothing was changed. {e}"))?;
        if let Some(gone) = list.entries.iter().find(|p| p.enabled && !p.path(&self.root).is_file()) {
            return Err(format!(
                "The package “{}” is no longer in this profile. Nothing was changed.",
                shown(&gone.name)
            )
            .into());
        }
        backups
            .keep(&serde_json::to_vec_pretty(&self.manifest)?, Some(name))
            .map_err(|e| format!("Could not back up your present package list. Nothing was changed. {e}"))?;
        self.save(&list)
    }

    /// Keeps the file, so the player can enable the package again.
    fn disable(&mut self, name: &str) -> Result<()> {
        let mut pin = if let Some((path, pin)) = self.legacy.get(name) {
            pin.keep(&self.root, path)?;
            pin.clone()
        } else {
            self.manifest
                .entries
                .iter()
                .find(|p| p.enabled && p.name == name)
                .ok_or("Package unavailable.")?
                .clone()
        };
        pin.enabled = false;
        self.commit(pin)
    }

    /// Lua's uninstallPackage. False if there is nothing to remember: a script
    /// installed the package for this session, or a terminal's command line
    /// names it. The command line installs it at each start, and a terminal has
    /// no Package Manager to enable it with.
    fn uninstall(&mut self, name: &str, web: bool) -> Result<bool> {
        let startup = self.legacy.contains_key(name);
        if startup && !web || !startup && !self.manifest.entries.iter().any(|p| p.enabled && p.name == name) {
            return Ok(false);
        }
        // The player's own change is saved and the profile is about to reload.
        if self.rollback.is_some() {
            return Err("The package list is being changed. Try again after the reload.".into());
        }
        self.check(&self.revision)?;
        self.disable(name)?;
        // No reload follows, so there is nothing to undo and this VM goes on.
        self.rollback = None;
        self.manifest = serde_json::from_slice(self.file.contents().unwrap_or_default())?;
        self.legacy.remove(name);
        self.sizes.remove(name);
        self.images.remove(name);
        self.loaded.retain(|p| p["name"] != name);
        // An open review was made against the old list.
        self.candidate = None;
        self.revision = getrandom::u64().map_err(|e| e.to_string())?.to_string();
        Ok(true)
    }

    fn request(&mut self, session: &Session, request: Request) -> Result<(Value, bool)> {
        let mut reply = json!({"revision":self.revision,"packages":self.loaded,
            "available":self.manifest.entries.iter().filter(|p|!p.enabled && p.path(&self.root).is_file()).map(|p|json!({"name":p.name,"label":shown(&p.name),"sha256":p.sha256})).collect::<Vec<_>>()});
        match request {
            Request::List => return Ok((reply, false)),
            Request::Choices => return Ok((crate::offers::choices(session)?, false)),
            Request::Choose { game, name, choice } => {
                return Ok((crate::offers::choose(session, &game, &name, choice)?, false))
            }
            Request::OfferProxy { allow } => return Ok((crate::offers::set_proxy(session, allow)?, false)),
            Request::Export(request) => {
                let home = self.root.parent().ok_or("Profile folder unavailable.")?;
                return Ok((crate::package_export::save(session, home, *request)?, false));
            }
            Request::Backups => {
                let list = self.backups()?.list()?;
                return Ok((json!({"revision":self.revision,"backups":list}), false));
            }
            Request::RestoreList { name, revision } => {
                self.check(&revision)?;
                self.restore_list(&name)?;
                reply["message"] = json!("Package list restored. Reloading the profile…");
                return Ok((reply, true));
            }
            Request::Discard { revision } => {
                if self.revision == revision {
                    self.candidate = None;
                }
                return Ok((Value::Null, false));
            }
            Request::Review { filename, bytes } => self.review(session, &filename, bytes)?,
            Request::Large { filename, file, sha256 } => {
                self.candidate = None;
                let path = Path::new(&filename);
                if path.file_name().and_then(|s| s.to_str()) != Some(&filename)
                    || filename.contains(['\\', ':', '\0'])
                    || !path
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("zip") || e.eq_ignore_ascii_case("mpackage"))
                {
                    return Err("Choose a ZIP or mpackage archive.".into());
                }
                let p = Package::from_large(file.try_clone()?)?;
                self.prepare(
                    session,
                    p,
                    sha256,
                    false,
                    file.metadata()?.len() as usize,
                    Source::Upload(file),
                )?;
            }
            Request::Restore { name, revision } => {
                self.check(&revision)?;
                let pin = self
                    .manifest
                    .entries
                    .iter()
                    .find(|p| !p.enabled && p.name == name)
                    .ok_or("Package unavailable.")?;
                let (p, len) = pin.load(&self.root)?;
                self.prepare(session, p, pin.sha256.clone(), pin.xml, len, Source::Stored)?;
            }
            Request::Install { sha256, revision } => {
                self.check(&revision)?;
                let review = self
                    .candidate
                    .take()
                    .filter(|r| r.pin.sha256 == sha256)
                    .ok_or("Review this package again before installing.")?;
                let other = |name: &str| !same_name(name, &review.pin.name);
                let mut sizes = self.sizes.clone();
                sizes.retain(|name, _| other(name));
                sizes.insert(review.pin.name.clone(), review.expanded);
                if sizes.len() > MAX_COUNT || sizes.values().sum::<usize>() > MAX_EXPANDED {
                    return Err("This package exceeds the profile limits.".into());
                }
                let mut images = self.images.clone();
                images.retain(|name, _| other(name));
                images.insert(review.pin.name.clone(), review.images);
                if images.values().sum::<usize>() as u64 > mud_package::MAX_LOCAL_TOTAL {
                    return Err("Profile image limit exceeded.".into());
                }
                match review.source {
                    Source::Bytes(bytes) => review.pin.store(&self.root, &bytes)?,
                    Source::Upload(file) => review.pin.store_upload(&self.root, file)?,
                    Source::Stored => (),
                }
                self.commit(review.pin)?;
                reply["message"] = json!("Package saved. Reloading the profile…");
                return Ok((reply, true));
            }
            Request::Remove { name, revision } => {
                self.check(&revision)?;
                self.disable(&name)?;
                reply["message"] = json!("Package disabled. Reloading the profile…");
                return Ok((reply, true));
            }
        }
        reply["revision"] = json!(self.revision);
        reply["candidate"] = self.candidate.as_ref().unwrap().details.clone();
        Ok((reply, false))
    }
}

pub fn run(session: &Session, request: Request) -> std::result::Result<(Value, bool), String> {
    let mut manager = session
        .lua
        .app_data_mut::<Manager>()
        .ok_or("Package manager unavailable.")?;
    let result = manager.request(session, request).map_err(|e| e.to_string());
    let warning = manager.warning.take();
    drop(manager);
    crate::backups::warn(session, warning);
    result
}

/// Brings the reply to a change up to date with the session that the change led to.
pub fn refresh(session: &Session, view: &mut Value) {
    if let (Some(view), Ok((Value::Object(now), _))) = (view.as_object_mut(), run(session, Request::List)) {
        view.extend(now);
    }
}

/// Whether exactly this archive is installed and switched on.
pub fn is_installed(session: &Session, name: &str, sha256: &str) -> bool {
    let Some(manager) = session.lua.app_data_ref::<Manager>() else {
        return false;
    };
    let pinned = |p: &Pin| p.enabled && p.name == name && p.sha256 == sha256;
    manager.manifest.entries.iter().any(pinned)
}

/// The package that one with this name would replace, running or disabled.
pub fn existing(session: &Session, name: &str) -> Option<Existing> {
    let manager = session.lua.app_data_ref::<Manager>()?;
    let pin = Pin {
        name: name.into(),
        sha256: String::new(),
        xml: false,
        enabled: true,
        original: None,
    };
    manager.replaced(session, &pin)
}

/// How many packages are listed as disabled and can be enabled again.
pub fn disabled(session: &Session) -> usize {
    session.lua.app_data_ref::<Manager>().map_or(0, |m| {
        let kept = |p: &&Pin| !p.enabled && p.path(&m.root).is_file();
        m.manifest.entries.iter().filter(kept).count()
    })
}

/// Whether the player has a package open for review.
pub fn reviewing(session: &Session) -> bool {
    let manager = session.lua.app_data_ref::<Manager>();
    manager.is_some_and(|m| m.candidate.is_some())
}

// Hidden input and disconnect close the UI before it can submit a discard.
pub fn clear_review(session: &Session) {
    if let Some(mut manager) = session.lua.app_data_mut::<Manager>() {
        manager.candidate = None;
    }
}

/// Restores the package list as it was before the last change.
pub fn rollback(session: &Session) {
    let Some(mut manager) = session.lua.app_data_mut::<Manager>() else {
        return;
    };
    if let Some(old) = manager.rollback.take() {
        let result = match old {
            Some(bytes) => manager.file.save(&bytes),
            None => manager.file.remove(),
        };
        if let Err(e) = result {
            session
                .profile
                .automation
                .borrow_mut()
                .errors
                .push(format!("Could not restore the previous package list: {e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(home: &Path) -> Options {
        let mut options = crate::parse(["example.invalid", "1234", "--web"].into_iter().map(Into::into))
            .unwrap()
            .unwrap();
        options.home = home.to_owned();
        options
    }

    fn open(options: &Options) -> Result<Session> {
        let session = Session::new("demo", &options.home)?;
        let mut downloads = crate::downloads::Downloads::new(&session, &options.home, None)?;
        let art = crate::art::Art::new(&options.home);
        load(&session, options, &mut downloads, &art)?;
        Ok(session)
    }

    fn xml(code: &str) -> Vec<u8> {
        format!(r#"<MudletPackage><ScriptPackage><Script isActive="yes"><name>boot</name><script>{code}</script></Script></ScriptPackage></MudletPackage>"#).into_bytes()
    }
    fn review(s: &Session, name: &str, code: &str) -> Value {
        run(
            s,
            Request::Review {
                filename: format!("{name}.xml"),
                bytes: xml(code),
            },
        )
        .unwrap()
        .0
    }
    fn install(v: &Value) -> Request {
        Request::Install {
            sha256: v["candidate"]["sha256"].as_str().unwrap().to_string(),
            revision: revision(v),
        }
    }
    fn revision(v: &Value) -> String {
        v["revision"].as_str().unwrap().to_string()
    }

    #[test]
    fn metadata_is_profile_local_and_bound_to_the_reviewed_archive() {
        let home = tempfile::tempdir().unwrap();
        let mut options = config(home.path());
        let path = home.path().join("Demo.xml");
        let original = xml("seen=getPackageInfo('Demo','note')");
        fs::write(&path, &original).unwrap();
        options.packages.push(path.clone());
        let first = open(&options).unwrap();
        let stale = open(&options).unwrap();
        first
            .lua
            .load(
                r#"
            assert(seen=='')
            assert(setPackageInfo('Demo','note','夜'))
            assert(not setPackageInfo('Demo','mpackage','Other'))
            assert(not setPackageInfo('Demo','note',string.rep('x',65536)))
        "#,
            )
            .exec()
            .unwrap();
        stale
            .lua
            .load("assert(not setPackageInfo('Demo','note','old')) assert(getPackageInfo('Demo','note')=='')")
            .exec()
            .unwrap();
        open(&options).unwrap().lua.load("assert(seen=='夜')").exec().unwrap();
        assert_eq!(fs::read(&path).unwrap(), original);
        let other = tempfile::tempdir().unwrap();
        options.home = other.path().to_owned();
        open(&options).unwrap().lua.load("assert(seen=='')").exec().unwrap();
        options.home = home.path().to_owned();
        fs::write(&path, xml("seen=getPackageInfo('Demo','note') -- update")).unwrap();
        open(&options).unwrap().lua.load("assert(seen=='')").exec().unwrap();
    }

    #[test]
    fn unreadable_metadata_cannot_replace_package_identity_or_be_overwritten() {
        let home = tempfile::tempdir().unwrap();
        let options = config(home.path());
        let s = open(&options).unwrap();
        let candidate = review(&s, "Demo", "ready=true");
        run(&s, install(&candidate)).unwrap();
        let sha = candidate["candidate"]["sha256"].as_str().unwrap();
        let id = digest(format!("Demo:{sha}").as_bytes());
        let path = home.path().join(DIRECTORY).join(format!("info-{id}.json"));
        for bad in ["error('bad metadata')", r#"{"mpackage":"Other","note":"bad"}"#] {
            fs::write(&path, bad).unwrap();
            let live = open(&options).unwrap();
            live.lua.load("assert(ready and getPackageInfo('Demo','note')=='') assert(not setPackageInfo('Demo','note','new'))").exec().unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), bad);
        }
    }

    #[test]
    fn cancellation_only_releases_the_review_it_belongs_to() {
        let home = tempfile::tempdir().unwrap();
        let s = open(&config(home.path())).unwrap();
        let old = review(&s, "Old", "ready=true");
        let next = review(&s, "New", "ready=true");
        let discard = |v: &Value| run(&s, Request::Discard { revision: revision(v) }).unwrap();
        discard(&old);
        assert!(s.lua.app_data_ref::<Manager>().unwrap().candidate.is_some());
        discard(&next);
        assert!(s.lua.app_data_ref::<Manager>().unwrap().candidate.is_none());
        assert!(run(&s, install(&next)).is_err());
        assert!(!home.path().join(DIRECTORY).exists());
    }

    #[test]
    fn exact_review_is_required_and_failed_reload_can_roll_back() {
        let home = tempfile::tempdir().unwrap();
        let options = config(home.path());
        let s = open(&options).unwrap();
        assert!(run(
            &s,
            Request::Review {
                filename: "../unsafe.xml".into(),
                bytes: xml("ready=true")
            }
        )
        .is_err());
        assert!(run(
            &s,
            Request::Review {
                filename: "bad.xml".into(),
                bytes: xml("broken(")
            }
        )
        .is_err());
        let old = review(&s, "Old", "ready=true");
        let next = review(&s, "New", "ready=true");
        assert!(run(&s, install(&old)).is_err());
        assert!(!home.path().join(DIRECTORY).exists());
        assert!(run(&s, install(&next)).unwrap().1);
        s.lua.load("assert(ready==nil)").exec().unwrap();
        let live = open(&options).unwrap();
        live.lua.load("assert(ready)").exec().unwrap();
        let bad = review(&live, "New", "error('bad startup')");
        run(&live, install(&bad)).unwrap();
        assert!(open(&options).is_err());
        rollback(&live);
        open(&options).unwrap().lua.load("assert(ready)").exec().unwrap();
        // The first commit can also restore an absent manifest.
        rollback(&s);
        assert!(!home.path().join(DIRECTORY).join("manifest.json").exists());
    }

    fn shown(s: &Session) -> String {
        let lines = "return table.concat(getLines(0, getLineCount()+1), ' ')";
        s.lua.load(lines).eval().unwrap()
    }

    fn copies(root: &Path) -> Vec<PathBuf> {
        let files = fs::read_dir(root).unwrap().map(|entry| entry.unwrap().path());
        files
            .filter(|path| path.to_str().unwrap().contains("manifest.damaged-"))
            .collect()
    }

    #[test]
    fn a_damaged_package_list_starts_no_package_and_is_copied() {
        let home = tempfile::tempdir().unwrap();
        let mut options = config(home.path());
        let startup = home.path().join("Startup.xml");
        fs::write(&startup, xml("startup=true")).unwrap();
        options.packages.push(startup);
        let s = open(&options).unwrap();
        run(&s, install(&review(&s, "Saved", "saved=true"))).unwrap();
        let s = open(&options).unwrap();
        // The player switches off a package that the command line names.
        let remove = Request::Remove {
            name: "Startup".into(),
            revision: revision(&run(&s, Request::List).unwrap().0),
        };
        run(&s, remove).unwrap();
        let root = home.path().join(DIRECTORY);
        let path = root.join("manifest.json");
        let mut damaged = fs::read(&path).unwrap();
        damaged.truncate(damaged.len() / 2);
        fs::write(&path, &damaged).unwrap();

        // Neither this start nor a later one brings it back.
        for first in [true, false] {
            let s = open(&options).unwrap();
            s.lua
                .load("assert(not startup and not saved and #getPackages()==0)")
                .exec()
                .unwrap();
            let text = shown(&s);
            assert_eq!(text.contains("Your package list is damaged."), first, "{text}");
            assert_eq!(text.contains("Copy of the damaged file:"), first, "{text}");
            let list = run(&s, Request::List).unwrap().0;
            assert_eq!(list["packages"], json!([]));
            assert_eq!(list["available"][0]["name"], "Startup");
            let found = copies(&root);
            assert_eq!(found.len(), 1);
            assert_eq!(fs::read(&found[0]).unwrap(), damaged);
        }
        let s = open(&options).unwrap();
        run(&s, install(&review(&s, "Saved", "saved=true"))).unwrap();
        let next = open(&options).unwrap();
        next.lua.load("assert(saved and not startup)").exec().unwrap();
        assert_eq!(fs::read(&copies(&root)[0]).unwrap(), damaged);
    }

    #[test]
    fn safe_start_lists_packages_it_does_not_run_or_cannot_read() {
        let home = tempfile::tempdir().unwrap();
        let mut options = config(home.path());
        let startup = home.path().join("Startup.xml");
        fs::write(&startup, xml("startup=true")).unwrap();
        options.packages.push(startup.clone());
        let s = open(&options).unwrap();
        run(&s, install(&review(&s, "Good", "good=true"))).unwrap();
        let s = open(&options).unwrap();
        let broken = review(&s, "Broken", "broken=true");
        run(&s, install(&broken)).unwrap();
        let root = home.path().join(DIRECTORY);
        let sha = broken["candidate"]["sha256"].as_str().unwrap();
        let archive = fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.to_str().unwrap().contains(sha))
            .unwrap();
        fs::write(archive, "cut off").unwrap();
        let error = open(&options).err().unwrap().to_string();
        assert!(
            error.contains("The package Broken cannot be read") && error.contains("Safe start"),
            "{error}"
        );
        fs::remove_file(&startup).unwrap();
        let before = fs::read(root.join("manifest.json")).unwrap();

        options.safe = true;
        let s = open(&options).unwrap();
        s.lua
            .load("assert(not startup and not good and not broken)")
            .exec()
            .unwrap();
        assert!(shown(&s).contains("The packages from the game's settings cannot be read"));
        assert_eq!(fs::read(root.join("manifest.json")).unwrap(), before);
        let list = run(&s, Request::List).unwrap().0;
        let names: Vec<_> = list["packages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["Good", "Broken"]);
        // Only the package that the player switches off changes.
        let remove = Request::Remove {
            name: "Broken".into(),
            revision: revision(&list),
        };
        run(&s, remove).unwrap();
        fs::write(&startup, xml("startup=true")).unwrap();
        options.safe = false;
        let s = open(&options).unwrap();
        s.lua.load("assert(startup and good and not broken)").exec().unwrap();
    }

    #[test]
    fn an_earlier_package_list_can_be_restored_and_undone() {
        let home = tempfile::tempdir().unwrap();
        let options = config(home.path());
        for name in ["One", "Two"] {
            let s = open(&options).unwrap();
            let reviewed = review(&s, &format!("{name}.xml"), &format!("{name}=true"));
            run(&s, install(&reviewed)).unwrap();
        }
        let list = |s: &Session| run(s, Request::Backups).unwrap().0;
        let restore = |list: &Value, n: usize| Request::RestoreList {
            name: list["backups"][n]["name"].as_str().unwrap().into(),
            revision: revision(list),
        };
        let s = open(&options).unwrap();
        let found = list(&s);
        assert_eq!(found["backups"].as_array().unwrap().len(), 1);
        let stale = Request::RestoreList {
            name: found["backups"][0]["name"].as_str().unwrap().into(),
            revision: "old".into(),
        };
        assert!(run(&s, stale).is_err());
        let (mut reply, reload) = run(&s, restore(&found, 0)).unwrap();
        assert!(reload && reply["message"].as_str().unwrap().contains("restored"));
        assert_eq!(reply["packages"].as_array().unwrap().len(), 2);
        let s = open(&options).unwrap();
        s.lua.load("assert(One and not Two)").exec().unwrap();
        let found = list(&s);
        // The page gets what is loaded now, not what was there before.
        refresh(&s, &mut reply);
        assert_eq!(reply["packages"].as_array().unwrap().len(), 1);
        assert_eq!(revision(&reply), revision(&found));
        assert!(reply["message"].as_str().unwrap().contains("restored"));
        assert_eq!(found["backups"].as_array().unwrap().len(), 2);
        run(&s, restore(&found, 0)).unwrap();
        // The reload failed.
        rollback(&s);
        open(&options)
            .unwrap()
            .lua
            .load("assert(One and not Two)")
            .exec()
            .unwrap();
        let s = open(&options).unwrap();
        run(&s, restore(&list(&s), 0)).unwrap();
        let s = open(&options).unwrap();
        s.lua.load("assert(One and Two)").exec().unwrap();

        let root = home.path().join(DIRECTORY);
        let before = fs::read(root.join("manifest.json")).unwrap();
        for entry in fs::read_dir(&root).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "xml") {
                fs::remove_file(path).unwrap();
            }
        }
        let error = run(&s, restore(&list(&s), 1)).unwrap_err();
        assert!(error.contains("“One.xml” is no longer in this profile"), "{error}");
        assert_eq!(fs::read(root.join("manifest.json")).unwrap(), before);
    }

    #[test]
    fn a_failed_package_list_backup_warns_and_blocks_only_a_restore() {
        let home = tempfile::tempdir().unwrap();
        let options = config(home.path());
        let s = open(&options).unwrap();
        run(&s, install(&review(&s, "One.xml", "One=true"))).unwrap();
        fs::write(home.path().join(".mist-backups"), "").unwrap();
        let s = open(&options).unwrap();
        run(&s, install(&review(&s, "Two.xml", "Two=true"))).unwrap();
        assert!(shown(&s).contains("Could not make a backup"), "{}", shown(&s));
        assert!(run(&s, Request::Backups).is_err());
        let s = open(&options).unwrap();
        s.lua.load("assert(One and Two)").exec().unwrap();
    }

    #[test]
    fn a_package_list_that_cannot_be_replaced_is_left_alone() {
        for (text, message) in [
            (r#"{"version":2,"entries":[]}"#, "saved by a newer M*st"),
            (r#"{"version":1,"entries":[],"groups":[]}"#, "saved by a newer M*st"),
            ("{", "could not be set aside"),
        ] {
            let home = tempfile::tempdir().unwrap();
            let mut options = config(home.path());
            let startup = home.path().join("Startup.xml");
            fs::write(&startup, xml("startup=true")).unwrap();
            options.packages.push(startup);
            let root = home.path().join(DIRECTORY);
            ensure_directory(&root).unwrap();
            let path = root.join("manifest.json");
            fs::write(&path, text).unwrap();
            let lock = fs::File::create(root.join(".manifest.json.lock")).unwrap();
            lock.lock().unwrap();
            let s = open(&options).unwrap();
            assert!(shown(&s).contains(message), "{}", shown(&s));
            s.lua.load("assert(not startup)").exec().unwrap();
            // Without a manager nothing can write the list.
            assert!(run(&s, Request::List).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
            assert!(copies(&root).is_empty());
        }
    }

    #[test]
    fn a_package_uninstalled_by_a_script_stays_off_until_the_player_enables_it() {
        let home = tempfile::tempdir().unwrap();
        let mut options = config(home.path());
        let startup = home.path().join("Startup.xml");
        fs::write(&startup, xml("startup=true")).unwrap();
        options.packages.push(startup);
        options.web = false;
        // A terminal's command line installs its packages at every start.
        for _ in 0..2 {
            let s = open(&options).unwrap();
            s.lua
                .load("assert(startup and uninstallPackage('Startup') and #getPackages()==0)")
                .exec()
                .unwrap();
        }
        options.web = true;
        for (name, code) in [
            ("Saved", "saved=true"),
            ("Other", "other=true"),
            ("Itself", "itself=uninstallPackage('Itself')"),
        ] {
            let s = open(&options).unwrap();
            run(&s, install(&review(&s, name, code))).unwrap();
        }
        // Itself is removed as it starts, before the rest of the profile runs.
        let s = open(&options).unwrap();
        s.lua
            .load("assert(startup and saved and other and itself) assert(#getPackages()==3)")
            .exec()
            .unwrap();
        s.lua
            .load("assert(uninstallPackage('Saved') and uninstallPackage('Startup')) assert(#getPackages()==1)")
            .exec()
            .unwrap();
        let listed = |s: &Session| {
            let list = run(s, Request::List).unwrap().0;
            let names = |key: &str| -> Vec<String> {
                let items = list[key].as_array().unwrap();
                items.iter().map(|p| p["name"].as_str().unwrap().to_owned()).collect()
            };
            (names("packages"), names("available"))
        };
        let disabled = ["Itself", "Saved", "Startup"].map(String::from);
        let next = open(&options).unwrap();
        for s in [&s, &next] {
            let (on, mut off) = listed(s);
            off.sort();
            assert_eq!((on, off), (vec!["Other".to_owned()], disabled.to_vec()));
        }
        next.lua
            .load("assert(other and not saved and not startup and itself==nil) assert(#getPackages()==1)")
            .exec()
            .unwrap();
        let text = s.lua.load("return table.concat(getLines(0, getLineCount()), '\\n')");
        assert!(text
            .eval::<String>()
            .unwrap()
            .contains("A script uninstalled the package “Saved”."));
        // Only the player's own review brings it back.
        let restore = Request::Restore {
            name: "Saved".into(),
            revision: revision(&run(&next, Request::List).unwrap().0),
        };
        let candidate = run(&next, restore).unwrap().0;
        run(&next, install(&candidate)).unwrap();
        open(&options).unwrap().lua.load("assert(saved)").exec().unwrap();
    }

    #[test]
    fn a_package_that_cannot_be_uninstalled_for_good_is_kept() {
        let home = tempfile::tempdir().unwrap();
        let options = config(home.path());
        let s = open(&options).unwrap();
        run(&s, install(&review(&s, "Saved", "saved=true"))).unwrap();
        let live = open(&options).unwrap();
        let path = home.path().join(DIRECTORY).join("manifest.json");
        let mut other = fs::read(&path).unwrap();
        other.push(b'\n');
        fs::write(&path, &other).unwrap();
        live.lua
            .load(
                r#"
            removed=0
            registerAnonymousEventHandler("sysUninstallPackage", function() removed=removed+1 end)
            local ok, reason = uninstallPackage("Saved")
            assert(ok ~= true and reason ==
                "package 'Saved' was not uninstalled: Packages changed on disk. Reload your profile.", reason)
            assert(removed==0 and #getPackages()==1)
        "#,
            )
            .exec()
            .unwrap();
        assert_eq!(fs::read(&path).unwrap(), other);
    }

    #[test]
    fn copied_profile_runs_saved_packages_on_start() {
        let source = tempfile::tempdir().unwrap();
        let dest = tempfile::tempdir().unwrap();
        let original = open(&config(source.path())).unwrap();
        let candidate = review(&original, "Probe", "copied_package_ran = true");
        assert!(run(&original, install(&candidate)).unwrap().1);
        let target = dest.path().join(DIRECTORY);
        fs::create_dir(&target).unwrap();
        for entry in fs::read_dir(source.path().join(DIRECTORY)).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_file() {
                fs::copy(entry.path(), target.join(entry.file_name())).unwrap();
            }
        }
        let copied = open(&config(dest.path())).unwrap();
        copied.lua.load("assert(copied_package_ran == true)").exec().unwrap();
    }

    #[test]
    fn legacy_list_is_shared_but_removal_and_restoration_are_profile_local() {
        let home = tempfile::tempdir().unwrap();
        let mut options = config(home.path());
        let list = home.path().join("packages.json");
        let original = home.path().join("Demo.xml");
        fs::write(&original, xml("ready=true")).unwrap();
        package_list::resolve(&list, std::slice::from_ref(&original)).unwrap();
        options.package_list = Some(list.clone());
        let bytes = fs::read(&list).unwrap();
        let s = open(&options).unwrap();
        let data = run(&s, Request::List).unwrap().0;
        assert_eq!(data["packages"][0]["name"], "Demo");
        assert!(
            run(
                &s,
                Request::Remove {
                    name: "Demo".into(),
                    revision: revision(&data)
                }
            )
            .unwrap()
            .1
        );
        assert_eq!(fs::read(&list).unwrap(), bytes);
        fs::remove_file(&original).unwrap();
        let s = open(&options).unwrap();
        s.lua.load("assert(ready==nil)").exec().unwrap();
        let data = run(&s, Request::List).unwrap().0;
        assert_eq!(data["available"][0]["name"], "Demo");
        assert_eq!(disabled(&s), 1);
        let pending = run(
            &s,
            Request::Restore {
                name: "Demo".into(),
                revision: revision(&data),
            },
        )
        .unwrap()
        .0;
        assert!(run(&s, install(&pending)).unwrap().1);
        open(&options).unwrap().lua.load("assert(ready)").exec().unwrap();
        assert_eq!(fs::read(&list).unwrap(), bytes);
    }

    #[test]
    fn direct_package_can_be_removed_even_if_its_source_disappears() {
        let home = tempfile::tempdir().unwrap();
        let mut options = config(home.path());
        let path = home.path().join("Vanished.xml");
        fs::write(&path, xml("ready=true")).unwrap();
        options.packages.push(path.clone());
        let s = open(&options).unwrap();
        fs::remove_file(path).unwrap();
        let list = run(&s, Request::List).unwrap().0;
        run(
            &s,
            Request::Remove {
                name: "Vanished".into(),
                revision: revision(&list),
            },
        )
        .unwrap();
        let clean = open(&options).unwrap();
        clean.lua.load("assert(ready==nil)").exec().unwrap();
        let list = run(&clean, Request::List).unwrap().0;
        assert_eq!(list["packages"], json!([]));
        assert_eq!(list["available"], json!([]));
        assert_eq!(disabled(&clean), 0);
    }

    #[test]
    fn changed_archive_and_stale_manifests_fail_closed() {
        let home = tempfile::tempdir().unwrap();
        let options = config(home.path());
        let first = open(&options).unwrap();
        let stale = open(&options).unwrap();
        let p = review(&first, "First", "enabled=true");
        let q = review(&stale, "Second", "wrong=true");
        run(&first, install(&p)).unwrap();
        assert!(run(&stale, install(&q)).is_err());
        let root = home.path().join(DIRECTORY);
        let path = root.join(format!("{}.xml", p["candidate"]["sha256"].as_str().unwrap()));
        fs::write(&path, xml("wrong=true")).unwrap();
        assert!(open(&options).is_err());
        let manifest = root.join("manifest.json");
        fs::write(&manifest, "other editor").unwrap();
        rollback(&first);
        assert_eq!(fs::read(&manifest).unwrap(), b"other editor");
    }

    // Images in a large archive are not unpacked at the start, so only the
    // digest notices a changed one.
    #[test]
    fn changed_large_archives_are_refused() {
        use std::io::Write as _;
        let root = tempfile::tempdir().unwrap();
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let stored = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        zip.start_file("Big.xml", stored).unwrap();
        zip.write_all(b"<MudletPackage/>").unwrap();
        for i in 0..4 {
            zip.start_file(format!("{i}.png"), stored).unwrap();
            zip.write_all(&vec![i; 13 * 1024 * 1024]).unwrap();
        }
        let mut data = zip.finish().unwrap().into_inner();
        assert!(data.len() as u64 > mud_package::MAX_ARCHIVE);
        let pin = Pin {
            name: "Big".into(),
            sha256: digest(&data),
            xml: false,
            enabled: true,
            original: None,
        };
        let path = pin.path(root.path());
        fs::write(&path, &data).unwrap();
        let (package, _) = pin.load(root.path()).unwrap();
        // Windows keeps writers out while the archive is in use.
        #[cfg(windows)]
        assert!(fs::OpenOptions::new().write(true).open(&path).is_err());
        fs::remove_file(&path).unwrap();
        assert_eq!(package.lazy.as_ref().unwrap().read("3.png").unwrap()[0], 3);
        drop(package);
        let middle = data.len() / 2;
        data[middle] ^= 1;
        fs::write(&path, &data).unwrap();
        let error = pin.load(root.path()).err().unwrap().to_string();
        assert!(error.contains("changed since review"), "{error}");
    }

    #[test]
    fn a_start_clears_only_abandoned_archives() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join(DIRECTORY);
        let running = incoming(&root).unwrap();
        let abandoned = root.join(".mist-incoming-killed");
        fs::write(&abandoned, "part").unwrap();
        let folder = root.join(".mist-incoming-folder");
        fs::create_dir(&folder).unwrap();
        let saving = root.join(".tmpsaving");
        fs::write(&saving, "part").unwrap();
        let s = open(&config(home.path())).unwrap();
        assert!(!abandoned.exists());
        assert!(running.path().exists() && folder.exists() && saving.exists());
        let p = review(&s, "First", "enabled=true");
        run(&s, install(&p)).unwrap();
        drop(running);
        let left = fs::read_dir(&root).unwrap().filter(|entry| {
            let entry = entry.as_ref().unwrap();
            entry.file_type().unwrap().is_file() && entry.file_name().to_str().unwrap().starts_with(INCOMING)
        });
        assert_eq!(left.count(), 0);
    }

    #[test]
    fn a_name_in_other_case_replaces_and_says_so() {
        for (old, new) in [
            ("Mapper", "mapper"),
            ("Élan", "élan"),
            ("ÅNGSTRÖM", "A\u{30a}ngstro\u{308}m"),
        ] {
            for disable in [false, true] {
                let home = tempfile::tempdir().unwrap();
                let options = config(home.path());
                let s = open(&options).unwrap();
                run(&s, install(&review(&s, old, "mark='old'"))).unwrap();
                let s = open(&options).unwrap();
                if disable {
                    let revision = revision(&run(&s, Request::List).unwrap().0);
                    let name = old.into();
                    run(&s, Request::Remove { name, revision }).unwrap();
                }
                let s = open(&options).unwrap();
                let v = review(&s, new, "mark='new'");
                assert_eq!(v["candidate"]["replaces"], old, "{new} {disable}");
                run(&s, install(&v)).unwrap();
                let s = open(&options).unwrap();
                let names: Vec<_> = s
                    .profile
                    .packages
                    .borrow()
                    .installed
                    .iter()
                    .map(|p| p.name.clone())
                    .collect();
                assert_eq!(names, [new], "{disable}");
            }
        }
    }

    #[test]
    fn hidden_characters_are_refused_in_names_and_dropped_from_other_text() {
        let home = tempfile::tempdir().unwrap();
        let s = open(&config(home.path())).unwrap();
        for name in [
            "Safe\u{202e}gnp.exe\u{202c}Pack",
            "MyScripts\u{200b}",
            "\u{2066}x",
            "a\u{ad}b",
            "a\u{fe0f}",
        ] {
            let (filename, bytes) = (format!("{name}.xml"), xml(""));
            let error = run(&s, Request::Review { filename, bytes }).unwrap_err();
            assert!(error.contains("hidden") && !error.contains(hidden), "{error:?}");
        }
        for name in ["Élan", "地図", "خريطة", "Карта", "Map 🗺 2"] {
            assert_eq!(review(&s, name, "")["candidate"]["label"], name);
        }
        assert_eq!(label(Some(&"1.0\u{202e}9.9\u{200b}\n é".into())), "1.09.9 é");
    }

    #[test]
    fn an_old_package_with_a_hidden_name_can_be_told_apart_and_disabled() {
        let home = tempfile::tempdir().unwrap();
        let options = config(home.path());
        let s = open(&options).unwrap();
        run(&s, install(&review(&s, "MyScripts", "real=true"))).unwrap();
        let s = open(&options).unwrap();
        run(&s, install(&review(&s, "Old", "old=true"))).unwrap();
        drop(s);
        // An earlier version accepted this name.
        let name = "MyScripts\u{200b}";
        let dir = home.path().join(DIRECTORY);
        for entry in fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            let file = path.file_name().unwrap().to_str().unwrap().to_owned();
            if file.starts_with("Old") {
                fs::rename(&path, dir.join(file.replace("Old", name))).unwrap();
            } else if file.ends_with(".json") {
                let text = fs::read_to_string(&path)
                    .unwrap()
                    .replace("\"Old\"", &format!("\"{name}\""));
                fs::write(&path, text).unwrap();
            }
        }
        let s = open(&options).unwrap();
        let v = run(&s, Request::List).unwrap().0;
        let packages = v["packages"].as_array().unwrap();
        assert_eq!(packages.len(), 2, "{v}");
        let old = packages.iter().find(|p| p["name"] == name).unwrap();
        assert_eq!(old["label"], "MyScripts[U+200B]");
        let revision = revision(&v);
        run(
            &s,
            Request::Remove {
                name: name.into(),
                revision,
            },
        )
        .unwrap();
        let v = run(&open(&options).unwrap(), Request::List).unwrap().0;
        assert_eq!(v["packages"].as_array().unwrap().len(), 1, "{v}");
    }
}
