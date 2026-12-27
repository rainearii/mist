//! Async, manifest-bound asset transfers. Only the session thread calls Lua.
use super::{
    assets::{Bundle, Manifest},
    fetch, Session,
};
use mlua::Function;
use mud_core::script_path;
use mud_lua::profile::Package;
use std::{
    cell::RefCell,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    rc::Rc,
};
use tempfile::{NamedTempFile, TempDir};
use tokio::sync::mpsc;

#[derive(Clone)]
pub enum Source {
    Local(PathBuf),
    Https,
}

struct Request {
    filename: String,
    bundle: Bundle,
}

/// A folder in the profile for one unfinished install. The open lock tells a
/// later start whether its client is still running. It has to close before
/// the folder goes, so it comes first.
struct Staging {
    _lock: fs::File,
    directory: TempDir,
}

struct Staged {
    staging: Staging,
    destination: PathBuf,
    package: Package,
}

pub struct Completion {
    filename: String,
    result: io::Result<(Staged, NamedTempFile)>,
    bytes: usize,
}

type Pending = Rc<RefCell<Option<(String, Staged)>>>;

/// Verified artwork downloads for packages with an asset manifest.
pub struct Downloads {
    manifests: Rc<RefCell<Vec<Manifest>>>,
    home: PathBuf,
    receiver: mpsc::Receiver<Completion>,
    offline: Option<Function>,
    pending: Pending,
}

// Also blocks general requests held in pre-manifest Lua closures.
pub(super) struct AssetOnly;

pub(super) const MARKER: &str = ".mud-asset-sha256";
const STAGING: &str = ".mist-asset-";
const LOCK: &str = "lock";
const FILES: &str = "files";

impl Downloads {
    /// A matching verified asset has priority during its completion callback.
    pub fn staged(&self) -> impl Fn(&str) -> bool + 'static {
        let pending = self.pending.clone();
        move |name| {
            pending
                .borrow()
                .as_ref()
                .is_some_and(|(file, _)| script_path(file.as_ref()) == script_path(name.as_ref()))
        }
    }

    pub fn new(session: &Session, home: &Path, source: Option<Source>) -> mlua::Result<Self> {
        let (tx, receiver) = mpsc::channel(1);
        clear_unfinished(home);
        let manifests = Rc::new(RefCell::new(Vec::<Manifest>::new()));
        let pending = Pending::default();
        let offline = if let Some(source) = source {
            session.lua.set_app_data(AssetOnly);
            let (requests, mut jobs) = mpsc::channel::<Request>(8);
            let root = home.to_owned();
            tokio::spawn(async move {
                while let Some(request) = jobs.recv().await {
                    let bytes = request.bundle.bytes;
                    let filename = request.filename;
                    let result = prepare(&source, root.clone(), filename.clone(), request.bundle).await;
                    if tx
                        .send(Completion {
                            filename,
                            result,
                            bytes,
                        })
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            });
            let indices = manifests.clone();
            session.lua.globals().set(
                "downloadFile",
                session
                    .lua
                    .create_function(move |_, (filename, url): (String, String)| {
                        let Some(bundle) = indices.borrow().iter().find_map(|m| m.lookup(&url)) else {
                            return Ok((false, "URL missing from asset manifest".to_owned()));
                        };
                        if requests.try_send(Request { filename, bundle }).is_err() {
                            return Ok((false, "asset queue full".to_owned()));
                        }
                        Ok((true, url))
                    })?,
            )?;
            let ready = pending.clone();
            let packages = session.profile.packages.clone();
            session.lua.globals().set(
                "installPackage",
                session.lua.create_function(move |lua, filename: String| {
                    let Some((_, staged)) = ready.borrow_mut().take_if(|(path, _)| path == &filename) else {
                        return Ok((
                            false,
                            Some("expected a verified asset during sysDownloadDone".to_string()),
                        ));
                    };
                    let name = staged.package.name.clone();
                    if packages.borrow().modules.contains_key(&name)
                        || packages.borrow().installed.iter().any(|p| p.name == name)
                    {
                        return Ok((false, Some(format!("duplicate package {name}"))));
                    }
                    if let Err(error) = publish(&staged) {
                        return Ok((false, Some(error.to_string())));
                    }
                    packages.borrow_mut().installed.push(staged.package);
                    let raise = lua.globals().get::<Function>("raiseEvent")?;
                    raise.call::<()>(("sysInstall", name.as_str()))?;
                    if packages.borrow().installed.iter().any(|p| p.name == name) {
                        raise.call::<()>(("sysInstallPackage", name, filename))?;
                    }
                    Ok((true, None))
                })?,
            )?;
            None
        } else {
            // Defer failures until Lua returns to the event loop. TsunamiUI
            // queues the rest of its artwork behind the first pending request.
            let indices = manifests.clone();
            Some(
                session
                    .lua
                    .create_function(move |_, (filename, url): (String, String)| {
                        if !indices.borrow().iter().any(|m| m.lookup(&url).is_some()) {
                            return Ok((false, "URL missing from asset manifest".to_owned()));
                        }
                        let error = io::Error::other("Asset downloads disabled. Use --asset-dir or --download-assets.");
                        if tx
                            .try_send(Completion {
                                filename,
                                result: Err(error),
                                bytes: 0,
                            })
                            .is_err()
                        {
                            return Ok((false, "asset queue full".to_owned()));
                        }
                        Ok((true, url))
                    })?,
            )
        };
        Ok(Self {
            offline,
            home: home.to_owned(),
            manifests,
            receiver,
            pending,
        })
    }

    /// Adds a package's manifest. From then on scripts can only download listed files.
    pub fn register(&self, session: &Session, index: &[u8]) -> io::Result<()> {
        let manifest = Manifest::parse(index)?;
        session.lua.set_app_data(AssetOnly);
        if let Some(callback) = &self.offline {
            if self.manifests.borrow().is_empty() {
                session
                    .lua
                    .globals()
                    .raw_set("downloadFile", callback.clone())
                    .map_err(|err| io::Error::other(err.to_string()))?;
            }
        }
        let mut records = session.profile.packages.borrow_mut();
        for bundle in manifest.bundles() {
            let dir = self.home.join(&bundle.name);
            if read_marker(&dir).is_ok_and(|s| s == bundle.sha256.as_bytes())
                && bundle
                    .files
                    .iter()
                    .all(|(file, size)| crate::art::matches_size(&dir, file, *size))
                && !records.modules.contains_key(&bundle.name)
                && !records.installed.iter().any(|p| p.name == bundle.name)
            {
                records.installed.push(Package {
                    name: bundle.name.clone(),
                    ..Default::default()
                });
            }
        }
        self.manifests.borrow_mut().push(manifest);
        Ok(())
    }

    pub async fn recv(&mut self) -> Option<Delivery> {
        self.receiver.recv().await.map(|completion| Delivery {
            completion,
            pending: self.pending.clone(),
        })
    }
}

pub struct Delivery {
    completion: Completion,
    pending: Pending,
}

impl Delivery {
    /// The archive stays temporary until Lua can be told that it is ready.
    pub fn deliver(self, session: &Session) -> mlua::Result<()> {
        let Completion {
            filename,
            result,
            bytes,
        } = self.completion;
        let raise = session.lua.globals().get::<Function>("raiseEvent")?;
        // Keep the archive temporary until Lua can receive the completion.
        // A cancelled transfer or a dropped session leaves no published file.
        let result = result.and_then(|(staged, archive)| {
            crate::storage::publish_new(archive, filename.as_ref()).map_err(|e| e.error)?;
            Ok(staged)
        });
        match result {
            Ok(staged) => {
                self.pending.replace(Some((filename.clone(), staged)));
                let result = raise.call::<()>(("sysDownloadDone", filename, bytes));
                self.pending.take();
                result
            }
            Err(error) => raise.call::<()>(("sysDownloadError", error.to_string(), filename)),
        }
    }
}

fn read_marker(dir: &Path) -> io::Result<Vec<u8>> {
    // checked_read requires a regular file of exactly 64 bytes and
    // reads at most one extra byte to catch growth after the stat.
    crate::art::checked_read(dir, MARKER, Some(64))
}

impl Staging {
    fn new(home: &Path) -> io::Result<Self> {
        let directory = tempfile::Builder::new().prefix(STAGING).tempdir_in(home)?;
        let lock = fs::File::create_new(directory.path().join(LOCK))?;
        crate::storage::claim(&lock)?;
        Ok(Self { _lock: lock, directory })
    }

    fn files(&self) -> PathBuf {
        self.directory.path().join(FILES)
    }
}

/// Remove what a killed client left behind. Another client may be using the
/// same profile, so a folder goes only when nobody holds its lock.
fn clear_unfinished(home: &Path) {
    for entry in fs::read_dir(home).into_iter().flatten().flatten() {
        let ours = entry.file_name().to_str().is_some_and(|name| name.starts_with(STAGING));
        if !ours || !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        let lock = crate::storage::regular(&entry.path().join(LOCK), false);
        if lock.is_ok_and(|file| crate::storage::abandoned(&file)) {
            if let Err(error) = fs::remove_dir_all(entry.path()) {
                eprintln!("Unfinished artwork remains in {} ({error})", entry.path().display());
            }
        }
    }
}

/// Put verified artwork in place. A damaged copy of the same bundle moves to
/// a backup folder first. Anything without its marker is not ours to move.
fn publish(staged: &Staged) -> io::Result<()> {
    let destination = &staged.destination;
    let files = staged.staging.files();
    match destination.symlink_metadata() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return fs::rename(files, destination),
        found => found?,
    };
    let marker = fs::read(files.join(MARKER))?;
    // Reading the marker refuses links, so only our own folder can match.
    if !read_marker(destination).is_ok_and(|found| found == marker) {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "asset directory already exists",
        ));
    }
    let name = &staged.package.name;
    // Never cleaned up automatically: it may hold files the player added.
    let backup = tempfile::Builder::new()
        .prefix(&format!(".mud-backup-{name}-"))
        .tempdir_in(destination.parent().ok_or(io::ErrorKind::InvalidInput)?)?
        .keep()
        .join(name);
    fs::rename(destination, &backup)?;
    if let Err(error) = fs::rename(files, destination) {
        fs::rename(&backup, destination)?;
        return Err(error);
    }
    eprintln!(
        "Replaced damaged artwork {name}. The old copy is in {}",
        backup.display()
    );
    Ok(())
}

async fn prepare(
    source: &Source,
    home: PathBuf,
    filename: String,
    bundle: Bundle,
) -> io::Result<(Staged, NamedTempFile)> {
    let data = match source {
        Source::Https => fetch::download(&bundle.url, bundle.bytes).await?,
        Source::Local(dir) => {
            let path = dir.join(format!("{}.mpackage", bundle.name));
            let limit = bundle.bytes as u64 + 1;
            crate::blocking(move || {
                let mut data = Vec::new();
                crate::storage::regular(&path, false)?
                    .take(limit)
                    .read_to_end(&mut data)?;
                Ok::<_, io::Error>(data)
            })
            .await??
        }
    };
    crate::blocking(move || stage(&home, Path::new(&filename), &bundle, &data)).await?
}

fn stage(home: &Path, filename: &Path, bundle: &Bundle, data: &[u8]) -> io::Result<(Staged, NamedTempFile)> {
    let package = bundle.verify(data)?;
    let parent = filename.parent().ok_or(io::ErrorKind::InvalidInput)?.canonicalize()?;
    if !parent.starts_with(home.canonicalize()?) || filename.extension().is_none_or(|e| e != "mpackage") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected .mpackage destination inside profile",
        ));
    }
    let staging = Staging::new(home)?;
    let files = staging.files();
    for (relative, contents) in package.files {
        let path = files.join(relative);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::File::create_new(path)?.write_all(&contents)?;
    }
    fs::write(files.join(MARKER), &bundle.sha256)?;
    let mut archive = NamedTempFile::new_in(staging.directory.path())?;
    archive.write_all(data)?;
    Ok((
        Staged {
            staging,
            destination: home.join(&bundle.name),
            package: Package {
                name: package.name,
                info: package.info,
                resources: Vec::new(),
            },
        },
        archive,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::digest;
    use std::time::Duration;
    use zip::{write::SimpleFileOptions, ZipWriter};

    fn fixture(dir: &Path) -> Vec<u8> {
        let path = dir.join("Logo.mpackage");
        let mut zip = ZipWriter::new(fs::File::create(&path).unwrap());
        for (name, body) in [("Logo.xml", "<MudletPackage/>"), ("images/badge.svg", "<svg/>")] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
        let data = fs::read(path).unwrap();
        serde_json::to_vec(&serde_json::json!({
            "base":"https://example.invalid/",
            "artwork":[{"name":"Logo","bytes":data.len(),"sha256":digest(&data),"files":{"images/badge.svg":6}}]
        }))
        .unwrap()
    }

    #[test]
    fn oversized_asset_marker_is_rejected_by_reader() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join(MARKER);
        fs::write(&path, [b'a'; 4096]).unwrap();
        assert!(read_marker(dir.path()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn asset_marker_must_not_be_a_link() {
        let dir = TempDir::new().unwrap();
        fs::write(dir.path().join("target"), [b'a'; 64]).unwrap();
        let path = dir.path().join(MARKER);
        std::os::unix::fs::symlink("target", &path).unwrap();
        assert!(read_marker(dir.path()).is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn registered_asset_cannot_cross_a_linked_directory() {
        let home = TempDir::new().unwrap();
        let index = fixture(home.path());
        let manifest = Manifest::parse(&index).unwrap();
        let bundle = manifest.bundles().next().unwrap();
        let dir = home.path().join("Logo");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join(MARKER), &bundle.sha256).unwrap();
        let other = TempDir::new().unwrap();
        fs::write(other.path().join("badge.svg"), b"<svg/>").unwrap();
        std::os::unix::fs::symlink(other.path(), dir.join("images")).unwrap();
        let session = Session::new("test", home.path()).unwrap();
        let downloads = Downloads::new(&session, home.path(), None).unwrap();
        downloads.register(&session, &index).unwrap();
        assert!(session.profile.packages.borrow().installed.is_empty());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn local_asset_archive_must_not_be_a_link_even_with_matching_digest() {
        let home = TempDir::new().unwrap();
        let other = TempDir::new().unwrap();
        let manifest = Manifest::parse(&fixture(other.path())).unwrap();
        let bundle = manifest.bundles().next().unwrap().clone();
        let name = "Logo.mpackage";
        std::os::unix::fs::symlink(other.path().join(name), home.path().join(name)).unwrap();
        let file = home.path().join("out.mpackage").to_string_lossy().into_owned();
        assert!(
            prepare(&Source::Local(home.path().into()), home.path().into(), file, bundle)
                .await
                .is_err()
        );
    }

    async fn deliver(downloads: &mut Downloads, session: &Session) {
        tokio::time::timeout(Duration::from_secs(5), downloads.recv())
            .await
            .unwrap()
            .unwrap()
            .deliver(session)
            .unwrap();
    }

    #[tokio::test]
    async fn verified_install_is_scoped_to_completion_and_survives_restart() {
        let home = TempDir::new().unwrap();
        let index = fixture(home.path());
        let session = Session::new("test", home.path()).unwrap();
        let mut downloads = Downloads::new(&session, home.path(), Some(Source::Local(home.path().into()))).unwrap();
        // A local pin for a removed file at this same destination must
        // never intercept a verified asset during its completion event.
        let target = home.path().join("download.mpackage");
        fs::write(&target, b"different bytes").unwrap();
        let mut allowed = crate::packages::Allowed::default();
        allowed.pin(target.clone()).unwrap();
        fs::remove_file(target).unwrap();
        crate::packages::load(
            &session,
            &[],
            None,
            &allowed,
            &mut downloads,
            &crate::art::Art::new(home.path()),
        )
        .unwrap();
        downloads.register(&session, &index).unwrap();
        session
            .lua
            .load(
                r#"
            local file = getMudletHomeDir()..'/download.mpackage'
            assert(not installPackage(file))
            assert(not downloadFile(file,'https://example.invalid/bad.mpackage'))
            registerAnonymousEventHandler('sysInstallPackage',function(_,name,path)
                assert(name=='Logo' and path==file)
                installed=true
            end)
            registerAnonymousEventHandler('sysDownloadDone',function(_,path,size)
                local f = assert(io.open(path,'rb'))
                assert(path==file and f:seek('end')==size)
                f:close()
                assert(not installPackage(file..'.other'))
                assert(installPackage(file))
                assert(not installPackage(file))
                os.remove(file)
                done=true
            end)
            assert(downloadFile(file,'https://example.invalid/Logo.mpackage'))
        "#,
            )
            .exec()
            .unwrap();
        deliver(&mut downloads, &session).await;
        session
            .lua
            .load("assert(done and installed and getPackages()[1]=='Logo')")
            .exec()
            .unwrap();
        let path = home.path().join("Logo/images/badge.svg");
        assert_eq!(fs::read(&path).unwrap(), b"<svg/>");
        let restored = Session::new("test", home.path()).unwrap();
        let mut offline = Downloads::new(&restored, home.path(), None).unwrap();
        restored.lua.load("assert(downloadFile==nil)").exec().unwrap();
        offline.register(&restored, &index).unwrap();
        restored
            .lua
            .load(
                r#"
                assert(getPackages()[1]=='Logo' and installPackage==nil)
                local file=getMudletHomeDir()..'/offline.mpackage'
                registerAnonymousEventHandler('sysDownloadError',function(_,reason,path)
                    assert(path==file and reason:find('--asset-dir',1,true))
                    warned=true
                end)
                assert(not downloadFile(file,'https://example.invalid/bad.mpackage'))
                assert(downloadFile(file,'https://example.invalid/Logo.mpackage'))
                assert(not warned)
            "#,
            )
            .exec()
            .unwrap();
        deliver(&mut offline, &restored).await;
        restored.lua.load("assert(warned)").exec().unwrap();
        assert!(!home.path().join("offline.mpackage").exists());
        fs::write(path, b"").unwrap();
        let damaged = Session::new("test", home.path()).unwrap();
        Downloads::new(&damaged, home.path(), None)
            .unwrap()
            .register(&damaged, &index)
            .unwrap();
        assert!(damaged.profile.packages.borrow().installed.is_empty());
    }

    #[tokio::test]
    async fn corrupt_data_and_existing_files_are_left_alone() {
        let home = TempDir::new().unwrap();
        let index = fixture(home.path());
        let session = Session::new("test", home.path()).unwrap();
        let mut downloads = Downloads::new(&session, home.path(), Some(Source::Local(home.path().into()))).unwrap();
        downloads.register(&session, &index).unwrap();
        let dest = home.path().join("out.mpackage");
        fs::write(&dest, b"existing").unwrap();
        session
            .lua
            .load(
                r#"
            local file=getMudletHomeDir()..'/out.mpackage'
            function start() assert(downloadFile(file,'https://example.invalid/Logo.mpackage')) end
            registerAnonymousEventHandler('sysDownloadError',function(_,reason,path)
                assert(path==file)
                failure=reason
            end)
            start()
        "#,
            )
            .exec()
            .unwrap();
        deliver(&mut downloads, &session).await;
        assert_eq!(fs::read(&dest).unwrap(), b"existing");
        session.lua.load("assert(failure); failure=nil").exec().unwrap();
        fs::remove_file(&dest).unwrap();
        let source = home.path().join("Logo.mpackage");
        let mut data = fs::read(&source).unwrap();
        data[0] ^= 1;
        fs::write(source, data).unwrap();
        session.lua.load("start()").exec().unwrap();
        deliver(&mut downloads, &session).await;
        session
            .lua
            .load("assert(failure:find('SHA-256',1,true))")
            .exec()
            .unwrap();
        assert!(!dest.exists() && !home.path().join("Logo").exists());
    }

    /// Install Logo over whatever is at its destination. Returns Lua's verdict.
    async fn install_over(home: &Path) -> String {
        let index = fixture(home);
        let session = Session::new("test", home).unwrap();
        let mut downloads = Downloads::new(&session, home, Some(Source::Local(home.into()))).unwrap();
        downloads.register(&session, &index).unwrap();
        session
            .lua
            .load(
                r#"
            local file=getMudletHomeDir()..'/out.mpackage'
            registerAnonymousEventHandler('sysDownloadDone',function()
                local ok,why=installPackage(file)
                os.remove(file)
                result=ok and 'installed' or why
            end)
            assert(downloadFile(file,'https://example.invalid/Logo.mpackage'))
        "#,
            )
            .exec()
            .unwrap();
        deliver(&mut downloads, &session).await;
        session.lua.globals().get("result").unwrap()
    }

    fn hidden(home: &Path) -> Vec<PathBuf> {
        let entries = fs::read_dir(home).unwrap().map(|entry| entry.unwrap().path());
        entries
            .filter(|path| path.file_name().unwrap().to_str().unwrap().starts_with('.'))
            .collect()
    }

    #[tokio::test]
    async fn damaged_artwork_is_replaced_and_the_old_copy_is_kept() {
        let home = TempDir::new().unwrap();
        let home = home.path();
        assert_eq!(install_over(home).await, "installed");
        assert!(hidden(home).is_empty());
        let logo = home.join("Logo");
        fs::remove_file(logo.join("images/badge.svg")).unwrap();
        fs::write(logo.join("notes"), b"mine").unwrap();
        assert_eq!(install_over(home).await, "installed");
        assert_eq!(fs::read(logo.join("images/badge.svg")).unwrap(), b"<svg/>");
        assert!(!logo.join("notes").exists());
        let kept = hidden(home);
        assert_eq!(kept.len(), 1);
        assert_eq!(fs::read(kept[0].join("Logo/notes")).unwrap(), b"mine");
    }

    #[tokio::test]
    async fn other_folders_with_an_artwork_name_are_left_alone() {
        for marker in [None, Some("0".repeat(64))] {
            let home = TempDir::new().unwrap();
            let logo = home.path().join("Logo");
            fs::create_dir(&logo).unwrap();
            fs::write(logo.join("notes"), b"mine").unwrap();
            if let Some(marker) = marker {
                fs::write(logo.join(MARKER), marker).unwrap();
            }
            assert!(install_over(home.path()).await.contains("already exists"));
            assert_eq!(fs::read(logo.join("notes")).unwrap(), b"mine");
            assert!(hidden(home.path()).is_empty());
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_linked_artwork_folder_is_left_alone() {
        let home = TempDir::new().unwrap();
        let other = TempDir::new().unwrap();
        assert_eq!(install_over(other.path()).await, "installed");
        fs::remove_file(other.path().join("Logo/images/badge.svg")).unwrap();
        let logo = home.path().join("Logo");
        std::os::unix::fs::symlink(other.path().join("Logo"), &logo).unwrap();
        assert!(install_over(home.path()).await.contains("already exists"));
        assert!(logo.is_symlink() && hidden(home.path()).is_empty());
    }

    #[tokio::test]
    async fn a_start_clears_only_abandoned_artwork() {
        let home = TempDir::new().unwrap();
        let running = Staging::new(home.path()).unwrap();
        let abandoned = home.path().join(".mist-asset-killed");
        fs::create_dir_all(abandoned.join(FILES)).unwrap();
        fs::write(abandoned.join(LOCK), b"").unwrap();
        let unknown = home.path().join(".mist-asset-notes");
        fs::create_dir(&unknown).unwrap();
        let session = Session::new("test", home.path()).unwrap();
        Downloads::new(&session, home.path(), None).unwrap();
        assert!(!abandoned.exists());
        assert!(running.directory.path().exists() && unknown.exists());
    }
}
