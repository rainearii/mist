//! Notes kept with one saved game, one file each. Neither scripts nor the game can read them here.
//! The first is notes.txt, from when there was only one. The others are in the folder notes.
use crate::{storage::Storage, texts};
use mud_client::{game_texts::FIRST as FIRST_OF_GAME, Session};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};

pub const LIMIT: usize = 1024 * 1024;
const MOST: usize = 100;
const FIRST: &str = "notes.txt";
const FOLDER: &str = "notes";

#[derive(Clone, Serialize, Deserialize)]
struct Label {
    /// The file, seen from the profile folder.
    id: String,
    name: String,
}

struct Note {
    label: Label,
    /// None while the file cannot be used.
    file: Option<Storage>,
    text: String,
    /// Which page saved it last, and the number of that save.
    by: Option<(String, u64)>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    version: u32,
    notes: Vec<Label>,
}

struct Notes {
    home: PathBuf,
    list: Option<Storage>,
    notes: Vec<Note>,
    /// Until the game closes, with the place of each.
    deleted: Vec<(usize, Note)>,
}

const UNAVAILABLE: &str = "Notes unavailable. Check notes.txt and the folder notes in this game's profile folder.";
const NOT_SAVED: &str = "Could not save. Copy your text and check the notes in this game's profile folder.";
const NOT_CHANGED: &str = "Could not change the list of notes. Check the folder notes in this game's profile folder.";
const NOT_FOUND: &str = "This note was closed in another window.";

/// Identifies the text a page last saw, so a second window cannot overwrite newer notes.
fn version(text: &str) -> String {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// The name of a tab on one line, or None if there is none or it is too long.
pub fn clean(name: &str) -> Option<String> {
    let name: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let name = name.trim();
    (!name.is_empty() && name.chars().count() <= 60).then(|| name.to_owned())
}

/// Whether the list may name this file. It must never lead out of the folder.
fn allowed(id: &str) -> bool {
    id == FIRST
        || id
            .strip_prefix("notes/")
            .and_then(|file| file.strip_suffix(".md"))
            .is_some_and(|name| {
                // A copy of a note that could not be read stays aside.
                !name.contains(".damaged-")
                    && !name.is_empty()
                    && !name.starts_with('.')
                    && !name.contains(['/', '\\', ':'])
                    && clean(name).is_some()
            })
}

fn text(bytes: &[u8]) -> crate::Result<String> {
    if bytes.len() > LIMIT {
        return Err("it is larger than 1 MiB".into());
    }
    Ok(std::str::from_utf8(bytes)?.to_owned())
}

pub fn register(session: &Session, home: &Path) -> crate::Result<()> {
    let folder = home.join(FOLDER);
    let read = |bytes: &[u8]| {
        let list: List = serde_json::from_slice(bytes)?;
        if list.version > 1 {
            return Err("unknown version".into());
        }
        Ok(list)
    };
    // A profile without more notes gets no folder.
    let (list, labels) = if folder.is_dir() {
        crate::damaged::settings(session, &folder.join("list.json"), "list of notes", read)
            .map_or((None, None), |(file, list)| (Some(file), list))
    } else {
        (None, None)
    };
    let listed = labels.is_some();
    let mut labels = labels.unwrap_or_default().notes;
    let mut seen = std::collections::HashSet::new();
    labels.retain(|label| allowed(&label.id) && seen.insert(label.id.clone()));
    // Files that the list does not know: an older M*st wrote one, or the player put it there.
    let first = home.join(FIRST);
    if !seen.contains(FIRST) && (!listed || first.exists()) {
        let label = Label {
            id: FIRST.into(),
            name: "Notes".into(),
        };
        labels.insert(0, label);
    }
    let mut found: Vec<String> = fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Some(format!("{FOLDER}/{}", entry.file_name().to_str()?)))
        .filter(|id| allowed(id) && !seen.contains(id))
        .collect();
    found.sort();
    labels.extend(found.into_iter().map(|id| Label {
        name: id[FOLDER.len() + 1..id.len() - 3].into(),
        id,
    }));
    labels.truncate(MOST);
    let notes = labels
        .into_iter()
        .filter(|label| label.id == FIRST || home.join(&label.id).exists())
        .map(|label| {
            let saved = crate::damaged::settings(session, &home.join(&label.id), "notes", text);
            let (file, text) = saved.map_or((None, None), |(file, text)| (Some(file), text));
            Note {
                label,
                file,
                text: text.unwrap_or_default(),
                by: None,
            }
        })
        .collect();
    session.lua.set_app_data(RefCell::new(Notes {
        home: home.to_owned(),
        list,
        notes,
        deleted: vec![],
    }));
    Ok(())
}

impl Notes {
    fn view(&self) -> Value {
        json!({
            "notes": self.notes.iter().map(|note| &note.label).collect::<Vec<_>>(),
            "deleted": self.deleted.last().map(|(_, note)| &note.label.name),
        })
    }

    fn at(&self, id: &str) -> Result<usize, String> {
        self.notes
            .iter()
            .position(|note| note.label.id == id)
            .ok_or_else(|| NOT_FOUND.into())
    }

    /// Writes the list down. The caller takes its change back if this fails.
    fn keep(&mut self) -> Result<(), String> {
        let list = List {
            version: 1,
            notes: self.notes.iter().map(|note| note.label.clone()).collect(),
        };
        let bytes = serde_json::to_vec_pretty(&list).map_err(|_| NOT_CHANGED)?;
        self.open_list()
            .and_then(|file| file.save(&bytes).ok())
            .ok_or_else(|| NOT_CHANGED.into())
    }

    fn open_list(&mut self) -> Option<&mut Storage> {
        let folder = self.home.join(FOLDER);
        // A folder that was there at the start without a usable list stays as it is.
        if self.list.is_none() && !folder.exists() {
            fs::create_dir(&folder).ok()?;
            self.list = Storage::open(&folder.join("list.json")).ok();
        }
        self.list.as_mut()
    }

    fn add(&mut self, name: &str, text: String) -> Result<String, String> {
        let name = clean(name).ok_or("A name has 1 to 60 characters.")?;
        if self.notes.len() == MOST {
            return Err("There is room for 100 notes. Delete one first.".into());
        }
        if text.len() > LIMIT {
            return Err("Notes are limited to 1 MiB.".into());
        }
        self.open_list().ok_or(NOT_CHANGED)?;
        let id = (1..)
            .map(|n| format!("{FOLDER}/{n}.md"))
            .find(|id| {
                !self.home.join(id).exists()
                    && !self.deleted.iter().any(|(_, note)| note.label.id == *id)
                    && self.at(id).is_err()
            })
            .unwrap_or_default();
        let mut file = Storage::open(&self.home.join(&id)).map_err(|_| NOT_SAVED)?;
        file.save(text.as_bytes()).map_err(|_| NOT_SAVED)?;
        self.notes.push(Note {
            label: Label { id: id.clone(), name },
            file: Some(file),
            text,
            by: None,
        });
        if let Err(why) = self.keep() {
            if let Some(mut file) = self.notes.pop().and_then(|note| note.file) {
                let _ = file.remove();
            }
            return Err(why);
        }
        Ok(id)
    }

    fn save(&mut self, id: &str, seen: &str, by: Option<(String, u64)>, text: String) -> Result<Value, String> {
        let at = self.at(id)?;
        if text.len() > LIMIT {
            return Err("Notes are limited to 1 MiB. Shorten them to save.".into());
        }
        let note = &mut self.notes[at];
        let file = note.file.as_mut().ok_or(UNAVAILABLE)?;
        // A page that closes sends its last words without waiting for the save before them.
        let next = matches!((&note.by, &by), (Some(last), Some(now)) if last.0 == now.0 && last.1 < now.1);
        if seen != version(&note.text) && !next {
            return Err("Notes changed in another window. Copy your text, then reopen the notepad.".into());
        }
        if text != note.text {
            file.save(text.as_bytes()).map_err(|_| NOT_SAVED)?;
            note.text = text;
        }
        note.by = by;
        Ok(json!({"version": version(&note.text)}))
    }

    fn delete(&mut self, id: &str) -> Result<(), String> {
        let at = self.at(id)?;
        self.open_list().ok_or(NOT_CHANGED)?;
        self.notes[at]
            .file
            .as_mut()
            .ok_or(UNAVAILABLE)?
            .remove()
            .map_err(|_| "Could not delete this note. Another program may have changed its file.")?;
        let note = self.notes.remove(at);
        self.deleted.push((at, note));
        if self.notes.is_empty() {
            self.add("Notes", String::new()).map(drop)
        } else {
            self.keep()
        }
    }

    /// Brings back the note that was deleted last.
    fn restore(&mut self) -> Result<String, String> {
        if self.notes.len() == MOST {
            return Err("There is room for 100 notes. Delete one first.".into());
        }
        let (at, mut note) = self.deleted.pop().ok_or("No note to bring back.")?;
        let saved = note
            .file
            .as_mut()
            .is_some_and(|file| file.save(note.text.as_bytes()).is_ok());
        if !saved {
            self.deleted.push((at, note));
            return Err(NOT_SAVED.into());
        }
        let id = note.label.id.clone();
        self.notes.insert(at.min(self.notes.len()), note);
        self.keep()?;
        Ok(id)
    }

    /// Changes only the list, or nothing.
    fn change(&mut self, change: impl FnOnce(&mut Vec<Note>)) -> Result<(), String> {
        let before: Vec<Label> = self.notes.iter().map(|note| note.label.clone()).collect();
        change(&mut self.notes);
        self.keep().inspect_err(|_| {
            self.notes
                .sort_by_key(|note| before.iter().position(|label| label.id == note.label.id));
            for (note, label) in self.notes.iter_mut().zip(before) {
                note.label = label;
            }
        })
    }
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
pub enum Request {
    List,
    Read {
        id: String,
    },
    Save {
        id: String,
        seen: String,
        /// The page that saves, and a number that grows with each of its saves.
        by: Option<(String, u64)>,
        text: String,
    },
    New {
        name: String,
        text: String,
    },
    Rename {
        id: String,
        name: String,
    },
    Move {
        id: String,
        to: usize,
    },
    Delete {
        id: String,
    },
    Restore,
    /// The rest is about a text that a script or the game opened.
    ReadText {
        text: u64,
    },
    SaveText {
        text: u64,
        content: String,
        /// For a text of the game: the one these words began with, whether to save over a newer
        /// one, and whether to do so without encryption.
        #[serde(default)]
        revision: u64,
        #[serde(default)]
        overwrite: bool,
        #[serde(default)]
        agree: bool,
        #[serde(default)]
        by: u64,
    },
    CloseText {
        text: u64,
    },
    /// The folder that the game sent last.
    Folder,
    /// Asks the game for a file or a folder.
    Get {
        path: String,
        line: Option<u64>,
        #[serde(default)]
        create: bool,
    },
    /// One of the things that the game offers for a text.
    Act {
        text: u64,
        action: String,
    },
    /// Whether the page has texts that are not saved.
    Unsaved {
        unsaved: bool,
        #[serde(default)]
        page: u64,
    },
}

impl Request {
    pub fn run(self, session: &Session) -> Result<Value, String> {
        // These run scripts, so the notes must not be borrowed.
        match self {
            Self::ReadText { text } => return texts::read(session, text),
            Self::SaveText {
                text,
                content,
                revision,
                overwrite,
                agree,
                by,
            } if text >= FIRST_OF_GAME => {
                return texts::save_to_game(session, text, content, revision, overwrite, agree, by)
            }
            Self::SaveText {
                text,
                content,
                revision,
                overwrite,
                by,
                ..
            } => return texts::save(session, text, content, revision, overwrite, by),
            Self::CloseText { text } => {
                texts::close(session, text);
                return Ok(Value::Null);
            }
            Self::Folder => return Ok(session.game_texts.borrow().folder()),
            Self::Get { path, line, create } => {
                return session.get_game_file(&path, line, create).map(|()| Value::Null)
            }
            Self::Unsaved { unsaved, page } => {
                return Ok(crate::window::unsaved(session, page, unsaved).into());
            }
            Self::Act { text, action } => return session.act_on_game_text(text, &action).map(|()| Value::Null),
            _ => {}
        }
        let state = session.lua.app_data_ref::<RefCell<Notes>>().ok_or(UNAVAILABLE)?;
        let mut notes = state.borrow_mut();
        let mut opened = None;
        match self {
            Self::Read { id } => {
                let note = &notes.notes[notes.at(&id)?];
                if note.file.is_none() {
                    return Err(UNAVAILABLE.into());
                }
                return Ok(json!({"version": version(&note.text), "text": note.text}));
            }
            Self::Save { id, seen, by, text } => return notes.save(&id, &seen, by, text),
            Self::New { name, text } => opened = Some(notes.add(&name, text)?),
            Self::Rename { id, name } => {
                let name = clean(&name).ok_or("A name has 1 to 60 characters.")?;
                let at = notes.at(&id)?;
                notes.change(|all| all[at].label.name = name)?;
            }
            Self::Move { id, to } => {
                let at = notes.at(&id)?;
                notes.change(|all| {
                    let note = all.remove(at);
                    all.insert(to.min(all.len()), note);
                })?;
            }
            Self::Delete { id } => notes.delete(&id)?,
            Self::Restore => opened = Some(notes.restore()?),
            _ => {}
        }
        let mut view = notes.view();
        view["opened"] = json!(opened);
        Ok(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(session: &Session, request: Value) -> Result<Value, String> {
        serde_json::from_value::<Request>(request).unwrap().run(session)
    }

    fn open(home: &Path) -> Session {
        let s = Session::new("Test", home).unwrap();
        register(&s, home).unwrap();
        s
    }

    fn names(s: &Session) -> Vec<String> {
        let list = ask(s, json!({"do":"list"})).unwrap();
        let names = list["notes"].as_array().unwrap().iter();
        names.map(|note| note["name"].as_str().unwrap().into()).collect()
    }

    fn add(s: &Session, name: &str, text: &str) -> String {
        let made = ask(s, json!({"do":"new","name":name,"text":text})).unwrap();
        made["opened"].as_str().unwrap().into()
    }

    fn read(s: &Session, id: &str) -> String {
        ask(s, json!({"do":"read","id":id})).unwrap()["text"]
            .as_str()
            .unwrap()
            .into()
    }

    #[test]
    fn notes_survive_a_restart_and_refuse_stale_saves() {
        let home = tempfile::tempdir().unwrap();
        let s = open(home.path());
        let empty = ask(&s, json!({"do":"read","id":FIRST})).unwrap();
        assert_eq!(empty["text"], "");
        assert_eq!(names(&s), ["Notes"]);
        assert_eq!(
            fs::read_dir(home.path()).unwrap().count(),
            0,
            "nothing is written by looking"
        );
        let save = |seen: &Value, text: &str| ask(&s, json!({"do":"save","id":FIRST,"seen":seen,"text":text}));
        let first = save(&empty["version"], "Gate code:\n4 2 é").unwrap();
        // A second window still holds the empty notes.
        assert!(save(&empty["version"], "lost").unwrap_err().contains("another window"));
        let large = "x".repeat(LIMIT + 1);
        assert!(save(&first["version"], &large).unwrap_err().contains("1 MiB"));
        assert_eq!(
            fs::read_to_string(home.path().join(FIRST)).unwrap(),
            "Gate code:\n4 2 é"
        );
        assert!(!home.path().join(FOLDER).exists());
        let again = ask(&open(home.path()), json!({"do":"read","id":FIRST})).unwrap();
        assert_eq!(again["text"], "Gate code:\n4 2 é");
        assert_eq!(again["version"], first["version"]);
    }

    #[test]
    fn a_file_edited_elsewhere_is_kept() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(FIRST);
        fs::write(&path, "one").unwrap();
        let s = open(home.path());
        let seen = ask(&s, json!({"do":"read","id":FIRST})).unwrap()["version"].clone();
        fs::write(&path, "edited outside").unwrap();
        let refused = ask(&s, json!({"do":"save","id":FIRST,"seen":seen,"text":"two"}));
        assert!(refused.unwrap_err().contains("Could not save"));
        assert!(ask(&s, json!({"do":"delete","id":FIRST})).is_err());
        assert_eq!(names(&s), ["Notes"]);
        assert_eq!(fs::read_to_string(&path).unwrap(), "edited outside");
        fs::write(&path, [0xff]).unwrap();
        open(home.path());
        let copy = format!("notes.damaged-{}.txt", crate::backups::today());
        assert_eq!(fs::read(home.path().join(copy)).unwrap(), [0xff]);
        // The copy of a note in the folder is no note of its own.
        fs::create_dir_all(home.path().join(FOLDER)).unwrap();
        fs::write(home.path().join("notes/Old.md"), [0xff]).unwrap();
        for _ in 0..3 {
            assert!(!names(&open(home.path())).iter().any(|name| name.contains("damaged")));
        }
        let copies = fs::read_dir(home.path().join(FOLDER)).unwrap().flatten();
        let names = copies.filter_map(|file| file.file_name().into_string().ok());
        let copies: Vec<_> = names.filter(|name| name.contains("damaged")).collect();
        assert_eq!(copies, [format!("Old.damaged-{}.md", crate::backups::today())]);
    }

    #[test]
    fn a_page_that_closes_saves_over_its_own_save_only() {
        let home = tempfile::tempdir().unwrap();
        let s = open(home.path());
        let seen = ask(&s, json!({"do":"read","id":FIRST})).unwrap()["version"].clone();
        let save = |by: Value, text: &str| ask(&s, json!({"do":"save","id":FIRST,"seen":seen,"by":by,"text":text}));
        save(json!(["a", 1]), "one").unwrap();
        save(json!(["a", 3]), "one two").unwrap();
        assert!(save(json!(["a", 2]), "late").is_err(), "an older save that comes late");
        assert!(save(json!(["b", 9]), "other").is_err(), "another window");
        assert!(save(Value::Null, "other").is_err());
        assert_eq!(read(&s, FIRST), "one two");
    }

    #[test]
    fn the_first_note_stays_first_and_the_tabs_survive_a_restart() {
        let home = tempfile::tempdir().unwrap();
        fs::write(home.path().join(FIRST), "old note").unwrap();
        let s = open(home.path());
        let lighthouse = add(&s, " Lighthouse\n", "# Mira");
        let shopping = add(&s, "Shopping", "");
        assert_eq!(names(&s), ["Notes", "Lighthouse", "Shopping"]);
        assert_eq!(read(&s, FIRST), "old note");
        ask(&s, json!({"do":"move","id":shopping,"to":0})).unwrap();
        ask(&s, json!({"do":"rename","id":lighthouse,"name":"Tower"})).unwrap();
        for name in ["", " ", &"x".repeat(61)] {
            assert!(ask(&s, json!({"do":"rename","id":lighthouse,"name":name})).is_err());
        }
        let s = open(home.path());
        assert_eq!(names(&s), ["Shopping", "Notes", "Tower"]);
        assert_eq!(read(&s, &lighthouse), "# Mira");
    }

    #[test]
    fn a_deleted_note_comes_back_until_the_game_closes() {
        let home = tempfile::tempdir().unwrap();
        fs::write(home.path().join(FIRST), "old note").unwrap();
        let s = open(home.path());
        let second = add(&s, "Second", "2");
        let gone = ask(&s, json!({"do":"delete","id":FIRST})).unwrap();
        assert_eq!(gone["deleted"], "Notes");
        assert!(!home.path().join(FIRST).exists());
        // The last one leaves an empty note behind, under a file name of its own.
        ask(&s, json!({"do":"delete","id":second})).unwrap();
        assert_eq!(names(&s), ["Notes"]);
        assert_eq!(ask(&s, json!({"do":"restore"})).unwrap()["opened"], second.as_str());
        assert_eq!(ask(&s, json!({"do":"restore"})).unwrap()["opened"], FIRST);
        assert!(ask(&s, json!({"do":"restore"})).is_err());
        assert_eq!((read(&s, FIRST), read(&s, &second)), ("old note".into(), "2".into()));
        ask(&s, json!({"do":"delete","id":FIRST})).unwrap();
        let s = open(home.path());
        assert_eq!(ask(&s, json!({"do":"list"})).unwrap()["deleted"], Value::Null);
        assert_eq!(names(&s), ["Second", "Notes"], "the empty one, not the deleted one");
        assert_ne!(ask(&s, json!({"do":"list"})).unwrap()["notes"][1]["id"], FIRST);
    }

    #[test]
    fn files_beside_the_list_become_tabs_and_a_bad_list_leads_nowhere_else() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join(FOLDER);
        fs::create_dir(&folder).unwrap();
        fs::write(home.path().join("secret.md"), "no").unwrap();
        fs::write(folder.join("Spells.md"), "fly").unwrap();
        fs::write(folder.join("picture.png"), "no").unwrap();
        let list = json!({"version":1,"notes":[{"id":"notes/../secret.md","name":"A"},{"id":"secret.md","name":"B"},
            {"id":"notes/gone.md","name":"C"},{"id":"notes/Spells.md","name":"Magic"},{"id":"notes/Spells.md","name":"Twice"}]});
        fs::write(folder.join("list.json"), list.to_string()).unwrap();
        let s = open(home.path());
        assert_eq!(names(&s), ["Magic"]);
        // A damaged list is set aside, and every note is still there.
        fs::write(folder.join("list.json"), "{").unwrap();
        let s = open(home.path());
        assert_eq!(names(&s), ["Notes", "Spells"]);
        assert_eq!(read(&s, "notes/Spells.md"), "fly");
        // One of a newer version is not written over.
        let newer = r#"{"version":2,"notes":[]}"#;
        fs::write(folder.join("list.json"), newer).unwrap();
        let s = open(home.path());
        assert_eq!(names(&s), ["Notes", "Spells"]);
        assert!(ask(&s, json!({"do":"move","id":FIRST,"to":1})).is_err());
        assert!(ask(&s, json!({"do":"new","name":"X","text":""})).is_err());
        assert_eq!(
            names(&s),
            ["Notes", "Spells"],
            "a change that was not saved is taken back"
        );
        assert_eq!(fs::read_to_string(folder.join("list.json")).unwrap(), newer);
        assert!(!folder.join("1.md").exists());
    }
}
