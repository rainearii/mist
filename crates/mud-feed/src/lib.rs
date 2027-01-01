//! Reads a signed release feed: a small list, its Ed25519 signature, and the files that the list names with their
//! size and SHA-256. The starter of the portable folder and the Android app update themselves through it.
use ed25519_dalek::{Signature, VerifyingKey};
use reqwest::{
    blocking::{Client, ClientBuilder},
    redirect::Policy,
    Url,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    time::Duration,
};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub const MAX_META: u64 = 16384;
const MAX_PROGRAM: u64 = 512 * 1024 * 1024;
const META_TIME: Duration = Duration::from_secs(10);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Program {
    pub bytes: u64,
    pub sha256: String,
}

pub fn bounded(reader: impl Read) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(MAX_META + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_META {
        return Err("update metadata too large".into());
    }
    Ok(bytes)
}

pub fn regular(path: &Path) -> Result<fs::File> {
    if !path.symlink_metadata()?.is_file() {
        return Err("expected a regular file".into());
    }
    Ok(fs::File::open(path)?)
}

/// A usable Ed25519 key from its hex form.
pub fn key(hex: &str) -> Result<VerifyingKey> {
    let key = VerifyingKey::from_bytes(&unhex(hex)?)?;
    if key.is_weak() {
        return Err("invalid update verification key".into());
    }
    Ok(key)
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

pub enum Source {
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
    /// `prepare` can change how the web client is set up, such as where its certificates come from.
    pub fn new(feed: &str, prepare: impl FnOnce(ClientBuilder) -> ClientBuilder) -> Result<Self> {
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
        let client = prepare(Client::builder())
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

    /// A file of release `n`. `flat` is its name on GitHub, where all platforms share one list.
    pub fn program(&self, n: u64, name: &str, flat: &str) -> String {
        match self {
            Self::Https { github: true, .. } => format!("download/build-{n}/{flat}"),
            _ => format!("{n}/{name}"),
        }
    }

    fn open(&self, path: &str, time: Duration) -> Result<Box<dyn Read>> {
        match self {
            Self::Directory(dir) => {
                // Verbatim Windows paths (including canonicalized USB drives)
                // require native separators, whereas a feed URL uses slashes.
                let file = path.split('/').fold(dir.clone(), |base, part| base.join(part));
                Ok(Box::new(regular(&file)?))
            }
            Self::Https { client, url, .. } => {
                let response = client.get(url.join(path)?).timeout(time).send()?;
                if !response.status().is_success() {
                    return Err(format!("update request failed: {}", response.status()).into());
                }
                Ok(Box::new(response))
            }
        }
    }

    /// The list for this platform. Its original bytes are checked against the signature before anything reads them.
    pub fn signed(&self, public_key: &str, platform: &str) -> Result<Vec<u8>> {
        let bytes = bounded(self.open(&self.metadata(platform, "json"), META_TIME)?)?;
        let sig = Signature::from_slice(&bounded(self.open(&self.metadata(platform, "sig"), META_TIME)?)?)?;
        key(public_key)?.verify_strict(&bytes, &sig)?;
        Ok(bytes)
    }
}

/// Downloads a file of the feed into a new one at `path` and checks its size and hash.
pub fn install(source: &Source, remote: &str, spec: &Program, path: &Path) -> Result<()> {
    // At least three minutes, and enough for 32 KiB a second.
    let time = Duration::from_secs((spec.bytes / 32768).clamp(180, MAX_PROGRAM / 32768));
    download(
        || source.open(remote, time),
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A small file from a public release that is not ours. It shows that the
    /// client really follows the redirects of GitHub and that a feed cannot
    /// be led into another repository.
    #[test]
    #[ignore = "asks github.com"]
    fn github_redirects_are_followed_only_for_the_feed() -> Result<()> {
        let source = Source::new("https://github.com/cli/cli/releases/", |b| b)?;
        let mut text = String::new();
        source
            .open("download/v2.0.0/gh_2.0.0_checksums.txt", META_TIME)?
            .read_to_string(&mut text)?;
        assert!(text.contains("gh_2.0.0_windows_amd64.zip"));
        // The newest release has no file of ours: the first redirect works, then 404.
        let error = source
            .open("latest/download/windows-x86_64.json", META_TIME)
            .err()
            .unwrap();
        assert!(error.to_string().contains("404"), "{error}");

        let Source::Https { client, .. } = Source::new("https://github.com/cli/other/releases/", |b| b)? else {
            panic!("expected an HTTPS feed");
        };
        let error = client
            .get("https://github.com/cli/cli/releases/latest/download/windows-x86_64.json")
            .send()
            .unwrap_err();
        assert!(error.is_redirect(), "{error}");
        // Every other feed still refuses all redirects.
        let Source::Https { client, .. } = Source::new("https://example.org/feed/", |b| b)? else {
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
            assert!(Source::new(bad, |b| b).is_err(), "{bad}");
        }
        let feed = "https://github.com/owner/mist/releases/";
        let source = Source::new(feed, |b| b)?;
        assert_eq!(
            source.metadata("linux-x86_64", "sig"),
            "latest/download/linux-x86_64.sig"
        );
        assert_eq!(
            source.program(9, "mist-client", "linux-x86_64-mist-client"),
            "download/build-9/linux-x86_64-mist-client"
        );
        let plain = Source::new("https://example.org/feed/", |b| b)?;
        assert_eq!(plain.metadata("linux-x86_64", "sig"), "latest.sig");
        assert_eq!(
            plain.program(9, "mist-client", "linux-x86_64-mist-client"),
            "9/mist-client"
        );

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
            assert!(Source::new(bad, |b| b).is_err());
        }
        assert!(Source::new("https://example.invalid/mud/", |b| b).is_ok());
        assert!(bounded(io::repeat(1)).is_err());
        assert!(unhex::<32>("aa").is_err());
    }
}
