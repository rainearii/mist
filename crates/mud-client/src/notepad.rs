//! Plain text notes kept with one saved game. Neither scripts nor the game can read them.
use crate::storage::Storage;
use mud_client::Session;
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
};

pub const LIMIT: usize = 1024 * 1024;

struct Notes {
    file: Storage,
    text: String,
}

/// Identifies the text a page last saw, so a second window cannot overwrite newer notes.
fn version(text: &str) -> String {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

pub fn register(session: &Session, home: &Path) -> crate::Result<()> {
    let read = |bytes: &[u8]| {
        if bytes.len() > LIMIT {
            return Err("it is larger than 1 MiB".into());
        }
        Ok(std::str::from_utf8(bytes)?.to_owned())
    };
    let path = home.join("notes.txt");
    let Some((file, text)) = crate::damaged::settings(session, &path, "notes", read) else {
        return Ok(());
    };
    let text = text.unwrap_or_default();
    session.lua.set_app_data(RefCell::new(Notes { file, text }));
    Ok(())
}

/// Without `text` this reads the notes.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    #[serde(default)]
    seen: String,
    text: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct Reply {
    version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
}

impl Request {
    pub fn run(self, session: &Session) -> Result<Reply, &'static str> {
        let state = session
            .lua
            .app_data_ref::<RefCell<Notes>>()
            .ok_or("Notes unavailable. Check notes.txt in this game's profile folder.")?;
        let mut notes = state.borrow_mut();
        let Some(text) = self.text else {
            return Ok(Reply {
                version: version(&notes.text),
                text: Some(notes.text.clone()),
            });
        };
        if text.len() > LIMIT {
            return Err("Notes are limited to 1 MiB. Shorten them to save.");
        }
        if self.seen != version(&notes.text) {
            return Err("Notes changed in another window. Copy your text, then reopen the notepad.");
        }
        if text != notes.text {
            notes
                .file
                .save(text.as_bytes())
                .map_err(|_| "Could not save. Copy your text and check notes.txt in this game's profile folder.")?;
            notes.text = text;
        }
        Ok(Reply {
            version: version(&notes.text),
            text: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(session: &Session, seen: &str, text: Option<&str>) -> Result<Reply, &'static str> {
        Request {
            seen: seen.into(),
            text: text.map(Into::into),
        }
        .run(session)
    }

    #[test]
    fn notes_survive_a_restart_and_refuse_stale_saves() {
        let home = tempfile::tempdir().unwrap();
        let open = || {
            let s = Session::new("Test", home.path()).unwrap();
            register(&s, home.path()).unwrap();
            s
        };
        let s = open();
        let empty = ask(&s, "", None).unwrap();
        assert_eq!(empty.text.as_deref(), Some(""));
        assert!(!home.path().join("notes.txt").exists());
        let first = ask(&s, &empty.version, Some("Gate code:\n4 2 é")).unwrap();
        // A second window still holds the empty notes.
        assert!(ask(&s, &empty.version, Some("lost"))
            .unwrap_err()
            .contains("another window"));
        let large = "x".repeat(LIMIT + 1);
        assert!(ask(&s, &first.version, Some(&large)).unwrap_err().contains("1 MiB"));
        assert_eq!(
            std::fs::read_to_string(home.path().join("notes.txt")).unwrap(),
            "Gate code:\n4 2 é"
        );
        drop(s);
        let again = ask(&open(), "", None).unwrap();
        assert_eq!(again.text.as_deref(), Some("Gate code:\n4 2 é"));
        assert_eq!(again.version, first.version);
    }

    #[test]
    fn a_file_edited_elsewhere_is_kept() {
        let home = tempfile::tempdir().unwrap();
        let s = Session::new("Test", home.path()).unwrap();
        let path = home.path().join("notes.txt");
        std::fs::write(&path, "one").unwrap();
        register(&s, home.path()).unwrap();
        let seen = ask(&s, "", None).unwrap().version;
        std::fs::write(&path, "edited outside").unwrap();
        assert!(ask(&s, &seen, Some("two")).unwrap_err().contains("Could not save"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "edited outside");
        std::fs::write(&path, [0xff]).unwrap();
        register(&s, home.path()).unwrap();
        let copy = format!("notes.damaged-{}.txt", crate::backups::today());
        assert_eq!(std::fs::read(home.path().join(copy)).unwrap(), [0xff]);
    }
}
