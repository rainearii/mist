//! The feed can only supply two programs at fixed names. Verify the original
//! manifest bytes before decoding, then stream both files into a fresh folder.
use super::*;
use ed25519_dalek::{Signature, VerifyingKey};
use reqwest::{blocking::Client, redirect::Policy, Url};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Seek},
    sync::{mpsc, Arc, Mutex},
    thread,
    time::Duration,
};

const MAX_META: u64 = 16384;
const MAX_PROGRAM: u64 = 512 * 1024 * 1024;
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Program {
    bytes: u64,
    sha256: String,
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
        Source::new(&config.feed)?;
        let key = VerifyingKey::from_bytes(&unhex(&config.public_key)?)?;
        if key.is_weak() {
            return Err("invalid update verification key".into());
        }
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

fn bounded(reader: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(MAX_META + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_META {
        return Err("update metadata too large".into());
    }
    Ok(bytes)
}

fn regular(path: &Path) -> Result<fs::File> {
    if !path.symlink_metadata()?.is_file() {
        return Err("expected a regular file".into());
    }
    Ok(fs::File::open(path)?)
}

/// Reads a regular file of at most 16 KiB. Links are refused.
pub(super) fn small(path: &Path) -> Result<Vec<u8>> {
    bounded(regular(path)?)
}

fn unhex<const N: usize>(s: &str) -> Result<[u8; N]> {
    if s.len() != N * 2 || !s.is_ascii() {
        return Err("invalid hex length".into());
    }
    let mut result = [0; N];
    for (i, out) in result.iter_mut().enumerate() {
        *out = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16)?;
    }
    Ok(result)
}

enum Source {
    Directory(PathBuf),
    Https { client: Client, url: Url, github: bool },
}

/// `/OWNER/REPO/releases/`, the only GitHub path accepted as a feed.
fn releases(path: &str) -> bool {
    let parts: Vec<_> = path.split('/').collect();
    matches!(parts[..], ["", owner, repo, "releases", ""] if !owner.is_empty() && !repo.is_empty())
}

/// GitHub answers a release download with a redirect to the tag and then to
/// its file server. Follow only those two steps. `previous` starts with the
/// requested address.
fn follow(feed: &Url, previous: &[Url], next: &Url) -> bool {
    let files = |url: &Url| {
        matches!(
            url.host_str(),
            Some("release-assets.githubusercontent.com" | "objects.githubusercontent.com")
        )
    };
    let tagged = format!("{}download/", feed.path());
    next.scheme() == "https"
        && next.port().is_none()
        && next.username().is_empty()
        && next.password().is_none()
        && previous.len() <= 2
        && !previous.iter().any(files)
        && (files(next) || (next.host_str() == Some("github.com") && next.path().starts_with(&tagged)))
}

impl Source {
    fn new(feed: &str) -> Result<Self> {
        if Path::new(feed).is_absolute() {
            return Ok(Self::Directory(feed.into()));
        }
        let url = Url::parse(feed)?;
        if url.scheme() != "https"
            || !url.path().ends_with('/')
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("feed must be an absolute directory or HTTPS base URL ending with /".into());
        }
        let github = url.host_str() == Some("github.com");
        if github && (url.port().is_some() || !releases(url.path())) {
            return Err("a GitHub feed must be https://github.com/OWNER/REPO/releases/".into());
        }
        let redirects = if github {
            let feed = url.clone();
            Policy::custom(move |attempt| {
                if follow(&feed, attempt.previous(), attempt.url()) {
                    attempt.follow()
                } else {
                    attempt.error("GitHub sent the download to an unexpected address")
                }
            })
        } else {
            Policy::none()
        };
        let client = Client::builder()
            .https_only(true)
            .connect_timeout(Duration::from_secs(5))
            .referer(false)
            .redirect(redirects)
            .build()?;
        Ok(Self::Https { client, url, github })
    }

    /// GitHub keeps every file of a release in one flat list, so the platform
    /// is part of each name there.
    fn metadata(&self, platform: &str, kind: &str) -> String {
        match self {
            Self::Https { github: true, .. } => format!("latest/download/{platform}.{kind}"),
            _ => format!("latest.{kind}"),
        }
    }

    fn program(&self, manifest: &Manifest, name: &str) -> String {
        let (n, platform) = (manifest.sequence, &manifest.platform);
        match self {
            Self::Https { github: true, .. } => format!("download/build-{n}/{platform}-{name}"),
            _ => format!("{n}/{name}"),
        }
    }

    fn open(&self, path: &str) -> Result<Box<dyn Read>> {
        match self {
            Self::Directory(dir) => {
                // Verbatim Windows paths (including canonicalized USB drives)
                // require native separators, whereas a feed URL uses slashes.
                let file = path.split('/').fold(dir.clone(), |base, part| base.join(part));
                Ok(Box::new(regular(&file)?))
            }
            Self::Https { client, url, .. } => {
                let small = path.ends_with(".json") || path.ends_with(".sig");
                let response = client
                    .get(url.join(path)?)
                    .timeout(Duration::from_secs(if small { 10 } else { 180 }))
                    .send()?;
                if !response.status().is_success() {
                    return Err(format!("update request failed: {}", response.status()).into());
                }
                Ok(Box::new(response))
            }
        }
    }

    fn manifest(&self, public_key: &str, platform: &str) -> Result<Manifest> {
        let key = VerifyingKey::from_bytes(&unhex(public_key)?)?;
        let bytes = bounded(self.open(&self.metadata(platform, "json"))?)?;
        let sig = Signature::from_slice(&bounded(self.open(&self.metadata(platform, "sig"))?)?)?;
        key.verify_strict(&bytes, &sig)?;
        let manifest: Manifest = serde_json::from_slice(&bytes)?;
        if manifest.platform != platform || manifest.sequence == 0 {
            return Err("wrong platform or invalid release number".into());
        }
        Ok(manifest)
    }
}

fn install(source: &Source, remote: &str, spec: &Program, path: &Path) -> Result<()> {
    download(
        || source.open(remote),
        !matches!(source, Source::Directory(_)),
        spec,
        path,
    )
}

fn download(
    mut open: impl FnMut() -> Result<Box<dyn Read>>,
    mut retry_partial: bool,
    spec: &Program,
    path: &Path,
) -> Result<()> {
    if !(1..=MAX_PROGRAM).contains(&spec.bytes) {
        return Err("invalid program size".into());
    }
    let expected = unhex::<32>(&spec.sha256)?;
    let mut out = fs::File::create_new(path)?;
    let mut buf = [0u8; 65536];
    loop {
        let mut input = open()?;
        let mut hasher = Sha256::new();
        let mut total = 0;
        loop {
            let n = match input.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) if retry_partial && total > 0 && total < spec.bytes => break,
                Err(e) => return Err(e.into()),
            };
            total += n as u64;
            if total > spec.bytes {
                return Err("program exceeds signed size".into());
            }
            hasher.update(&buf[..n]);
            out.write_all(&buf[..n])?;
        }
        // Restart only a truncated network body. Reuse the private staging
        // file, never a prefix of its contents or a different manifest.
        if retry_partial && total > 0 && total < spec.bytes {
            retry_partial = false;
            out.set_len(0)?;
            out.rewind()?;
            continue;
        }
        if total != spec.bytes || hasher.finalize()[..] != expected {
            return Err("release integrity check failed".into());
        }
        break;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        out.set_permissions(fs::Permissions::from_mode(0o755))?;
    }
    out.sync_all()?;
    Ok(())
}

fn read_config(root: &Path) -> Result<Config> {
    Ok(serde_json::from_slice(&small(&root.join("updates.json"))?)?)
}

/// Reads the feed's signed description of its newest release.
fn newest(config: &Config) -> Result<(Source, Manifest)> {
    let source = Source::new(&config.feed)?;
    let platform = format!("{}-{}", env::consts::OS, env::consts::ARCH);
    let manifest = source.manifest(&config.public_key, &platform)?;
    Ok((source, manifest))
}

/// Downloads and verifies the programs of a release into a fresh folder.
fn stage(root: &Path, source: &Source, manifest: &Manifest) -> Result<tempfile::TempDir> {
    let dir = tempfile::Builder::new()
        .prefix(STAGING)
        .tempdir_in(root.join("versions"))?;
    for (name, spec) in [("mist-client", &manifest.client), ("mist-desktop", &manifest.desktop)] {
        let name = executable(name);
        install(source, &source.program(manifest, &name), spec, &dir.path().join(&name))?;
    }
    if let Some(loader) = &manifest.loader {
        if !cfg!(windows) {
            return Err("unexpected Windows loader for this platform".into());
        }
        const NAME: &str = "WebView2Loader.dll";
        install(source, &source.program(manifest, NAME), loader, &dir.path().join(NAME))?;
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

    #[test]
    #[ignore = "downloads the signed Windows release from the GitHub feed in MIST_GITHUB_FEED"]
    fn github_windows_download() -> Result<()> {
        windows_download(&env::var("MIST_GITHUB_FEED")?)
    }

    fn windows_download(feed: &str) -> Result<()> {
        let source = Source::new(feed)?;
        let manifest = source.manifest(&env::var("MUD_UPDATE_PUBLIC_KEY")?, "windows-x86_64")?;
        let temp = tempfile::tempdir()?;
        for (name, spec) in [
            ("mist-client.exe", Some(&manifest.client)),
            ("mist-desktop.exe", Some(&manifest.desktop)),
            ("WebView2Loader.dll", manifest.loader.as_ref()),
        ] {
            if let Some(spec) = spec {
                install(&source, &source.program(&manifest, name), spec, &temp.path().join(name))?;
            }
        }
        Ok(())
    }

    /// A small file from a public release that is not ours. It shows that the
    /// client really follows the redirects of GitHub and that a feed cannot
    /// be led into another repository.
    #[test]
    #[ignore = "asks github.com"]
    fn github_redirects_are_followed_only_for_the_feed() -> Result<()> {
        let source = Source::new("https://github.com/cli/cli/releases/")?;
        let mut text = String::new();
        source
            .open("download/v2.0.0/gh_2.0.0_checksums.txt")?
            .read_to_string(&mut text)?;
        assert!(text.contains("gh_2.0.0_windows_amd64.zip"));
        // The newest release has no file of ours: the first redirect works, then 404.
        let error = source.open("latest/download/windows-x86_64.json").err().unwrap();
        assert!(error.to_string().contains("404"), "{error}");

        let Source::Https { client, .. } = Source::new("https://github.com/cli/other/releases/")? else {
            panic!("expected an HTTPS feed");
        };
        let error = client
            .get("https://github.com/cli/cli/releases/latest/download/windows-x86_64.json")
            .send()
            .unwrap_err();
        assert!(error.is_redirect(), "{error}");
        // Every other feed still refuses all redirects.
        let Source::Https { client, .. } = Source::new("https://example.org/feed/")? else {
            panic!("expected an HTTPS feed");
        };
        let reply = client
            .get("https://github.com/cli/cli/releases/download/v2.0.0/gh_2.0.0_checksums.txt")
            .send()?;
        assert!(reply.status().is_redirection());
        Ok(())
    }

    #[test]
    fn github_feed_names_and_redirects() -> Result<()> {
        for bad in [
            "https://github.com/",
            "https://github.com/owner/mist/",
            "https://github.com/owner/mist/releases/download/",
            "https://github.com//mist/releases/",
            "https://github.com/owner//releases/",
            "https://github.com:8443/owner/mist/releases/",
        ] {
            assert!(Source::new(bad).is_err(), "{bad}");
        }
        let feed = "https://github.com/owner/mist/releases/";
        let source = Source::new(feed)?;
        let spec = || Program {
            bytes: 1,
            sha256: String::new(),
        };
        let manifest = Manifest {
            sequence: 9,
            platform: "linux-x86_64".into(),
            client: spec(),
            desktop: spec(),
            loader: None,
        };
        assert_eq!(
            source.metadata("linux-x86_64", "sig"),
            "latest/download/linux-x86_64.sig"
        );
        assert_eq!(
            source.program(&manifest, "mist-client"),
            "download/build-9/linux-x86_64-mist-client"
        );
        let plain = Source::new("https://example.org/feed/")?;
        assert_eq!(plain.metadata("linux-x86_64", "sig"), "latest.sig");
        assert_eq!(plain.program(&manifest, "mist-client"), "9/mist-client");

        let feed = Url::parse(feed)?;
        let url = |text: &str| Url::parse(text).unwrap();
        let start = url("https://github.com/owner/mist/releases/latest/download/linux-x86_64.json");
        let tag = url("https://github.com/owner/mist/releases/download/build-9/linux-x86_64.json");
        let file = url("https://release-assets.githubusercontent.com/a/b?sig=c");
        assert!(follow(&feed, std::slice::from_ref(&start), &tag));
        assert!(follow(&feed, std::slice::from_ref(&tag), &file));
        assert!(follow(&feed, &[start.clone(), tag.clone()], &file));
        assert!(follow(
            &feed,
            std::slice::from_ref(&tag),
            &url("https://objects.githubusercontent.com/a")
        ));
        // At most two steps, and the file server is the last one.
        assert!(!follow(&feed, &[start.clone(), tag.clone(), tag.clone()], &file));
        assert!(!follow(&feed, std::slice::from_ref(&file), &file));
        assert!(!follow(&feed, std::slice::from_ref(&file), &tag));
        for bad in [
            "http://release-assets.githubusercontent.com/a",
            "https://release-assets.githubusercontent.com:8443/a",
            "https://user@release-assets.githubusercontent.com/a",
            "https://:pass@release-assets.githubusercontent.com/a",
            "https://release-assets.githubusercontent.com.example.org/a",
            "https://raw.githubusercontent.com/owner/mist/a",
            "https://example.org/owner/mist/releases/download/build-9/a",
            "https://github.com/owner/other/releases/download/build-9/a",
            "https://github.com/owner/mist/releases/download/../../other/a",
            "https://github.com/owner/mist/archive/a",
            "https://github.com/login",
        ] {
            assert!(!follow(&feed, std::slice::from_ref(&start), &url(bad)), "{bad}");
        }
        Ok(())
    }

    #[test]
    fn partial_network_body_restarts_once_from_zero() -> Result<()> {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("incomplete body"))
            }
        }
        let tmp = tempfile::tempdir()?;
        let spec = Program {
            bytes: 4,
            sha256: Sha256::digest(b"good").iter().map(|b| format!("{b:02x}")).collect(),
        };
        for (i, (first, second, network, tries, success)) in [
            ("x", "good", true, 2, true),
            ("bad", "good", true, 2, true),
            ("bad", "x", true, 2, false),
            ("bad", "fake", true, 2, false),
            ("fake", "good", true, 1, false),
            ("oversize", "good", true, 1, false),
            ("bad", "good", false, 1, false),
        ]
        .into_iter()
        .enumerate()
        {
            let mut calls = 0;
            let path = tmp.path().join(i.to_string());
            let result = download(
                || {
                    calls += 1;
                    if calls == 1 && first == "x" {
                        return Ok(Box::new(first.as_bytes().chain(Broken)));
                    }
                    Ok(Box::new(if calls == 1 { first } else { second }.as_bytes()))
                },
                network,
                &spec,
                &path,
            );
            assert_eq!(calls, tries);
            assert_eq!(result.is_ok(), success);
            if success {
                assert_eq!(fs::read(path)?, b"good");
            }
        }
        Ok(())
    }

    #[test]
    fn feed_policy_and_limits() {
        for bad in [
            "http://localhost/",
            "https://user@server/",
            "https://server/file",
            "relative",
            "https://server/?key=bad",
        ] {
            assert!(Source::new(bad).is_err());
        }
        assert!(Source::new("https://example.invalid/mud/").is_ok());
        assert!(bounded(io::repeat(1)).is_err());
        assert!(unhex::<32>("aa").is_err());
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
