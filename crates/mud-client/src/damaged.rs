//! Profile files that this version cannot read. A damaged file is copied beside
//! the original before a fresh one takes its place. A file from a newer Mist
//! is left alone, and the session does not save over it.
use crate::{edit_automation::EMPTY, storage::Storage, Result, Session};
use mud_lua::automation::Automation;
use std::path::{Path, PathBuf};

/// Whether the file is well formed but says things this version does not know.
/// Fields are added without a new version number, so the reader's error counts too.
pub(super) fn newer(bytes: &[u8], error: &str) -> bool {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return false;
    };
    value["version"].as_u64().is_some_and(|version| version > 1)
        || ["unknown field `", "unknown variant `", "did not match any variant"]
            .iter()
            .any(|text| error.contains(text))
}

/// Errors can quote the file, so keep them to one short line.
pub(super) fn reason(error: &str) -> String {
    error
        .split(|c: char| c.is_control() || c.is_whitespace())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(300)
        .collect()
}

/// Copies the damaged file to a new name, then writes `fresh` in its place.
/// Without a copy the original is not touched.
pub(super) fn replace(file: &mut Storage, fresh: &[u8]) -> Result<PathBuf> {
    let copy = file.copy_aside(&format!("damaged-{}", crate::backups::today()))?;
    file.save(fresh)?;
    Ok(copy)
}

/// Reads a settings file as a game starts. None if this session must not write
/// it. A file that cannot be used is reported, and the game starts with defaults.
pub(super) fn settings<T>(
    session: &Session,
    path: &Path,
    what: &str,
    read: impl FnOnce(&[u8]) -> Result<T>,
) -> Option<(Storage, Option<T>)> {
    let tell = |error: &str, outcome: &str| {
        crate::attempts::notice(
            session,
            &format!(
                "M*st cannot read your {what}. This game started without them.\nFile: {}\nReason: {}\n{outcome}\n",
                path.display(),
                reason(error)
            ),
        );
    };
    let kept = "The file is left as it is, and changes to them are not saved in this session.";
    let mut file = match Storage::open(path) {
        Ok(file) => file,
        Err(error) => {
            tell(&error.to_string(), kept);
            return None;
        }
    };
    let Some(bytes) = file.contents() else {
        return Some((file, None));
    };
    let error = match read(bytes) {
        Ok(value) => return Some((file, Some(value))),
        Err(error) => error.to_string(),
    };
    if newer(bytes, &error) {
        tell(&error, &format!("A newer M*st may have saved it. {kept}"));
        return None;
    }
    let aside = file
        .copy_aside(&format!("damaged-{}", crate::backups::today()))
        .and_then(|copy| file.remove().map(|()| copy));
    match aside {
        Ok(copy) => {
            tell(
                &error,
                &format!(
                    "Copy of the file: {}\nTo use it again, close the game, repair the copy and give it the old name.",
                    copy.display()
                ),
            );
            Some((file, None))
        }
        Err(e) => {
            tell(
                &error,
                &format!("It could not be set aside ({}). {kept}", reason(&e.to_string())),
            );
            None
        }
    }
}

/// Opens the rules file as a game starts. None if it must not be written.
pub(super) fn open_rules(session: &Session, path: &Path) -> Result<Option<Storage>> {
    let mut file = Storage::open(path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    let Some(bytes) = file.contents() else {
        return Ok(Some(file));
    };
    let lua = mud_lua::script_lua(false)?;
    let Err(error) = Automation::new().import_named(&lua, bytes) else {
        return Ok(Some(file));
    };
    let error = error.to_string();
    let shown = file.path().display().to_string();
    let state = "This game started without its triggers, aliases, timers, keys, buttons and scripts.";
    if newer(bytes, &error) {
        crate::attempts::notice(session, &format!(
            "Your rules file was saved by a newer M*st, or has settings this version does not know.\nFile: {shown}\nReason: {}\n{state} The file is not changed, and rule changes are not saved until you update M*st.\n",
            reason(&error)
        ));
        return Ok(None);
    }
    let result = replace(&mut file, EMPTY);
    let (outcome, file) = match result {
        Ok(copy) => (
            format!("Copy of the damaged file: {}\nTo use it again, close the game, repair the copy and give it the old name.", copy.display()),
            Some(file),
        ),
        Err(e) => (
            format!("The file could not be set aside ({}). It is left as it is, and rule changes are not saved in this session.", reason(&e.to_string())),
            None,
        ),
    };
    crate::attempts::notice(
        session,
        &format!(
            "Your rules file is damaged.\nFile: {shown}\nReason: {}\n{state}\n{outcome}\n",
            reason(&error)
        ),
    );
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{prepare, script_io::peers::Relay, Startup};
    use std::fs;

    fn start(home: &Path) -> Startup {
        let args = ["example.invalid", "1234", "--web"].into_iter().map(Into::into);
        let mut options = crate::parse(args).unwrap().unwrap();
        options.home = home.to_owned();
        prepare(&options, &Relay::new(false), None).unwrap()
    }

    fn text(start: &Startup) -> String {
        let lines = "return table.concat(getLines(0, getLineCount()+1), ' ')";
        start.session.lua.load(lines).eval().unwrap()
    }

    fn copies(home: &Path) -> Vec<PathBuf> {
        let mut found: Vec<_> = fs::read_dir(home)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.to_str().unwrap().contains("mist-automation.damaged-"))
            .collect();
        found.sort();
        found
    }

    #[tokio::test]
    async fn a_damaged_rules_file_is_copied_before_the_profile_starts_without_it() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join(crate::edit_automation::FILE);
        let damaged: [&[u8]; 3] = [b"{\"version\":1,\"trig", b"", b"\0\0\0\0"];
        for (index, bytes) in damaged.into_iter().enumerate() {
            fs::write(&file, bytes).unwrap();
            let mut game = start(home.path());
            let shown = text(&game);
            assert!(shown.contains("Your rules file is damaged."), "{shown}");
            assert!(shown.contains("Copy of the damaged file:"), "{shown}");
            // Rules made now are saved over the fresh file, never over a copy.
            let rule = br#"{"version":1,"aliases":[{"name":"new","source":"","parent":null,"enabled":true,"data":"^n$"}],"triggers":[],"timers":[]}"#;
            game.storage.as_mut().unwrap().save(rule).unwrap();
            let found = copies(home.path());
            assert_eq!(found.len(), index + 1);
            let saved: Vec<_> = found.iter().map(|path| fs::read(path).unwrap()).collect();
            for bytes in &damaged[..=index] {
                assert!(saved.iter().any(|copy| copy == bytes));
            }
            // The next start is an ordinary one.
            let next = start(home.path());
            assert!(!text(&next).contains("damaged"));
            assert_eq!(fs::read(&file).unwrap(), rule);
        }
        // The same damage again needs no second copy.
        fs::write(&file, damaged[0]).unwrap();
        start(home.path());
        assert_eq!(copies(home.path()).len(), 3);
    }

    #[tokio::test]
    async fn a_rules_file_from_a_newer_version_is_left_alone() {
        for bytes in [
            r#"{"version":2,"rules":{}}"#,
            r#"{"version":1,"aliases":[],"triggers":[],"timers":[],"gestures":[1]}"#,
        ] {
            let home = tempfile::tempdir().unwrap();
            let file = home.path().join(crate::edit_automation::FILE);
            fs::write(&file, bytes).unwrap();
            let game = start(home.path());
            let shown = text(&game);
            assert!(shown.contains("saved by a newer M*st"), "{shown}");
            assert!(!shown.contains("damaged"), "{shown}");
            assert!(game.storage.is_none());
            assert_eq!(fs::read_to_string(&file).unwrap(), bytes);
            assert!(copies(home.path()).is_empty());
        }
    }

    #[tokio::test]
    async fn settings_that_cannot_be_read_are_set_aside_and_reported() {
        let files = [
            ("telnet-options.json", r#"{"GMCP":"#),
            ("display.json", "{"),
            ("action-palette.json", r#"{"pins":[""],"shortcuts":{}}"#),
            ("room-sources.json", "[]"),
            ("highlights.json", ""),
            ("notes.txt", "caf\u{e9}"),
        ];
        let home = tempfile::tempdir().unwrap();
        for (name, text) in files {
            // The notes are Latin-1.
            let bytes: Vec<u8> = text.chars().map(|c| c as u8).collect();
            fs::write(home.path().join(name), bytes).unwrap();
        }
        let shown = text(&start(home.path()));
        for (name, _) in files {
            let path = home.path().join(name);
            assert!(shown.contains(&format!("File: {}", path.display())), "{name}: {shown}");
            assert!(!path.exists(), "{name}");
            let (stem, extension) = name.split_once('.').unwrap();
            let copy = home
                .path()
                .join(format!("{stem}.damaged-{}.{extension}", crate::backups::today()));
            assert!(copy.exists(), "{name}");
        }
        assert!(!text(&start(home.path())).contains("cannot read"));
    }

    #[tokio::test]
    async fn settings_from_a_newer_version_are_left_alone() {
        let files = [
            ("telnet-options.json", r#"{"GMCP":true,"Future":true}"#),
            ("display.json", r#"{"future":1}"#),
            ("highlights.json", r#"{"future":1}"#),
        ];
        let home = tempfile::tempdir().unwrap();
        for (name, text) in files {
            fs::write(home.path().join(name), text).unwrap();
        }
        let shown = text(&start(home.path()));
        assert_eq!(shown.matches("A newer M*st may have saved it.").count(), 3, "{shown}");
        for (name, text) in files {
            assert_eq!(fs::read_to_string(home.path().join(name)).unwrap(), text);
        }
    }

    #[tokio::test]
    async fn a_damaged_rules_file_that_cannot_be_copied_is_never_saved_over() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join(crate::edit_automation::FILE);
        fs::write(&file, "{").unwrap();
        // Another client holds the lock that every write needs.
        let lock = fs::File::create(home.path().join(".mist-automation.json.lock")).unwrap();
        lock.lock().unwrap();
        let game = start(home.path());
        assert!(text(&game).contains("could not be set aside"), "{}", text(&game));
        assert!(game.storage.is_none());
        assert_eq!(fs::read_to_string(&file).unwrap(), "{");
        assert!(copies(home.path()).is_empty());
    }
}
