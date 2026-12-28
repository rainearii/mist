//! Saves the rules that scripts and commands changed. A save that fails is
//! tried again, so that a full disk for a moment does not lose later changes.
use crate::{attempts, backups, damaged, edit_automation, storage::Storage, Result, Session};
use std::io;
use std::time::{Duration, Instant};

const RETRY: Duration = Duration::from_secs(30);
/// Another client holds the lock only while it writes.
const BUSY: Duration = Duration::from_secs(1);
/// How often a running save is looked at.
pub(super) const SAVING: Duration = Duration::from_millis(20);

/// Saves of one file that failed without a good one since.
pub(super) struct Failing {
    next: Instant,
    told: bool,
}

/// The time until a running save is looked at, or a failed one is due again.
/// No other event may come first.
pub(super) fn wait(storage: &Option<Storage>) -> Option<Duration> {
    let file = storage.as_ref()?;
    if file.saving() {
        return Some(SAVING);
    }
    let failing = file.failing.as_ref()?;
    Some(failing.next.saturating_duration_since(Instant::now()))
}

/// Saves the changes since the last call, while the session goes on. After a
/// failure it waits before it tries again. With `now` it does neither: it tries
/// at once and returns when the rules are on the disk.
pub(super) fn checkpoint(session: &Session, storage: &mut Option<Storage>, now: bool) -> Result<()> {
    let Some(file) = storage else { return Ok(()) };
    if now {
        file.settle();
    }
    if let Some(done) = file.poll() {
        let result = ended(session, file, done.map_err(Into::into));
        if !now {
            // Changes made during that save are saved below.
            result?;
        }
    }
    if file.saving() {
        return Ok(());
    }
    if !now
        && file
            .failing
            .as_ref()
            .is_some_and(|failing| Instant::now() < failing.next)
    {
        return Ok(());
    }
    let mut state = session.profile.automation.borrow_mut();
    if !state.take_named_change() {
        // Nothing is left to save, so there is nothing to wake up for.
        file.failing = None;
        return Ok(());
    }
    // An unconfigured profile opts into persistence only on its first editor
    // save. If that one failed, it is still wanted.
    if file.contents().is_none()
        && file.failing.is_none()
        && session.lua.app_data_ref::<edit_automation::DefaultFile>().is_some()
    {
        return Ok(());
    }
    let bytes = state.export_named();
    drop(state);
    let started: Result<()> = match bytes {
        Ok(bytes) => write(session, file, &bytes).map_err(Into::into),
        Err(error) => Err(error.into()),
    };
    if let Err(error) = started {
        return ended(session, file, Err(error));
    }
    if now {
        file.settle();
    }
    match file.poll() {
        Some(done) => ended(session, file, done.map_err(Into::into)),
        None => Ok(()),
    }
}

/// Tells how a save ended and plans the next try after a failure.
fn ended(session: &Session, file: &mut Storage, result: Result<Option<String>>) -> Result<()> {
    let page = file.page.take();
    let error = match result {
        Ok(warning) => {
            backups::warn(session, warning);
            if file.failing.take().is_some_and(|failing| failing.told) {
                attempts::notice(session, "Your rule changes are saved again.\n");
            }
            if let Some(page) = page {
                page.saved();
            }
            return Ok(());
        }
        Err(error) => error,
    };
    session.profile.automation.borrow_mut().keep_named_change();
    let busy = error
        .downcast_ref::<io::Error>()
        .is_some_and(|e| e.kind() == io::ErrorKind::WouldBlock);
    let (first, told) = match &file.failing {
        Some(failing) => (false, failing.told),
        None => (true, false),
    };
    let wait = first && busy;
    let reason = damaged::reason(&error.to_string());
    if let Some(page) = page {
        page.not_saved(&reason);
    }
    if !told && !wait {
        attempts::notice(
            session,
            &format!(
                "Could not save your rule changes. They work in this session, and M*st keeps trying to save them.\nFile: {}\nReason: {reason}\n",
                file.path().display(),
            ),
        );
    }
    file.failing = Some(Failing {
        next: Instant::now() + if wait { BUSY } else { RETRY },
        told: told || !wait,
    });
    Err(error)
}

fn write(session: &Session, file: &mut Storage, bytes: &[u8]) -> io::Result<()> {
    if file.contents() != Some(bytes) && file.changed()? {
        // Two windows of one profile each hold a full set of rules. Neither
        // may replace what the other saved, and neither may lose its own.
        let shown = file.path().display().to_string();
        file.divert(&format!("other-window-{}", backups::today()))?;
        attempts::notice(
            session,
            &format!(
                "Another window or program changed your rules file, so this window now saves its rules in a file of its own.\nThis window: {}\nThe next start opens {shown}.\n",
                file.path().display()
            ),
        );
        return file.save_later(bytes, |_| Ok(None));
    }
    backups::Backups::rules(file.path()).save_later(file, bytes, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{Disk, DISK};
    use std::fs;

    const EMPTY: &str = r#"{"version":1,"triggers":[],"aliases":[],"timers":[]}"#;

    fn session(home: &std::path::Path) -> (Session, Option<Storage>) {
        let session = Session::new("Test", home).unwrap();
        let storage = Storage::open(&home.join(edit_automation::FILE)).unwrap();
        (session, Some(storage))
    }

    /// Like a loop of the session that goes on until the disk is done.
    fn save(session: &Session, storage: &mut Option<Storage>) {
        checkpoint(session, storage, false).unwrap();
        storage.as_mut().unwrap().settle();
        checkpoint(session, storage, false).unwrap();
    }

    fn disk(slow: u64, broken: bool) {
        let slow = Duration::from_millis(slow);
        DISK.set(Disk {
            slow,
            broken,
            ..Default::default()
        });
    }

    fn alias(session: &Session, name: &str) {
        let source = format!("permAlias('{name}','','^{name}$','')");
        session.lua.load(source).exec().unwrap();
    }

    fn text(session: &Session) -> String {
        let lines = "return table.concat(getLines(0, getLineCount()+1), ' ')";
        session.lua.load(lines).eval().unwrap()
    }

    fn names(file: &std::path::Path) -> Vec<String> {
        let data: serde_json::Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
        let list = data["aliases"].as_array().unwrap();
        list.iter().map(|a| a["name"].as_str().unwrap().to_owned()).collect()
    }

    #[test]
    fn a_failed_save_is_shown_and_tried_again() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(edit_automation::FILE);
        fs::write(&path, EMPTY).unwrap();
        let (session, mut storage) = session(home.path());
        // A folder in place of the lock file makes every write fail.
        let lock = home.path().join(format!(".{}.lock", edit_automation::FILE));
        fs::create_dir(&lock).unwrap();
        alias(&session, "one");
        assert!(checkpoint(&session, &mut storage, false).is_err());
        assert!(
            text(&session).contains("Could not save your rule changes."),
            "{}",
            text(&session)
        );
        // It wakes up by itself, says it once, and keeps the change.
        let due = wait(&storage).unwrap();
        assert!(due > Duration::ZERO && due <= RETRY, "{due:?}");
        assert!(checkpoint(&session, &mut storage, false).is_ok());
        assert!(checkpoint(&session, &mut storage, true).is_err());
        assert_eq!(text(&session).matches("Could not save").count(), 1);
        fs::remove_dir(&lock).unwrap();
        checkpoint(&session, &mut storage, true).unwrap();
        assert_eq!(names(&path), ["one"]);
        assert!(text(&session).contains("saved again"));
        assert!(wait(&storage).is_none());
        alias(&session, "two");
        save(&session, &mut storage);
        assert_eq!(names(&path), ["one", "two"]);
    }

    #[test]
    fn a_file_busy_for_a_moment_is_not_reported() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(edit_automation::FILE);
        fs::write(&path, EMPTY).unwrap();
        let (session, mut storage) = session(home.path());
        let lock = fs::File::create(home.path().join(format!(".{}.lock", edit_automation::FILE))).unwrap();
        lock.lock().unwrap();
        alias(&session, "one");
        assert!(checkpoint(&session, &mut storage, false).is_err());
        assert!(!text(&session).contains("Could not save"));
        drop(lock);
        checkpoint(&session, &mut storage, true).unwrap();
        assert_eq!(names(&path), ["one"]);
        assert!(!text(&session).contains("saved again"));
    }

    #[test]
    fn two_windows_of_a_profile_both_keep_their_rules() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(edit_automation::FILE);
        fs::write(&path, EMPTY).unwrap();
        let (first, mut first_file) = session(home.path());
        let (second, mut second_file) = session(home.path());
        alias(&first, "one");
        save(&first, &mut first_file);
        alias(&second, "two");
        save(&second, &mut second_file);
        assert!(text(&second).contains("Another window or program changed your rules file"));
        alias(&second, "three");
        save(&second, &mut second_file);
        assert_eq!(names(&path), ["one"]);
        let own = second_file.unwrap().path().to_owned();
        assert_ne!(own, path);
        assert_eq!(names(&own), ["two", "three"]);
    }

    #[test]
    fn a_slow_disk_does_not_hold_up_the_session() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(edit_automation::FILE);
        fs::write(&path, EMPTY).unwrap();
        let (session, mut storage) = session(home.path());
        disk(1500, false);
        alias(&session, "one");
        let begin = Instant::now();
        checkpoint(&session, &mut storage, false).unwrap();
        alias(&session, "two");
        checkpoint(&session, &mut storage, false).unwrap();
        assert!(begin.elapsed() < Duration::from_millis(1200), "{:?}", begin.elapsed());
        assert_eq!(wait(&storage), Some(SAVING));
        assert!(names(&path).is_empty(), "nothing is in place before the disk has it");
        // The end of the session waits, also for what came later.
        checkpoint(&session, &mut storage, true).unwrap();
        disk(0, false);
        assert_eq!(names(&path), ["one", "two"]);
        assert!(wait(&storage).is_none());
    }

    #[test]
    fn a_save_that_fails_late_is_told_and_tried_again() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(edit_automation::FILE);
        fs::write(&path, EMPTY).unwrap();
        let (session, mut storage) = session(home.path());
        disk(300, true);
        alias(&session, "one");
        checkpoint(&session, &mut storage, false).unwrap();
        storage.as_mut().unwrap().settle();
        assert!(checkpoint(&session, &mut storage, false).is_err());
        assert!(text(&session).contains("Could not save your rule changes."));
        assert_eq!(fs::read_to_string(&path).unwrap(), EMPTY);
        disk(0, false);
        checkpoint(&session, &mut storage, true).unwrap();
        assert_eq!(names(&path), ["one"]);
        assert!(text(&session).contains("saved again"));
        assert!(!text(&session).contains("Another window"));
    }

    #[test]
    fn a_change_by_another_program_during_a_save_is_not_overwritten() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(edit_automation::FILE);
        fs::write(&path, EMPTY).unwrap();
        let (session, mut storage) = session(home.path());
        disk(300, false);
        alias(&session, "one");
        checkpoint(&session, &mut storage, false).unwrap();
        disk(0, false);
        let theirs = EMPTY.replace(r#""aliases":[]"#, r#""aliases": []"#);
        fs::write(&path, &theirs).unwrap();
        storage.as_mut().unwrap().settle();
        assert!(checkpoint(&session, &mut storage, false).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), theirs);
        checkpoint(&session, &mut storage, true).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), theirs);
        assert_eq!(names(storage.unwrap().path()), ["one"]);
    }

    #[tokio::test]
    async fn the_page_hears_that_rules_are_saved_only_once_they_are() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(edit_automation::FILE);
        fs::write(&path, EMPTY).unwrap();
        let (mut session, mut storage) = session(home.path());
        session.connect("localhost", 23);
        for broken in [false, true] {
            alias(&session, if broken { "two" } else { "one" });
            let (tx, mut rx) = tokio::sync::oneshot::channel();
            let request =
                |value: serde_json::Value| -> edit_automation::Request { serde_json::from_value(value).unwrap() };
            let (ask, answer) = tokio::sync::oneshot::channel();
            request(serde_json::json!({"generation": 1})).dispatch(&session, 1, storage.as_mut(), ask);
            let view = serde_json::to_value(answer.await.unwrap().unwrap()).unwrap();
            disk(1500, broken);
            let edit =
                request(serde_json::json!({"generation": 1, "revision": view["revision"], "data": view["data"]}));
            assert!(edit.saves());
            let begin = Instant::now();
            edit.dispatch(&session, 1, storage.as_mut(), tx);
            assert!(begin.elapsed() < Duration::from_millis(1200), "{:?}", begin.elapsed());
            assert!(rx.try_recv().is_err(), "answered too early");
            storage.as_mut().unwrap().settle();
            assert_eq!(checkpoint(&session, &mut storage, false).is_err(), broken);
            disk(0, false);
            let view = serde_json::to_value(rx.await.unwrap().unwrap()).unwrap();
            assert_eq!(view["warning"].is_string(), broken, "{}", view["warning"]);
        }
        checkpoint(&session, &mut storage, true).unwrap();
        assert_eq!(names(&path), ["one", "two"]);
    }

    #[test]
    fn a_change_made_during_a_save_is_saved_without_another_event() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(edit_automation::FILE);
        fs::write(&path, EMPTY).unwrap();
        let (session, mut storage) = session(home.path());
        disk(100, false);
        alias(&session, "one");
        checkpoint(&session, &mut storage, false).unwrap();
        assert_eq!(wait(&storage), Some(SAVING));
        alias(&session, "two");
        // Like the loop of the session: it goes on only while something is due.
        let mut turns = 0;
        while let Some(due) = wait(&storage) {
            std::thread::sleep(due);
            checkpoint(&session, &mut storage, false).unwrap();
            turns += 1;
            assert!(turns < 500);
        }
        disk(0, false);
        assert_eq!(names(&path), ["one", "two"]);
    }

    #[test]
    fn a_window_that_moves_to_its_own_file_says_so_even_if_the_first_save_fails() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(edit_automation::FILE);
        fs::write(&path, EMPTY).unwrap();
        // The name that the second window will take.
        let other = tempfile::tempdir().unwrap();
        fs::write(other.path().join(edit_automation::FILE), EMPTY).unwrap();
        let (_, mut probe) = session(other.path());
        let probe = probe.as_mut().unwrap();
        probe.divert(&format!("other-window-{}", backups::today())).unwrap();
        let own = probe.path().file_name().unwrap().to_str().unwrap().to_owned();
        let (first, mut first_file) = session(home.path());
        let (second, mut second_file) = session(home.path());
        alias(&first, "one");
        save(&first, &mut first_file);
        let lock = home.path().join(format!(".{own}.lock"));
        fs::create_dir(&lock).unwrap();
        alias(&second, "two");
        assert!(checkpoint(&second, &mut second_file, false).is_err());
        fs::remove_dir(&lock).unwrap();
        checkpoint(&second, &mut second_file, true).unwrap();
        assert_eq!(names(&path), ["one"]);
        assert_eq!(names(&home.path().join(own)), ["two"]);
        let notice = "Another window or program changed your rules file";
        assert_eq!(text(&second).matches(notice).count(), 1);
    }
}
