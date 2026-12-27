//! Dated copies of the rules file and the package list, made before the first
//! change of a day and before one of them is restored. Everything here stays in
//! one folder, and only names made here are listed, read or removed.
use crate::{package_manager::ensure_directory, storage, storage::Storage, Result, Session};
use serde::Serialize;
use serde_json::Value;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

const FOLDER: &str = ".mist-backups";
/// How many copies of one file stay.
const KEEP: usize = 10;
const LIMIT: usize = 8 * 1024 * 1024;

pub(super) struct Backups {
    folder: PathBuf,
    prefix: String,
}

#[derive(Serialize)]
pub(super) struct Entry {
    name: String,
    /// Local date and time, `YYYY-MM-DD HH:MM`.
    at: String,
    bytes: u64,
}

fn stamp() -> String {
    let zone = jiff::tz::TimeZone::try_system().unwrap_or(jiff::tz::TimeZone::UTC);
    let now = jiff::Timestamp::now().to_zoned_datetime(zone);
    format!(
        "{:04}-{:02}-{:02}-{:02}{:02}{:02}{:03}",
        now.year(),
        now.month(),
        now.day(),
        now.hour(),
        now.minute(),
        now.second(),
        now.millisecond()
    )
}

/// The local date for a file name, `YYYY-MM-DD`.
pub(super) fn today() -> String {
    stamp()[..10].to_owned()
}

/// Stopwatch times move on their own, so they do not count as a change.
fn same(a: &[u8], b: &[u8]) -> bool {
    let read = |bytes| {
        let mut value: Value = serde_json::from_slice(bytes).ok()?;
        if let Some(value) = value.as_object_mut() {
            value.remove("stopwatches");
        }
        Some(value)
    };
    a == b || read(a).is_some_and(|a| Some(a) == read(b))
}

impl Backups {
    /// Copies of a rules file stay beside it. A game can use any file, so its name is part of theirs.
    pub fn rules(file: &Path) -> Self {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        Self {
            folder: file.with_file_name(FOLDER),
            prefix: format!("rules-{}-", name.strip_suffix(".json").unwrap_or(&name)),
        }
    }

    pub fn packages(home: &Path) -> Self {
        Self {
            folder: home.join(FOLDER),
            prefix: "package-list-".into(),
        }
    }

    /// The date part of a name made here, or None for any other file.
    fn date<'a>(&self, name: &'a str) -> Option<&'a str> {
        let date = name.strip_prefix(&self.prefix)?.strip_suffix(".json")?;
        let shape = |(i, c): (usize, u8)| {
            if matches!(i, 4 | 7 | 10) {
                c == b'-'
            } else {
                c.is_ascii_digit()
            }
        };
        (date.len() == 20 && date.bytes().enumerate().all(shape)).then_some(date)
    }

    /// Newest first.
    pub fn list(&self) -> Result<Vec<Entry>> {
        match self.folder.symlink_metadata() {
            Ok(meta) if meta.is_dir() => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(e.into()),
            _ => return Err("The backup folder must be a local folder, not a link.".into()),
        }
        let mut list = Vec::new();
        for item in fs::read_dir(&self.folder)? {
            let item = item?;
            let Ok(name) = item.file_name().into_string() else {
                continue;
            };
            let Some(date) = self.date(&name) else { continue };
            // Does not follow a link.
            let meta = item.metadata()?;
            if meta.is_file() {
                list.push(Entry {
                    at: format!("{} {}:{}", &date[..10], &date[11..13], &date[13..15]),
                    bytes: meta.len(),
                    name,
                });
            }
        }
        list.sort_by(|a, b| b.name.cmp(&a.name));
        Ok(list)
    }

    /// A copy from the list. The name comes from the page, so it only selects one.
    pub fn read(&self, name: &str) -> Result<Vec<u8>> {
        if !self.list()?.iter().any(|entry| entry.name == name) {
            return Err("This backup is no longer there. Open the list again.".into());
        }
        storage::read(&self.folder.join(name), LIMIT)?.ok_or_else(|| "This backup is no longer there.".into())
    }

    /// Before the first change of a day.
    fn daily(&self, previous: &[u8]) -> Result<()> {
        let today = &stamp()[..10];
        if self.list()?.iter().any(|entry| entry.at.starts_with(today)) {
            return Ok(());
        }
        self.keep(previous, None)
    }

    /// Copies `bytes` unless an equal copy exists, then removes the oldest
    /// copies, but never `needed`.
    pub fn keep(&self, bytes: &[u8], needed: Option<&str>) -> Result<()> {
        if let Some(copy) = self.copy(bytes, needed)? {
            storage::Disk::now().sync(&copy)?;
        }
        Ok(())
    }

    /// Like [`Self::keep`], but leaves it to the caller to wait for the disk.
    pub fn copy(&self, bytes: &[u8], needed: Option<&str>) -> Result<Option<fs::File>> {
        let equal = |entry: &Entry| {
            storage::read(&self.folder.join(&entry.name), LIMIT)
                .is_ok_and(|old| old.is_some_and(|old| same(&old, bytes)))
        };
        if self.list()?.iter().any(equal) {
            return Ok(None);
        }
        ensure_directory(&self.folder)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.folder)?;
        file.write_all(bytes)?;
        let (made, copy) = loop {
            let name = format!("{}{}.json", self.prefix, stamp());
            match storage::publish_new(file, &self.folder.join(&name)) {
                Ok(copy) => break (name, copy),
                // Another window used this millisecond.
                Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => file = e.file,
                Err(e) => return Err(e.error.into()),
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        for old in self.list()?.iter().skip(KEEP) {
            if old.name != made && Some(old.name.as_str()) != needed {
                if let Err(e) = fs::remove_file(self.folder.join(&old.name)) {
                    eprintln!("Could not remove the old backup {}: {e}", old.name);
                }
            }
        }
        Ok(Some(copy))
    }

    /// Saves `file`, after a copy of what it held if this is the first change
    /// today. A failed copy does not stop the save. It returns a warning.
    pub fn save(&self, file: &mut Storage, bytes: &[u8]) -> io::Result<Option<String>> {
        let mut warning = None;
        file.save_after(bytes, |old| {
            warning = self.before(old.path(), old.contents());
            Ok(())
        })?;
        Ok(warning)
    }

    /// Like [`Self::save`] with [`Storage::save_later`]. A `copy` that was just
    /// made has to be on the disk first.
    pub fn save_later(self, file: &mut Storage, bytes: &[u8], copy: Option<fs::File>) -> io::Result<()> {
        let path = file.path().to_owned();
        let disk = storage::Disk::now();
        file.save_later(bytes, move |previous| {
            if let Some(copy) = copy {
                disk.sync(&copy)?;
            }
            Ok(self.before(&path, previous))
        })
    }

    fn before(&self, path: &Path, previous: Option<&[u8]>) -> Option<String> {
        let error = self.daily(previous?).err()?;
        Some(format!(
            "Could not make a backup of {}. Your change was saved. {error}",
            path.display()
        ))
    }
}

/// Shows a failed backup in the game, once per session.
pub(super) fn warn(session: &Session, warning: Option<String>) {
    struct Warned;
    let Some(warning) = warning else { return };
    if session.lua.app_data_ref::<Warned>().is_none() {
        session.lua.set_app_data(Warned);
        crate::attempts::notice(session, &format!("{warning}\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(n: usize) -> Vec<u8> {
        format!(r#"{{"version":1,"triggers":[{n}],"stopwatches":[{n}]}}"#).into_bytes()
    }

    fn names(backups: &Backups) -> Vec<String> {
        backups.list().unwrap().into_iter().map(|entry| entry.name).collect()
    }

    #[test]
    fn the_first_change_of_a_day_keeps_the_earlier_file_privately() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("rules.json");
        let mut file = Storage::open(&path).unwrap();
        let backups = Backups::rules(&path);
        // There is nothing to copy before the first save, or without a change.
        assert_eq!(backups.save(&mut file, &rules(1)).unwrap(), None);
        assert_eq!(backups.save(&mut file, &rules(1)).unwrap(), None);
        assert!(!dir.path().join(FOLDER).exists());
        for n in 2..5 {
            assert_eq!(backups.save(&mut file, &rules(n)).unwrap(), None);
        }
        let list = names(&backups);
        assert_eq!(list.len(), 1);
        assert_eq!(backups.read(&list[0]).unwrap(), rules(1));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&dir.path().join(FOLDER)), 0o700);
            assert_eq!(mode(&dir.path().join(FOLDER).join(&list[0])), 0o600);
        }
        // Another day.
        let folder = dir.path().join(FOLDER);
        fs::rename(
            folder.join(&list[0]),
            folder.join("rules-rules-2020-01-02-030405006.json"),
        )
        .unwrap();
        backups.save(&mut file, &rules(5)).unwrap();
        assert_eq!(names(&backups).len(), 2);
        assert_eq!(backups.list().unwrap()[1].at, "2020-01-02 03:04");
    }

    #[test]
    fn equal_copies_are_not_made_again() {
        let dir = tempfile::tempdir().unwrap();
        let backups = Backups::packages(dir.path());
        backups.keep(&rules(1), None).unwrap();
        backups.keep(&rules(2), None).unwrap();
        backups.keep(&rules(1), None).unwrap();
        backups
            .keep(br#"{"version":1,"triggers":[1],"stopwatches":[9]}"#, None)
            .unwrap();
        assert_eq!(names(&backups).len(), 2);
    }

    #[test]
    fn only_the_oldest_copies_of_the_same_file_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let backups = Backups::rules(&dir.path().join("a.json"));
        let folder = dir.path().join(FOLDER);
        fs::create_dir(&folder).unwrap();
        let other = [
            "rules-a.damaged-2020-01-01.json",
            "rules-a-2020-01-01-000000000.json.bak",
            "rules-a-2020-01-01-00000000x.json",
            "rules-a-2020-01-01.json",
            "rules-b-2020-01-01-000000000.json",
            "rules-a-b-2020-01-01-000000000.json",
            "package-list-2020-01-01-000000000.json",
        ];
        for name in other {
            fs::write(folder.join(name), "mine").unwrap();
        }
        fs::create_dir(folder.join("rules-a-2020-01-01-000000001.json")).unwrap();
        for day in 1..=KEEP + 2 {
            fs::write(
                folder.join(format!("rules-a-2020-02-{day:02}-000000000.json")),
                rules(day),
            )
            .unwrap();
        }
        backups
            .keep(&rules(99), Some("rules-a-2020-02-01-000000000.json"))
            .unwrap();
        let left = names(&backups);
        assert_eq!(left.len(), KEEP + 1);
        assert_eq!(backups.read(&left[0]).unwrap(), rules(99));
        assert_eq!(left[KEEP], "rules-a-2020-02-01-000000000.json");
        assert_eq!(left[KEEP - 1], "rules-a-2020-02-04-000000000.json");
        for name in other {
            assert_eq!(fs::read_to_string(folder.join(name)).unwrap(), "mine");
        }
        assert!(folder.join("rules-a-2020-01-01-000000001.json").is_dir());
    }

    #[test]
    fn only_a_listed_name_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let backups = Backups::rules(&dir.path().join("a.json"));
        fs::write(dir.path().join("secret.json"), "secret").unwrap();
        backups.keep(&rules(1), None).unwrap();
        fs::write(dir.path().join(FOLDER).join("note.json"), "note").unwrap();
        for name in ["../secret.json", "note.json", "", "rules-a-2020-01-01-000000000.json"] {
            assert!(backups.read(name).is_err(), "{name}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn links_are_refused_and_a_failed_copy_only_warns() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        let backups = Backups::rules(&path);
        let mut file = Storage::open(&path).unwrap();
        backups.save(&mut file, &rules(1)).unwrap();
        let folder = dir.path().join(FOLDER);
        symlink(elsewhere.path(), &folder).unwrap();
        assert!(backups.list().is_err());
        let warning = backups.save(&mut file, &rules(2)).unwrap().unwrap();
        assert!(warning.contains("Could not make a backup") && warning.contains("a.json"));
        assert_eq!(fs::read(&path).unwrap(), rules(2));
        assert_eq!(fs::read_dir(elsewhere.path()).unwrap().count(), 0);

        fs::remove_file(&folder).unwrap();
        fs::create_dir(&folder).unwrap();
        fs::write(elsewhere.path().join("x"), "x").unwrap();
        let name = "rules-a-2020-01-01-000000000.json";
        symlink(elsewhere.path().join("x"), folder.join(name)).unwrap();
        assert!(names(&backups).is_empty());
        assert!(backups.read(name).is_err());
    }
}
