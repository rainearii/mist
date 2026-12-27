//! Read only the main-console session files created in this saved profile.
//! Return text to the WebView, never a document or a navigable resource.
use super::{Launcher, Result};
use serde::Serialize;
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
    time::UNIX_EPOCH,
};
use tauri::State;

const PAGE: u64 = 256 * 1024;
const MAX_ENTRIES: usize = 4096;

#[derive(Serialize, Debug)]
pub struct Entry {
    file: String,
    modified: u64,
    bytes: u64,
}

/// A stretch of one transcript. Pass `start` as the next `before` to read further back.
#[derive(Serialize, Debug)]
pub struct Page {
    text: String,
    start: u64,
    end: u64,
    size: u64,
}

fn valid(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".txt").or_else(|| name.strip_suffix(".html")) else {
        return false;
    };
    let Some(mut id) = stem.strip_prefix("session-") else {
        return false;
    };
    if let Some((label, rest)) = id.rsplit_once("--") {
        if !(1..=96).contains(&label.len()) || !label.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)) {
            return false;
        }
        id = rest;
    }
    let Some((time, suffix)) = id.split_once('-') else {
        return false;
    };
    (1..=30).contains(&time.len())
        && (1..=2).contains(&suffix.len())
        && time.bytes().chain(suffix.bytes()).all(|b| b.is_ascii_digit())
}

#[cfg(unix)]
struct Logs(rustix::fd::OwnedFd);
#[cfg(unix)]
impl Logs {
    fn open(root: &Path, profile: &str) -> io::Result<Self> {
        use rustix::fs::{open, openat, Mode, OFlags};
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mut dir = open(root, flags, Mode::empty())?;
        for component in ["profiles", profile, "logs"] {
            dir = openat(&dir, component, flags, Mode::empty())?;
        }
        Ok(Self(dir))
    }

    fn names(&self) -> io::Result<Vec<String>> {
        rustix::fs::Dir::read_from(&self.0)?
            .take(MAX_ENTRIES + 1)
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect()
    }

    fn file(&self, name: &str) -> io::Result<File> {
        use rustix::fs::{openat, Mode, OFlags};
        use std::os::unix::fs::MetadataExt;
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        let f: File = openat(&self.0, name, flags, Mode::empty())?.into();
        let meta = f.metadata()?;
        if !meta.is_file() || meta.nlink() != 1 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(f)
    }
}

#[cfg(not(unix))]
struct Logs(std::path::PathBuf);
#[cfg(not(unix))]
impl Logs {
    fn open(root: &Path, profile: &str) -> io::Result<Self> {
        let mut dir = root.to_owned();
        for component in ["profiles", profile, "logs"] {
            dir.push(component);
            if !dir.symlink_metadata()?.is_dir() {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        if !dir.canonicalize()?.starts_with(root.canonicalize()?) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self(dir))
    }
    fn names(&self) -> io::Result<Vec<String>> {
        std::fs::read_dir(&self.0)?
            .take(MAX_ENTRIES + 1)
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect()
    }
    fn file(&self, name: &str) -> io::Result<File> {
        let path = self.0.join(name);
        if !path.symlink_metadata()?.is_file() || !path.canonicalize()?.starts_with(self.0.canonicalize()?) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        File::open(path)
    }
}

// The client's HTML writer emits one fixed header, span tags and three
// text escapes. Strip tags first so a literal "&lt;span&gt;" stays visible.
fn plain(source: &str, first: bool) -> String {
    let body = if first {
        source.split_once("<body>").map_or(source, |(_, s)| s)
    } else {
        source
    };
    let mut text = String::new();
    let mut tag = false;
    for ch in body.chars() {
        match ch {
            '<' => tag = true,
            '>' => tag = false,
            _ if !tag => text.push(ch),
            _ => (),
        }
    }
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

impl Launcher {
    fn log_directory(&self, profile: &str) -> Result<Option<Logs>> {
        let p = self
            .read()?
            .into_iter()
            .find(|p| p.name == profile)
            .ok_or("Select a saved profile.")?;
        self.expand_profile(p)?.args()?;
        match Logs::open(&self.directory, profile) {
            Ok(logs) => Ok(Some(logs)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err("Cannot open this profile's logs directory.".into()),
        }
    }

    fn log_list(&self, profile: &str) -> Result<Vec<Entry>> {
        let Some(dir) = self.log_directory(profile)? else {
            return Ok(vec![]);
        };
        let names = dir.names().map_err(|_| "Cannot list logs.")?;
        if names.len() > MAX_ENTRIES {
            return Err("Too many files. Archive older logs outside this folder.".into());
        }
        let mut entries = Vec::new();
        for file in names.into_iter().filter(|name| valid(name)) {
            let Ok(meta) = dir.file(&file).and_then(|f| f.metadata()) else {
                continue;
            };
            let modified = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            entries.push(Entry {
                file,
                modified,
                bytes: meta.len(),
            });
        }
        entries.sort_unstable_by(|a, b| b.modified.cmp(&a.modified).then_with(|| b.file.cmp(&a.file)));
        Ok(entries)
    }

    fn log_page(&self, profile: &str, name: &str, before: Option<u64>) -> Result<Page> {
        let missing = "Cannot open this transcript. Refresh the list.";
        if !valid(name) {
            return Err(missing.into());
        }
        let mut file = self
            .log_directory(profile)?
            .ok_or(missing)?
            .file(name)
            .map_err(|_| missing)?;
        let size = file.metadata().map_err(|_| missing)?.len();
        let end = before.unwrap_or(size);
        if end > size || size > (1 << 53) - 1 {
            return Err(missing.into());
        }
        let mut start = end.saturating_sub(PAGE);
        let mut bytes = vec![0; (end - start) as usize];
        file.seek(SeekFrom::Start(start))
            .and_then(|_| file.read_exact(&mut bytes))
            .map_err(|_| missing)?;
        if start > 0 {
            // Prefer complete rows. Keep a long unbroken row moving forward.
            let skip = bytes
                .iter()
                .take(bytes.len() / 2)
                .position(|b| *b == b'\n')
                .map_or_else(
                    || bytes.iter().take(3).take_while(|b| **b & 0xc0 == 0x80).count(),
                    |n| n + 1,
                );
            start += skip as u64;
            bytes.drain(..skip);
        }
        let raw = String::from_utf8_lossy(&bytes);
        let mut text = if name.ends_with(".html") {
            plain(&raw, start == 0)
        } else {
            raw.into_owned()
        };
        text.retain(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'));
        Ok(Page { text, start, end, size })
    }
}

/// Lists the session transcripts of one profile.
#[tauri::command]
pub async fn transcripts(state: State<'_, Launcher>, profile: String) -> Result<Vec<Entry>> {
    state.log_list(&profile)
}

/// Returns the page that ends at `before`, or the last page of the file. HTML transcripts become plain text.
#[tauri::command]
pub async fn transcript_page(
    state: State<'_, Launcher>,
    profile: String,
    file: String,
    before: Option<u64>,
) -> Result<Page> {
    state.log_page(&profile, &file, before)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn setup() -> (tempfile::TempDir, Launcher, std::path::PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(root.path().to_owned())).unwrap();
        fs::write(root.path().join("connections.json"),r#"[{"name":"Alice","host":"game.example","port":443,"transport":"tls","user":"","subsystem":"","reconnect":false,"map":"","room":null,"packages":"","assets":"","automation":""}]"#).unwrap();
        assert!(launcher.log_list("Alice").unwrap().is_empty());
        let dir = root.path().join("profiles/Alice/logs");
        fs::create_dir_all(&dir).unwrap();
        (root, launcher, dir)
    }

    #[test]
    fn recognizes_custom_transcript_names_without_allowing_paths() {
        assert!(valid("session-hunt_2026-12-01--123456-0.html"));
        assert!(valid("session-a--b--123-10.txt"));
        for name in [
            "session-../x--123-0.txt",
            "session-foo--x-0.txt",
            "session-b:--12-1.txt",
        ] {
            assert!(!valid(name));
        }
    }

    #[test]
    fn lists_only_client_transcripts_and_extracts_html_as_text() {
        let (_root, state, dir) = setup();
        let name = "session-101-0.html";
        fs::write(dir.join("history.json"), "private").unwrap();
        fs::write(dir.join("session-not-a-log.txt"), "private").unwrap();
        fs::write(dir.join("notes.txt"), "private").unwrap();
        fs::write(
            dir.join(name),
            "<style>ignored</style><body><span style='color:orange'>Go &lt;east&gt;</span>&amp; &amp;gt;🌊\n",
        )
        .unwrap();
        let logs = state.log_list("Alice").unwrap();
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].file, name);
        let preview = state.log_page("Alice", name, None).unwrap();
        assert_eq!(preview.text, "Go <east>& &gt;🌊\n");
        assert_eq!(preview.end, logs[0].bytes);
        assert_eq!(preview.start, 0);
        assert!(state.log_page("Other", name, None).is_err());
        assert!(state.log_page("Alice", "../session-1-0.txt", None).is_err());
        assert!(state.log_page("Alice", "history.json", None).is_err());
        assert!(state.log_page("Alice", name, Some(u64::MAX)).is_err());
    }

    #[test]
    fn read_pages_keep_utf8_and_do_not_drop_lines() {
        let (_root, state, dir) = setup();
        let name = "session-102-7.txt";
        let source = format!("{}\n{}\nend", "🌊".repeat(70000), "hello\n".repeat(50000));
        fs::write(dir.join(name), &source).unwrap();
        let mut before = None;
        let mut pages = Vec::new();
        loop {
            let page = state.log_page("Alice", name, before).unwrap();
            assert!(page.end > page.start && page.end - page.start <= PAGE);
            pages.push(page.text);
            if page.start == 0 {
                break;
            }
            before = Some(page.start);
        }
        assert_eq!(pages.into_iter().rev().collect::<String>(), source);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_links_and_linked_log_directories() {
        use std::os::unix::fs::symlink;
        let (root, state, dir) = setup();
        let name = "session-123-2.txt";
        let target = root.path().join(name);
        fs::write(&target, "private").unwrap();
        symlink(&target, dir.join(name)).unwrap();
        fs::hard_link(&target, dir.join("session-123-3.txt")).unwrap();
        assert!(state.log_list("Alice").unwrap().is_empty());
        assert!(state.log_page("Alice", name, None).is_err());
        fs::rename(&dir, dir.with_file_name("old")).unwrap();
        symlink(root.path(), &dir).unwrap();
        assert!(state.log_list("Alice").is_err());
        assert!(state.log_page("Alice", name, None).is_err());
    }
}
