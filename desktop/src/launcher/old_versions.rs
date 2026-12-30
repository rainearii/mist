//! Removes releases that updates left behind. The starter is never replaced by an update, so this
//! belongs to the desktop program, and its setting is a file of its own: starters refuse an
//! `updates.json` with a field that they do not know.
use super::{
    updates::{self, Folder},
    Launcher, Result,
};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use tauri::State;

const FAILED: &str = "Could not change the M*st folder. Check that it is writable.";
const BUSY: &str = "An update is running. Try again when it is done.";
/// Turns the automatic removal off. It is on without this file.
const KEEP: &str = "keep-old-versions.txt";
/// The starter also removes folders with this beginning, so an interrupted removal is finished later.
const REMOVED: &str = ".staging-old-";
/// How many releases below the selected one stay, in case an update breaks something.
const KEPT: usize = 3;

#[derive(Debug, Deserialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    /// The connection manager has opened. Removes old versions unless the player turned that off.
    Start,
    Status,
    Remove,
    Enable,
    Disable,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct View {
    automatic: bool,
    count: usize,
    bytes: u64,
}

/// The programs of a release and their size. None if one is missing or the folder holds anything else.
fn programs(release: &Path) -> io::Result<Option<(Vec<PathBuf>, u64)>> {
    let (mut files, mut bytes) = (Vec::new(), 0);
    for entry in fs::read_dir(release)? {
        let entry = entry?;
        let name = entry.file_name();
        let known = ["mist-client", "mist-desktop"].map(updates::program);
        if !entry.file_type()?.is_file() || !(known.iter().any(|n| name == **n) || name == "WebView2Loader.dll") {
            return Ok(None);
        }
        bytes += entry.metadata()?.len();
        files.push(entry.path());
    }
    let complete = ["mist-client", "mist-desktop"]
        .iter()
        .all(|name| files.contains(&release.join(updates::program(name))));
    Ok(complete.then_some((files, bytes)))
}

struct Release {
    number: u64,
    path: PathBuf,
    files: Vec<PathBuf>,
    bytes: u64,
}

/// Complete releases below the selected one, newest first.
fn earlier(folder: &Folder, selected: u64) -> Result<Vec<Release>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder.root.join("versions"))
        .map_err(|_| FAILED)?
        .flatten()
    {
        let name = entry.file_name();
        let Some(number) = name.to_str().and_then(|name| name.parse::<u64>().ok()) else {
            continue;
        };
        if number == 0
            || name != *number.to_string()
            || number >= selected
            || !entry.file_type().is_ok_and(|kind| kind.is_dir())
        {
            continue;
        }
        if let Ok(Some((files, bytes))) = programs(&entry.path()) {
            let path = entry.path();
            found.push(Release {
                number,
                path,
                files,
                bytes,
            });
        }
    }
    found.sort_by_key(|release| std::cmp::Reverse(release.number));
    Ok(found)
}

/// All but the newest few, the one to go back to and the one this program runs from.
fn old(folder: &Folder) -> Result<Vec<Release>> {
    let state = folder.selection().ok_or(updates::INVALID)?;
    let keep = |n| Some(n) == state.previous || n == folder.running;
    let found = earlier(folder, state.current)?.into_iter().skip(KEPT);
    Ok(found.filter(|release| !keep(release.number)).collect())
}

/// Neither Windows nor Linux opens a program for writing while it runs.
fn in_use(files: &[PathBuf]) -> bool {
    files
        .iter()
        .any(|file| fs::OpenOptions::new().write(true).open(file).is_err())
}

/// Closing the file is not enough: a program that another thread starts at that moment has a copy of it.
struct Lock(fs::File);

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// The starter holds this lock while it selects a release.
fn lock(folder: &Folder) -> Result<Lock> {
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(folder.root.join(".update.lock"))
        .map_err(|_| FAILED)?;
    lock.try_lock().map_err(|err| match err {
        fs::TryLockError::WouldBlock => BUSY,
        fs::TryLockError::Error(_) => FAILED,
    })?;
    Ok(Lock(lock))
}

/// Releases that a game still uses stay, and so does everything that cannot be removed now.
fn remove(folder: &Folder) -> Result<()> {
    let _lock = lock(folder)?;
    for release in old(folder)? {
        if in_use(&release.files) {
            continue;
        }
        // Under a new name first, so that no half-removed release is ever left under its number.
        let aside = release.path.with_file_name(format!("{REMOVED}{}", release.number));
        if fs::rename(&release.path, &aside).is_ok() {
            let _ = fs::remove_dir_all(&aside);
        }
    }
    Ok(())
}

/// The starter forgets the way back once it has rolled back. Offers the next earlier release, so that
/// the player can go back again.
pub(super) fn offer_previous(folder: &Folder) -> Result<()> {
    let _lock = lock(folder)?;
    let mut state = folder.selection().ok_or(updates::INVALID)?;
    if state.previous.is_some() {
        return Ok(());
    }
    let Some(release) = earlier(folder, state.current)?.into_iter().next() else {
        return Ok(());
    };
    state.previous = Some(release.number);
    let mut file = tempfile::NamedTempFile::new_in(&folder.root).map_err(|_| FAILED)?;
    serde_json::to_writer(&mut file, &state).map_err(|_| FAILED)?;
    file.as_file().sync_all().map_err(|_| FAILED)?;
    file.persist(folder.root.join("active.json")).map_err(|_| FAILED)?;
    Ok(())
}

fn run(folder: &Folder, action: Action) -> Result<View> {
    let keep = folder.root.join(KEEP);
    match action {
        Action::Status => {}
        Action::Enable => match fs::remove_file(&keep) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(FAILED.into()),
            _ => {}
        },
        Action::Disable => fs::write(&keep, "").map_err(|_| FAILED)?,
        Action::Remove => remove(folder)?,
        Action::Start => {
            let _ = offer_previous(folder);
            // Only once the selected release has shown that it opens.
            let selected = folder.selection().is_some_and(|state| state.current == folder.running);
            if selected && !keep.exists() {
                let _ = remove(folder);
            }
        }
    }
    let old = old(folder)?;
    Ok(View {
        automatic: !keep.exists(),
        count: old.len(),
        bytes: old.iter().map(|release| release.bytes).sum(),
    })
}

/// Reads, changes or applies the setting. None outside portable mode.
#[tauri::command(async)]
pub fn old_versions(state: State<Launcher>, action: Action) -> Result<Option<View>> {
    updates::folder(&state).map(|folder| run(&folder, action)).transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Releases 1 to 7, with 7 selected and running and 6 to go back to.
    fn setup() -> (tempfile::TempDir, Folder) {
        let tmp = tempfile::tempdir().unwrap();
        for n in 1..=7 {
            release(&tmp, &n.to_string());
        }
        select(&tmp, r#"{"current":7,"previous":6,"highest":7}"#);
        let folder = Folder {
            running: 7,
            root: tmp.path().to_owned(),
            tool: tmp.path().join(updates::program("mist")),
        };
        (tmp, folder)
    }

    fn release(tmp: &tempfile::TempDir, name: &str) {
        let release = tmp.path().join("versions").join(name);
        fs::create_dir_all(&release).unwrap();
        for name in ["mist-client", "mist-desktop"] {
            fs::write(release.join(updates::program(name)), "12345").unwrap();
        }
    }

    fn select(tmp: &tempfile::TempDir, state: &str) {
        fs::write(tmp.path().join("active.json"), state).unwrap();
    }

    fn left(tmp: &tempfile::TempDir) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(tmp.path().join("versions"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn view(automatic: bool, count: usize, bytes: u64) -> View {
        View {
            automatic,
            count,
            bytes,
        }
    }

    #[test]
    fn the_start_keeps_the_selected_release_and_three_before() {
        let (tmp, folder) = setup();
        assert_eq!(run(&folder, Action::Status).unwrap(), view(true, 3, 30));
        assert_eq!(run(&folder, Action::Start).unwrap(), view(true, 0, 0));
        assert_eq!(left(&tmp), ["4", "5", "6", "7"]);
    }

    #[test]
    fn the_release_to_go_back_to_stays_even_if_it_is_older() {
        let (tmp, folder) = setup();
        select(&tmp, r#"{"current":7,"previous":2,"highest":7}"#);
        run(&folder, Action::Start).unwrap();
        assert_eq!(left(&tmp), ["2", "4", "5", "6", "7"]);
        assert_eq!(folder.selection().unwrap().previous, Some(2));
    }

    #[test]
    fn after_a_rollback_the_next_earlier_release_is_offered() {
        let (tmp, folder) = setup();
        let state = || {
            let state = folder.selection().unwrap();
            (state.current, state.previous, state.highest)
        };
        select(&tmp, r#"{"current":6,"previous":null,"highest":7}"#);
        // An incomplete one cannot be opened.
        fs::remove_file(tmp.path().join("versions/5").join(updates::program("mist-desktop"))).unwrap();
        run(&folder, Action::Status).unwrap();
        assert_eq!(state(), (6, None, 7));
        run(&folder, Action::Start).unwrap();
        assert_eq!(state(), (6, Some(4), 7));
        select(&tmp, r#"{"current":1,"previous":null,"highest":7}"#);
        offer_previous(&folder).unwrap();
        assert_eq!(state(), (1, None, 7));
    }

    #[test]
    fn the_setting_stops_the_start_but_not_the_button() {
        let (tmp, folder) = setup();
        assert_eq!(run(&folder, Action::Disable).unwrap(), view(false, 3, 30));
        assert_eq!(run(&folder, Action::Start).unwrap(), view(false, 3, 30));
        assert_eq!(run(&folder, Action::Remove).unwrap(), view(false, 0, 0));
        assert_eq!(left(&tmp), ["4", "5", "6", "7"]);
        for _ in 0..2 {
            assert!(run(&folder, Action::Enable).unwrap().automatic);
        }
    }

    #[test]
    fn an_update_that_has_not_opened_yet_removes_nothing_by_itself() {
        let (tmp, mut folder) = setup();
        folder.running = 2;
        run(&folder, Action::Start).unwrap();
        assert_eq!(left(&tmp).len(), 7);
        // The button may, but never the release that this program runs from.
        run(&folder, Action::Remove).unwrap();
        assert_eq!(left(&tmp), ["2", "4", "5", "6", "7"]);
    }

    #[test]
    fn a_copy_of_the_lock_does_not_keep_it() {
        let (_tmp, folder) = setup();
        let held = lock(&folder).unwrap();
        let _copy = held.0.try_clone().unwrap();
        assert!(lock(&folder).is_err());
        drop(held);
        assert!(lock(&folder).is_ok());
    }

    #[test]
    fn newer_and_unknown_folders_stay() {
        let (tmp, mut folder) = setup();
        let versions = tmp.path().join("versions");
        // After a rollback, the release that was left has a higher number.
        select(&tmp, r#"{"current":6,"previous":null,"highest":7}"#);
        folder.running = 6;
        fs::write(versions.join("1/notes.txt"), "mine").unwrap();
        fs::create_dir(versions.join("2/more")).unwrap();
        for name in ["01", "0", "old"] {
            release(&tmp, name);
        }
        assert_eq!(run(&folder, Action::Remove).unwrap(), view(true, 0, 0));
        assert_eq!(left(&tmp), ["0", "01", "1", "2", "3", "4", "5", "6", "7", "old"]);
        select(&tmp, "{}");
        assert!(run(&folder, Action::Remove).is_err());
        assert_eq!(left(&tmp).len(), 10);
    }

    #[test]
    fn nothing_is_removed_while_the_starter_selects_a_release() {
        let (tmp, folder) = setup();
        let lock = fs::File::create(tmp.path().join(".update.lock")).unwrap();
        lock.lock().unwrap();
        assert_eq!(run(&folder, Action::Remove).unwrap_err(), BUSY);
        assert_eq!(run(&folder, Action::Start).unwrap(), view(true, 3, 30));
        assert_eq!(left(&tmp).len(), 7);
        // Closing is not enough while another test starts a program, which holds a copy for a moment.
        lock.unlock().unwrap();
        run(&folder, Action::Remove).unwrap();
        assert_eq!(left(&tmp), ["4", "5", "6", "7"]);
    }

    #[test]
    fn a_release_with_an_open_game_stays_until_it_closes() {
        let (tmp, folder) = setup();
        let release = tmp.path().join("versions").join("2");
        let game = release.join(updates::program("mist-client"));
        // Any program that runs for a while will do. Another process copies it, see `write_program` in updates.rs.
        #[cfg(unix)]
        let (copied, args) = (
            std::process::Command::new("install")
                .args(["-m", "755", "/bin/sh"])
                .arg(&game)
                .status(),
            &["-c", "read line"][..],
        );
        #[cfg(windows)]
        let (copied, args) = (
            std::process::Command::new("cmd")
                .args(["/c", "copy", "/y", r"C:\Windows\System32\PING.EXE"])
                .arg(&game)
                .status(),
            &["-n", "60", "127.0.0.1"][..],
        );
        assert!(copied.unwrap().success());
        let mut running = std::process::Command::new(&game)
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let during = run(&folder, Action::Remove);
        let names = left(&tmp);
        assert!(running.try_wait().unwrap().is_none());
        running.kill().unwrap();
        running.wait().unwrap();
        assert_eq!(during.unwrap().count, 1);
        assert_eq!(names, ["2", "4", "5", "6", "7"]);
        assert!(game.is_file());
        run(&folder, Action::Remove).unwrap();
        assert_eq!(left(&tmp), ["4", "5", "6", "7"]);
    }
}
