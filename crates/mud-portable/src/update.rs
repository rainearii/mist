//! The feed can only supply two programs at fixed names. Verify the original
//! manifest bytes before decoding, then stream both files into a fresh folder.
use super::*;
use mud_feed::{bounded, install, regular, Program, Source, MAX_META};
use std::{
    sync::{mpsc, Arc, Mutex},
    thread,
    time::Duration,
};

/// How long the starter waits for a running automatic update once the player
/// has closed the desktop program, and once that program failed. A release
/// that does not start must still be able to get its successor.
const CLOSED_TIME: Duration = Duration::from_secs(5);
const FAILED_TIME: Duration = Duration::from_secs(120);
const STAGING: &str = ".staging-";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    automatic: bool,
    public_key: String,
    feed: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    sequence: u64,
    platform: String,
    client: Program,
    desktop: Program,
    loader: Option<Program>,
}

/// Writes `updates.json`. A feed and key can only be set once: with `feed` an existing file is kept and this
/// fails, without it only `automatic` changes.
pub(super) fn configure(root: &Path, feed: Option<(String, String)>, automatic: bool) -> Result<()> {
    let path = root.join("updates.json");
    let create = feed.is_some();
    let config = match feed {
        Some((feed, public_key)) => Config {
            automatic,
            feed,
            public_key,
        },
        None => Config {
            automatic,
            ..serde_json::from_slice::<Config>(&small(&path)?)?
        },
    };
    if automatic || create {
        source(&config.feed)?;
        mud_feed::key(&config.public_key)?;
    }
    let mut file = tempfile::NamedTempFile::new_in(root)?;
    let bytes = serde_json::to_vec_pretty(&config)?;
    if bytes.len() as u64 > MAX_META {
        return Err("configuration too large".into());
    }
    file.write_all(&bytes)?;
    file.as_file().sync_all()?;
    persist(file, &path, create)
}

// A Windows scanner can briefly hold a handle without FILE_SHARE_DELETE
// after close. A denied replacement can surface as access denied, sharing
// violation or lock violation. Retry for at most 775 ms, keeping the staged file.
fn retry(err: &io::Error, attempt: u32) -> bool {
    if cfg!(windows) && matches!(err.raw_os_error(), Some(5 | 32 | 33)) && attempt < 5 {
        std::thread::sleep(Duration::from_millis(25 << attempt));
        return true;
    }
    false
}

/// Puts a finished temporary file in place. With `create`, an existing file makes it fail.
pub(super) fn persist(mut file: tempfile::NamedTempFile, path: &Path, create: bool) -> Result<()> {
    let mut attempt = 0;
    loop {
        let result = if create {
            file.persist_noclobber(path)
        } else {
            file.persist(path)
        };
        match result {
            Ok(_) => return Ok(()),
            Err(err) if retry(&err.error, attempt) => {
                file = err.file;
                attempt += 1;
            }
            Err(err) => return Err(err.into()),
        }
    }
}

/// Reads a regular file of at most 16 KiB. Links are refused.
pub(super) fn small(path: &Path) -> Result<Vec<u8>> {
    bounded(regular(path)?)
}

fn source(feed: &str) -> Result<Source> {
    Source::new(feed, |builder| builder)
}

fn manifest(source: &Source, public_key: &str, platform: &str) -> Result<Manifest> {
    let manifest: Manifest = serde_json::from_slice(&source.signed(public_key, platform)?)?;
    if manifest.platform != platform || manifest.sequence == 0 {
        return Err("wrong platform or invalid release number".into());
    }
    Ok(manifest)
}

fn program(source: &Source, manifest: &Manifest, name: &str) -> String {
    source.program(manifest.sequence, name, &format!("{}-{name}", manifest.platform))
}

fn read_config(root: &Path) -> Result<Config> {
    Ok(serde_json::from_slice(&small(&root.join("updates.json"))?)?)
}

/// Reads the feed's signed description of its newest release.
fn newest(config: &Config) -> Result<(Source, Manifest)> {
    let source = source(&config.feed)?;
    let platform = format!("{}-{}", env::consts::OS, env::consts::ARCH);
    let manifest = manifest(&source, &config.public_key, &platform)?;
    Ok((source, manifest))
}

/// Downloads and verifies the programs of a release into a fresh folder.
fn stage(root: &Path, source: &Source, manifest: &Manifest) -> Result<tempfile::TempDir> {
    let dir = tempfile::Builder::new()
        .prefix(STAGING)
        .tempdir_in(root.join("versions"))?;
    for (name, spec) in [("mist-client", &manifest.client), ("mist-desktop", &manifest.desktop)] {
        let name = executable(name);
        install(source, &program(source, manifest, &name), spec, &dir.path().join(&name))?;
    }
    if let Some(loader) = &manifest.loader {
        if !cfg!(windows) {
            return Err("unexpected Windows loader for this platform".into());
        }
        const NAME: &str = "WebView2Loader.dll";
        install(source, &program(source, manifest, NAME), loader, &dir.path().join(NAME))?;
    }
    Ok(dir)
}

/// Selects a staged release for the next start. The caller holds `.update.lock`.
/// The running release stays on disk as `previous`.
fn select(root: &Path, state: State, n: u64, dir: &tempfile::TempDir) -> Result<()> {
    let new = version(root, n);
    if new.try_exists()? {
        // A crash after rename and before the pointer swap may leave this
        // directory behind. Never trust it or remove it on the user's behalf,
        // but do not let it stand in the way of this release either.
        let mut aside = new.with_extension("leftover");
        let mut count = 1;
        while aside.try_exists()? {
            count += 1;
            aside.set_extension(format!("leftover{count}"));
        }
        rename(&new, &aside)?;
    }
    rename(dir.path(), &new)?;
    let next = State {
        current: n,
        highest: n,
        previous: Some(state.current),
    };
    if let Err(error) = next.save(root) {
        // Back to its temporary name, so that it is removed and the next try starts afresh.
        let _ = rename(&new, dir.path());
        return Err(error);
    }
    eprintln!("Installed portable release {n}");
    Ok(())
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let mut attempt = 0;
    while let Err(error) = fs::rename(from, to) {
        if !retry(&error, attempt) {
            return Err(error);
        }
        attempt += 1;
    }
    Ok(())
}

/// `--update` and `--check-update`. Installs the newest release if its sequence is above every one installed
/// before, so an old signed release cannot be offered again. The caller holds `.update.lock`.
pub(super) fn apply(root: &Path, state: State, check_only: bool) -> Result<()> {
    let (source, manifest) = newest(&read_config(root)?)?;
    let n = manifest.sequence;
    if n <= state.highest {
        println!("No newer release. Active {}", state.current);
        return Ok(());
    }
    if check_only {
        println!("Release {n} available");
        return Ok(());
    }
    select(root, state, n, &stage(root, &source, &manifest)?)
}

/// An automatic update that runs beside the desktop program, so a slow server
/// never holds up the start. What it installs is used by the next start.
pub(super) struct Automatic {
    /// Held while a release is selected. True once the starter wants to end.
    stopped: Arc<Mutex<bool>>,
    done: mpsc::Receiver<()>,
}

impl Automatic {
    /// Returns None if another starter is already downloading. The caller holds `.update.lock`, but the download
    /// does not: rollback and the other maintenance switches keep working meanwhile.
    pub(super) fn start(root: &Path, report: impl Fn(String) + Send + 'static) -> Result<Option<Self>> {
        let lock = open_lock(root, ".download.lock")?;
        match lock.try_lock() {
            Ok(()) => (),
            Err(fs::TryLockError::WouldBlock) => return Ok(None),
            Err(err) => return Err(err.into()),
        }
        remove_abandoned(root)?;
        let stopped = Arc::new(Mutex::new(false));
        let (sender, done) = mpsc::channel();
        let (root, flag) = (root.to_owned(), stopped.clone());
        thread::spawn(move || {
            if let Err(err) = automatic(&root, &flag) {
                report(format!("Automatic update skipped. {err}"));
            }
            drop(lock);
            let _ = sender.send(());
        });
        Ok(Some(Self { stopped, done }))
    }

    /// Waits a moment for the update, then makes sure that ending the process cannot interrupt the selection of
    /// a release. A download that is cut off here starts again next time.
    pub(super) fn finish(self, failed: bool) {
        let time = if failed { FAILED_TIME } else { CLOSED_TIME };
        if self.done.recv_timeout(time) == Err(mpsc::RecvTimeoutError::Timeout) {
            *self.stopped.lock().unwrap_or_else(|e| e.into_inner()) = true;
        }
    }
}

fn automatic(root: &Path, stopped: &Mutex<bool>) -> Result<()> {
    if !root.join("updates.json").try_exists()? {
        return Ok(());
    }
    let config = read_config(root)?;
    if !config.automatic {
        return Ok(());
    }
    let (source, manifest) = newest(&config)?;
    if manifest.sequence <= State::read(root)?.highest {
        return Ok(());
    }
    let dir = stage(root, &source, &manifest)?;
    let lock = open_lock(root, ".update.lock")?;
    lock.lock()?;
    // The player may have updated, rolled back or turned this off meanwhile.
    let state = State::read(root)?;
    let stopped = stopped.lock().unwrap_or_else(|e| e.into_inner());
    if *stopped || manifest.sequence <= state.highest || !read_config(root)?.automatic {
        return Ok(());
    }
    select(root, state, manifest.sequence, &dir)
}

/// Removes downloads that an earlier starter could not finish. Holding both locks proves that none is in use.
fn remove_abandoned(root: &Path) -> Result<()> {
    for entry in fs::read_dir(root.join("versions"))? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with(STAGING) && entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use serde_json::json;
    use sha2::{Digest, Sha256};

    #[test]
    #[ignore = "downloads the signed Windows release from the GitHub feed in MIST_GITHUB_FEED"]
    fn github_windows_download() -> Result<()> {
        windows_download(&env::var("MIST_GITHUB_FEED")?)
    }

    fn windows_download(feed: &str) -> Result<()> {
        let source = source(feed)?;
        let manifest = manifest(&source, &env::var("MUD_UPDATE_PUBLIC_KEY")?, "windows-x86_64")?;
        let temp = tempfile::tempdir()?;
        for (name, spec) in [
            ("mist-client.exe", Some(&manifest.client)),
            ("mist-desktop.exe", Some(&manifest.desktop)),
            ("WebView2Loader.dll", manifest.loader.as_ref()),
        ] {
            if let Some(spec) = spec {
                install(
                    &source,
                    &program(&source, &manifest, name),
                    spec,
                    &temp.path().join(name),
                )?;
            }
        }
        Ok(())
    }

    #[test]
    fn signed_pair_or_no_change() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let feed = root.join("feed");
        fs::create_dir_all(feed.join("2"))?;
        fs::create_dir_all(version(root, 1))?;
        fs::create_dir(root.join("data"))?;
        fs::write(root.join("data/connections.json"), "keep")?;
        let state = State {
            current: 1,
            highest: 1,
            previous: None,
        };
        state.save(root)?;
        let key = SigningKey::from_bytes(&[7; 32]);
        let hex = |b: &[u8]| b.iter().map(|v| format!("{v:02x}")).collect::<String>();
        let feed = feed.canonicalize()?;
        let cfg = json!({"automatic":true,"public_key":hex(key.verifying_key().as_bytes()),"feed":feed});
        fs::write(root.join("updates.json"), cfg.to_string())?;
        let spec = |s: &str| json!({"bytes":s.len(),"sha256":hex(&Sha256::digest(s))});
        let mut m = json!({"sequence":2,"platform":"invalid","client":spec("first"),"desktop":spec("second")});
        let publish = |msg: &str| -> Result<()> {
            fs::write(feed.join("latest.json"), msg)?;
            fs::write(feed.join("latest.sig"), key.sign(msg.as_bytes()).to_bytes())?;
            Ok(())
        };
        publish(&m.to_string())?;
        assert!(apply(root, state, true).is_err());
        m["platform"] = format!("{}-{}", env::consts::OS, env::consts::ARCH).into();
        fs::write(feed.join("latest.json"), m.to_string())?;
        // Same key, different bytes than the signed message.
        assert!(apply(root, state, true).is_err());
        publish(&m.to_string())?;
        apply(root, state, true)?;
        assert_eq!(State::read(root)?, state);
        for name in ["mist-client", "mist-desktop"] {
            fs::write(version(root, 1).join(executable(name)), "old")?;
        }
        let client = feed.join("2").join(executable("mist-client"));
        let desktop = feed.join("2").join(executable("mist-desktop"));
        fs::write(client, "first")?;
        for bad in ["", "bogus!", "too long"] {
            fs::write(&desktop, bad)?;
            assert!(apply(root, state, false).is_err());
            assert!(automatic(root, &Mutex::new(false)).is_err());
            assert_eq!(State::read(root)?, state);
            assert_eq!(fs::read_dir(root.join("versions"))?.count(), 1);
        }
        fs::write(&desktop, "second")?;
        // While another window selects a release, the player turns updates off, closes the desktop program, or
        // installs the same release and rolls it back.
        let on = fs::read_to_string(root.join("updates.json"))?;
        let rolled_back = State { highest: 2, ..state };
        for (config, stop, now) in [
            (on.replace("true", "false"), false, state),
            (on.clone(), true, state),
            (on.clone(), false, rolled_back),
        ] {
            let lock = open_lock(root, ".update.lock")?;
            lock.lock()?;
            let stopped = Mutex::new(false);
            thread::scope(|scope| {
                let update = scope.spawn(|| automatic(root, &stopped).map_err(|e| e.to_string()));
                while fs::read_dir(root.join("versions")).unwrap().count() == 1 {
                    assert!(!update.is_finished());
                    thread::yield_now();
                }
                fs::write(root.join("updates.json"), config).unwrap();
                *stopped.lock().unwrap() = stop;
                now.save(root).unwrap();
                lock.unlock().unwrap();
                update.join().unwrap()
            })?;
            assert_eq!(State::read(root)?, now);
            state.save(root)?;
            assert_eq!(fs::read_dir(root.join("versions"))?.count(), 1);
            fs::write(root.join("updates.json"), &on)?;
        }
        // The last step fails: nothing of the release stays, and the next try works.
        let names = || -> Result<Vec<_>> {
            let mut names = fs::read_dir(root.join("versions"))?
                .map(|entry| Ok(entry?.file_name().into_string().unwrap()))
                .collect::<Result<Vec<_>>>()?;
            names.sort();
            Ok(names)
        };
        let active = root.join("active.json");
        fs::remove_file(&active)?;
        fs::create_dir(&active)?;
        assert!(apply(root, state, false).is_err());
        assert_eq!(names()?, ["1"]);
        fs::remove_dir(&active)?;
        state.save(root)?;
        // Folders that a crash left behind are neither used nor removed.
        for name in ["2", "2.leftover"] {
            fs::create_dir(root.join("versions").join(name))?;
            fs::write(root.join("versions").join(name).join("mine"), name)?;
        }
        automatic(root, &Mutex::new(false))?;
        assert_eq!(names()?, ["1", "2", "2.leftover", "2.leftover2"]);
        assert_eq!(fs::read(root.join("versions/2.leftover/mine"))?, b"2.leftover");
        assert_eq!(fs::read(root.join("versions/2.leftover2/mine"))?, b"2");
        assert!(!version(root, 2).join("mine").exists());
        let next = State::read(root)?;
        assert_eq!((next.current, next.previous), (2, Some(1)));
        assert_eq!(fs::read(next.release(root)?.join(executable("mist-client")))?, b"first");
        assert_eq!(
            fs::read(next.release(root)?.join(executable("mist-desktop")))?,
            b"second"
        );
        next.rollback(root)?;
        let back = State::read(root)?;
        assert_eq!(back.current, 1);
        assert_eq!(back.highest, 2);
        apply(root, back, false)?;
        automatic(root, &Mutex::new(false))?;
        assert_eq!(State::read(root)?, back);
        assert_eq!(fs::read(root.join("data/connections.json"))?, b"keep");
        Ok(())
    }
}
