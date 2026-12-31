//! The list of community packages in Explore. Mudlet's own list is asked at most once a
//! day, when the player opens Explore. The list that came with M*st is used until then.
use super::packages::{pinned, Item};
use crate::storage::Storage;
#[cfg(target_os = "emscripten")]
use crate::web::reqwest;
use mud_core::hidden;
use reqwest::header::{HeaderMap, HeaderValue};
use serde::{Deserialize, Serialize};
use std::{io, path::Path, time::SystemTime};

const ADDRESS: &str =
    "https://raw.githubusercontent.com/Mudlet/mudlet-package-repository/main/packages/mpkg.packages.json";
const DAY: u64 = 24 * 3600;
const HOUR: u64 = 3600;
/// Mudlet's list has 0.4 MB.
const MAX_LIST: usize = 4 * 1024 * 1024;
const MAX_PACKAGES: usize = 5000;

/// Mudlet's list as it was when last asked, without what Explore does not show.
#[derive(Clone, Default, Deserialize, Serialize)]
pub(super) struct Saved {
    /// When to ask again, in seconds since 1970.
    next: u64,
    /// What GitHub called this version. It sends nothing again while that is current.
    etag: String,
    packages: Vec<Listed>,
}

#[derive(Clone, Deserialize, Serialize)]
struct Listed {
    #[serde(alias = "filename")]
    file: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    title: String,
}

/// A package as the page gets it. Only one that was tested with M*st has a checksum.
#[derive(Serialize)]
pub(super) struct Entry {
    pub(super) file: String,
    version: String,
    author: String,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) sha256: Option<&'static str>,
}

pub(super) enum Answer {
    Unchanged,
    List { etag: String, body: Vec<u8> },
}

/// The name becomes part of an address and of a file name.
fn proper(file: &str) -> bool {
    file.len() <= 200
        && !file.starts_with('.')
        && !file.contains(|c| hidden(c) || r#"/\:*?"<>|%#"#.contains(c))
        && [".mpackage", ".zip"].iter().any(|end| file.ends_with(end))
}

fn text(value: &str) -> String {
    value.chars().filter(|&c| !hidden(c)).take(200).collect()
}

/// One odd entry must not take the others away.
fn read(body: &[u8]) -> io::Result<Vec<Listed>> {
    #[derive(Deserialize)]
    struct List {
        packages: Vec<serde_json::Value>,
    }
    let list: List = serde_json::from_slice(body)?;
    let packages: Vec<_> = list
        .packages
        .into_iter()
        .filter_map(|item| serde_json::from_value::<Listed>(item).ok())
        .filter(|item| proper(&item.file))
        .take(MAX_PACKAGES)
        .map(|item| Listed {
            version: text(&item.version),
            author: text(&item.author),
            title: text(&item.title),
            file: item.file,
        })
        .collect();
    if packages.is_empty() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(packages)
}

impl Saved {
    fn due(&self, now: u64) -> bool {
        // A clock that was set back must not stop the checks for years.
        now >= self.next || self.next - now > DAY
    }

    fn take(&mut self, answer: io::Result<Answer>, now: u64) {
        self.next = now + DAY;
        match answer {
            Ok(Answer::Unchanged) if !self.packages.is_empty() => {}
            Ok(Answer::List { etag, body })
                if read(&body).is_ok_and(|list| {
                    self.packages = list;
                    true
                }) =>
            {
                self.etag = etag
            }
            // The list from before stays. Not every visit asks a site that is out of reach.
            _ => self.next = now + HOUR,
        }
    }

    pub(super) fn entries(&self) -> Vec<Entry> {
        let tested = &pinned().items;
        let same = |own: &Item, item: &Listed| own.file == item.file && own.version == item.version;
        if self.packages.is_empty() {
            return tested
                .iter()
                .map(|item| Entry {
                    file: item.file.clone(),
                    version: item.version.clone(),
                    author: String::new(),
                    title: String::new(),
                    sha256: Some(&item.sha256),
                })
                .collect();
        }
        self.packages
            .iter()
            .filter(|item| !pinned().unusable.iter().any(|own| same(own, item)))
            .map(|item| Entry {
                file: item.file.clone(),
                version: item.version.clone(),
                author: item.author.clone(),
                title: item.title.clone(),
                sha256: tested.iter().find(|own| same(own, item)).map(|own| own.sha256.as_str()),
            })
            .collect()
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

/// `known` also holds what could not be saved. Another game may have asked since.
fn load(known: &mut Saved, path: &Path) -> Option<Storage> {
    let file = Storage::open(path).ok()?;
    if let Some(saved) = file.contents().and_then(|b| serde_json::from_slice::<Saved>(b).ok()) {
        if saved.next > known.next || known.packages.is_empty() && !saved.packages.is_empty() {
            *known = saved;
            known.packages.retain(|item| proper(&item.file));
        }
    }
    Some(file)
}

async fn update(known: &mut Saved, path: &Path, now: u64, ask: impl AsyncFnOnce(&str) -> io::Result<Answer>) {
    let file = load(known, path);
    if !known.due(now) {
        return;
    }
    let answer = ask(&known.etag).await;
    known.take(answer, now);
    if let (Some(mut file), Ok(bytes)) = (file, serde_json::to_vec(known)) {
        // Saving is only for the next start. If another game saved first, its list is as new.
        let _ = file.save(&bytes);
    }
}

async fn ask(etag: &str) -> io::Result<Answer> {
    let failed = |error: reqwest::Error| io::Error::other(error.without_url());
    let mut headers = HeaderMap::new();
    if let (false, Ok(value)) = (etag.is_empty(), HeaderValue::from_str(etag)) {
        headers.insert("if-none-match", value);
    }
    let client = crate::fetch::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(failed)?;
    let request = client.request(reqwest::Method::GET, ADDRESS).headers(headers);
    let mut response = request.send().await.map_err(failed)?;
    if response.status() == reqwest::StatusCode::NOT_MODIFIED {
        return Ok(Answer::Unchanged);
    }
    if response.status() != reqwest::StatusCode::OK {
        return Err(io::Error::other(format!("HTTP {}", response.status())));
    }
    let etag = response.headers().get("etag").and_then(|value| value.to_str().ok());
    let etag = etag.unwrap_or_default().to_owned();
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(failed)? {
        if chunk.len() > MAX_LIST - body.len() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(Answer::List { etag, body })
}

/// With `check`, Mudlet's list is asked if that has not been done today.
pub(super) async fn list(known: &tokio::sync::Mutex<Saved>, path: &Path, check: bool) -> Vec<Entry> {
    let mut known = known.lock().await;
    // The browser version cannot download packages.
    if check && cfg!(not(target_os = "emscripten")) {
        update(&mut known, path, now(), ask).await;
    } else {
        load(&mut known, path);
    }
    known.entries()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn answer(list: serde_json::Value) -> io::Result<Answer> {
        Ok(Answer::List {
            etag: "\"one\"".into(),
            body: serde_json::to_vec(&serde_json::json!({ "packages": list })).unwrap(),
        })
    }

    #[tokio::test]
    async fn mudlet_is_asked_once_a_day_and_after_a_failure_once_an_hour() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("explore.json");
        let new = || answer(serde_json::json!([{"filename":"New.mpackage","version":"1"}]));
        let mut known = Saved::default();
        update(&mut known, &path, NOW, async |etag| {
            assert_eq!(etag, "");
            Err(io::ErrorKind::TimedOut.into())
        })
        .await;
        // What came with M*st stays, and the next visit does not ask at once.
        assert_eq!(known.entries().len(), pinned().items.len());
        update(&mut known, &path, NOW + HOUR - 1, async |_| {
            panic!("asked again too soon")
        })
        .await;
        update(&mut known, &path, NOW + HOUR, async |_| new()).await;
        assert_eq!(known.entries().len(), 1);
        // Another game finds the saved list. A day later only changes are sent.
        let start = NOW + HOUR;
        let mut other = Saved::default();
        update(&mut other, &path, start + DAY - 1, async |_| {
            panic!("asked twice in a day")
        })
        .await;
        assert_eq!(other.entries()[0].file, "New.mpackage");
        update(&mut other, &path, start + DAY, async |etag| {
            assert_eq!(etag, "\"one\"");
            Ok(Answer::Unchanged)
        })
        .await;
        assert_eq!(other.entries().len(), 1);
        update(&mut other, &path, start + 2 * DAY - 1, async |_| {
            panic!("an unchanged list was asked again")
        })
        .await;
        // A damaged answer leaves the list. So does a clock that was set back, which asks again.
        update(&mut other, &path, NOW - 9 * DAY, async |_| {
            answer(serde_json::json!([]))
        })
        .await;
        assert_eq!(other.entries()[0].file, "New.mpackage");
        assert_eq!(other.next, NOW - 9 * DAY + HOUR);
    }

    #[tokio::test]
    async fn a_folder_that_cannot_be_written_does_not_cause_more_questions() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("explore.json");
        std::fs::create_dir(&path).unwrap();
        let mut known = Saved::default();
        let new = answer(serde_json::json!([{"filename":"New.zip"}]));
        update(&mut known, &path, NOW, async |_| new).await;
        update(&mut known, &path, NOW + 1, async |_| panic!("asked twice")).await;
        assert_eq!(known.entries().len(), 1);
    }

    #[test]
    fn only_what_was_tested_has_a_checksum() {
        let (own, bad) = (&pinned().items[0], &pinned().unusable[0]);
        let mut saved = Saved::default();
        saved.take(
            answer(serde_json::json!([
                {"filename":own.file, "version":own.version, "author":"A\u{202e}b", "title":"x".repeat(999)},
                {"filename":bad.file, "version":"999"}, {"filename":bad.file, "version":bad.version},
                {"filename":"../up.mpackage"}, {"filename":"a/b.zip"}, {"filename":"a\\b.zip"}, {"filename":".zip"},
                {"filename":"run.exe"}, {"filename":"a\u{202e}b.zip"}, {"filename":"a%2fb.zip"}, {"filename":7}, 7,
            ])),
            NOW,
        );
        let list = saved.entries();
        assert_eq!(
            list.len(),
            2,
            "{:?}",
            list.iter().map(|item| &item.file).collect::<Vec<_>>()
        );
        assert_eq!(list[0].sha256, Some(own.sha256.as_str()));
        assert_eq!((list[0].author.as_str(), list[0].title.len()), ("Ab", 200));
        // A version that is known not to start is left out. A later one may do better.
        assert_eq!((list[1].version.as_str(), list[1].sha256), ("999", None));
    }
}
