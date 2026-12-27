//! The map the game offers. It is a question like the one about a package, and
//! shares its rules about addresses, proxies and early answers. The map the
//! player has stays as it is until a complete, readable file is here.
#[cfg(target_os = "emscripten")]
use super::reqwest;
use super::{game, public, shared, Offers, ASK_WINDOW, MAX_ASKS, MAX_ENTRIES, MAX_REFUSALS, SETTLE};
use crate::{attempts::notice, map_games, storage::Storage, Session};
use mud_core::map::file;
use mud_lua::mapper::offered;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{HashSet, VecDeque},
    io,
    path::Path,
    time::Instant,
};
use tokio::sync::oneshot;

/// The XML importer's own limit.
#[cfg(not(target_os = "emscripten"))]
const MAX_MAP: usize = 32 << 20;
const MAX_BACKUPS: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Answer {
    Download,
    Later,
    Never,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Book {
    version: u32,
    games: Vec<Entry>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    game: String,
    /// The player does not want to be asked.
    never: bool,
    /// The address of the last map they took. Only another one is news.
    loaded: Option<String>,
}

impl Book {
    fn open(dir: &Path) -> io::Result<(Storage, Self)> {
        let file = Storage::open(&dir.join("maps.json"))?;
        let book = match file.contents() {
            None => Self {
                version: 1,
                games: vec![],
            },
            Some(bytes) => serde_json::from_slice(bytes)?,
        };
        if book.version != 1 {
            return Err(io::Error::other("unknown version of the map choices"));
        }
        Ok((file, book))
    }

    fn change(dir: &Path, game: &str, change: impl FnOnce(&mut Entry)) -> io::Result<()> {
        let (mut file, mut book) = Self::open(dir)?;
        let mut entry = match book.games.iter().position(|e| e.game == game) {
            Some(at) => book.games.remove(at),
            None => Entry {
                game: game.into(),
                ..Default::default()
            },
        };
        if book.games.len() >= MAX_ENTRIES {
            let old = book.games.iter().position(|e| !e.never);
            book.games
                .remove(old.ok_or_else(|| io::Error::other("too many remembered games"))?);
        }
        change(&mut entry);
        book.games.push(entry);
        file.save(&serde_json::to_vec_pretty(&book)?)
    }
}

/// What the game last announced on this connection.
#[derive(Clone, PartialEq)]
struct Known {
    game: String,
    url: reqwest::Url,
}

impl Known {
    fn site(&self) -> String {
        self.url.origin().ascii_serialization()
    }

    fn secure(&self) -> bool {
        self.url.scheme() == "https"
    }
}

struct Question {
    id: u64,
    from: Known,
    /// Rooms in the player's own map, as the question says.
    rooms: usize,
    /// Already downloaded, if the player got a map of their own meanwhile.
    bytes: Option<Vec<u8>>,
    shown: Option<Instant>,
    printed: bool,
}

pub(super) struct Work {
    question: Question,
    download: Option<oneshot::Receiver<Result<Vec<u8>, String>>>,
}

#[derive(Default)]
pub(super) struct Maps {
    known: Option<Known>,
    asking: Option<Question>,
    pub(super) work: Option<Work>,
    /// Games answered with "not this time", or whose map failed, in this run.
    declined: HashSet<String>,
    asked: VecDeque<Instant>,
    refusals: usize,
}

impl Maps {
    /// A new connection starts without the last one's map.
    pub(super) fn connected(&mut self) {
        self.known = None;
        self.asking = None;
        self.work = None;
    }

    pub(super) fn drop_question(&mut self) {
        self.asking = None;
    }

    pub(super) fn hide(&mut self) {
        if let Some(asking) = &mut self.asking {
            asking.shown = None;
        }
    }

    #[cfg(test)]
    pub(super) fn settle(&mut self) {
        if let Some(asking) = &mut self.asking {
            asking.shown = asking.shown.and_then(|t| t.checked_sub(SETTLE));
        }
    }

    fn refuse(&mut self, session: &Session, reason: &str) {
        if self.refusals < MAX_REFUSALS {
            self.refusals += 1;
            notice(session, &format!("The game offered a map, but {reason}\n"));
        }
    }
}

fn rooms(session: &Session) -> usize {
    session.profile.map.borrow().rooms.room_count()
}

/// Moves the question or the download on. Scripts hear of a new map last, when
/// nothing here is borrowed any more.
pub(super) fn tick(session: &Session) {
    let Some(offers) = shared(session) else { return };
    let loaded = offers.borrow_mut().finish_map(session);
    offers.borrow_mut().show_map(session);
    if loaded {
        session.map_downloaded();
    }
}

/// For the page. Nothing while the game hides input.
pub fn snapshot(session: &Session) -> Value {
    if session.remote_echo || !session.profile.automation.borrow().connected {
        return Value::Null;
    }
    let Some(offers) = shared(session) else {
        return Value::Null;
    };
    let offers = offers.borrow();
    let Some(asking) = offers.maps.asking.as_ref().filter(|a| a.shown.is_some()) else {
        return Value::Null;
    };
    json!({"id":asking.id, "site":asking.from.site(), "secure":asking.from.secure(), "direct":offers.proxied,
        "rooms":asking.rooms, "remember":offers.dir.is_some()})
}

/// Where the map's own menu can download from, unless a script hid the action.
pub fn available(session: &Session) -> Option<String> {
    if session.remote_echo
        || !session.profile.automation.borrow().connected
        || session.profile.map.borrow().menu.hidden.contains("downloadMap")
    {
        return None;
    }
    shared(session)?.borrow().maps.known.as_ref().map(Known::site)
}

/// The player chose "Download map from the game". They still see where it comes
/// from and what it replaces before anything is downloaded.
pub fn open(session: &Session) {
    if available(session).is_some() {
        question(session);
    }
}

fn question(session: &Session) {
    let Some(offers) = shared(session) else { return };
    let mut offers = offers.borrow_mut();
    let Some(known) = offers.maps.known.clone() else { return };
    if offers.maps.work.is_some() {
        notice(session, "The map is being downloaded.\n");
    } else if offers.maps.asking.is_none() {
        offers.ask_map(session, known, None);
    }
}

/// The page's answer. An old or too early one does nothing.
pub fn respond(session: &Session, id: u64, answer: Answer) {
    let Some(offers) = shared(session).filter(|_| !session.remote_echo) else {
        return;
    };
    let mut offers = offers.borrow_mut();
    let asking = offers.maps.asking.as_ref();
    if asking.is_some_and(|a| a.id == id && a.shown.is_some_and(|t| t.elapsed() >= SETTLE)) {
        offers.answer_map(session, answer);
    }
}

/// Answers typed in the terminal client. False sends the line to the game.
pub(super) fn typed(session: &Session, line: &str) -> bool {
    let answer = match line.trim() {
        "/map download" => Answer::Download,
        "/map later" => Answer::Later,
        "/map never" => Answer::Never,
        _ => return false,
    };
    let Some(offers) = shared(session).filter(|_| !session.remote_echo) else {
        return false;
    };
    // Until this game has offered a map, the line may be its own command.
    if offers.borrow().maps.known.is_none() {
        return false;
    }
    let shown = offers.borrow().maps.asking.as_ref().map(|a| a.shown);
    match shown {
        None if answer == Answer::Download => question(session),
        None => notice(session, "No question about a map is waiting for an answer.\n"),
        Some(Some(at)) if at.elapsed() >= SETTLE => offers.borrow_mut().answer_map(session, answer),
        Some(_) => notice(
            session,
            "The question about the map has just changed. Read it and type your answer again.\n",
        ),
    }
    true
}

/// Saves the player's map under a new name, for "Load map" and `loadMap`.
fn back_up(session: &Session) -> Result<String, String> {
    let map = session.profile.map.borrow();
    let dir = map
        .profile_dir
        .as_ref()
        .ok_or("this profile has no folder")?
        .join("map");
    let bytes = file::save(&map, 0).map_err(|_| "it could not be encoded")?;
    let name = (1..MAX_BACKUPS)
        .map(|n| format!("map-before-download-{n}.dat"))
        .find(|name| dir.join(name).symlink_metadata().is_err())
        .ok_or("there are too many backups in its map folder")?;
    map_games::put(&dir, &name, &bytes)?;
    Ok(name)
}

impl Offers {
    /// Reads what the game announced. It asks for nothing the player already
    /// answered, but the address stays known for the map's menu.
    pub(super) fn receive_map(&mut self, session: &Session, url: &str) {
        if cfg!(target_os = "emscripten") {
            if self.maps.refusals == 0 {
                self.maps
                    .refuse(session, "the browser version of M*st cannot download it.");
            }
            return;
        }
        let url = url.replace(' ', "%20");
        let url = crate::sharing::destination(&url).and_then(|url| reqwest::Url::parse(&url).ok());
        let Some(url) = url else {
            return self
                .maps
                .refuse(session, "M*st can only download from a normal web address.");
        };
        if !public(&url, self.peer) {
            return self
                .maps
                .refuse(session, "its address is on a private network, so M*st ignored it.");
        }
        let known = Known {
            game: game(session),
            url,
        };
        if self.maps.known.as_ref() == Some(&known) {
            return;
        }
        self.maps.known = Some(known.clone());
        if self.maps.asking.is_some()
            || self.maps.work.is_some()
            || self.maps.declined.contains(&known.game)
            || (self.proxied && self.off_with_proxy())
        {
            return;
        }
        let entry = match self.dir.as_ref().map(|dir| Book::open(dir)).transpose() {
            Ok(book) => book.and_then(|(_, book)| book.games.into_iter().find(|e| e.game == known.game)),
            Err(error) => {
                // An unreadable answer may be a "never".
                let reason = format!("your saved map choices could not be read, so M*st did not ask. {error}");
                return self.maps.refuse(session, &reason);
            }
        };
        if entry.is_some_and(|e| e.never || (e.loaded.as_deref() == Some(known.url.as_str()) && rooms(session) > 0)) {
            return;
        }
        let asked = &mut self.maps.asked;
        while asked.front().is_some_and(|t| t.elapsed() > ASK_WINDOW) {
            asked.pop_front();
        }
        if asked.len() >= MAX_ASKS {
            return;
        }
        asked.push_back(Instant::now());
        self.ask_map(session, known, None);
    }

    fn ask_map(&mut self, session: &Session, from: Known, bytes: Option<Vec<u8>>) {
        self.next += 1;
        self.maps.asking = Some(Question {
            id: self.next,
            from,
            rooms: rooms(session),
            bytes,
            shown: None,
            printed: false,
        });
    }

    /// One question at a time: a package goes first.
    fn show_map(&mut self, session: &Session) {
        if self.asking.is_some() {
            return self.maps.hide();
        }
        let Some(asking) = &mut self.maps.asking else { return };
        asking.shown.get_or_insert_with(Instant::now);
        if self.web || std::mem::replace(&mut asking.printed, true) {
            return;
        }
        let mut text = format!(
            "\nThe game offers a map of its world.\nIt comes from {}\n",
            asking.from.site()
        );
        if asking.rooms > 0 {
            text += &format!(
                "It would replace your own map (rooms: {}). M*st saves a copy of yours first.\n",
                asking.rooms
            );
        }
        if !asking.from.secure() {
            text += "Warning: the download is not protected. Someone on the network could change it.\n";
        }
        if self.proxied {
            text += "The download does not go through your proxy.\n";
        }
        text +=
            "Type one of these:\n  /map download  download it and use it\n  /map later     do not download it now\n";
        if self.dir.is_some() {
            text += "  /map never     do not ask about maps from this game again\n";
        }
        notice(session, &text);
    }

    fn answer_map(&mut self, session: &Session, answer: Answer) {
        let Some(question) = self.maps.asking.take() else {
            return;
        };
        if answer == Answer::Download {
            return self.fetch_map(question);
        }
        let game = question.from.game;
        if answer == Answer::Never {
            self.remember_map(session, &game, |e| e.never = true);
        }
        self.maps.declined.insert(game);
    }

    fn remember_map(&self, session: &Session, game: &str, change: impl FnOnce(&mut Entry)) {
        let saved = match &self.dir {
            Some(dir) => Book::change(dir, game, change),
            None => Err(io::Error::other("no settings folder")),
        };
        if let Err(error) = saved {
            notice(session, &format!("Your choice could not be remembered: {error}\n"));
        }
    }

    fn fetch_map(&mut self, question: Question) {
        let (tx, rx) = oneshot::channel();
        #[cfg(not(target_os = "emscripten"))]
        if question.bytes.is_none() {
            let (url, peer, configure, wake) = (
                question.from.url.clone(),
                self.peer,
                self.configure.clone(),
                self.wake.clone(),
            );
            tokio::spawn(async move {
                let result = match crate::fetch::offered(url, MAX_MAP, peer, &*configure).await {
                    // A large map takes a while to read, so not on the main thread.
                    Ok(bytes) => tokio::task::spawn_blocking(move || offered::check(&bytes).map(|_| bytes))
                        .await
                        .unwrap_or_else(|_| Err("The file could not be read.".into())),
                    Err(error) => Err(error.to_string()),
                };
                let _ = tx.send(result);
                wake.notify_one();
            });
        }
        self.maps.work = Some(Work {
            download: question.bytes.is_none().then_some(rx),
            question,
        });
    }

    /// True once the new map is in place.
    fn finish_map(&mut self, session: &Session) -> bool {
        let Some(work) = &mut self.maps.work else { return false };
        let result = match &mut work.download {
            None => Ok(work.question.bytes.take().unwrap_or_default()),
            Some(rx) => match rx.try_recv() {
                Err(oneshot::error::TryRecvError::Empty) => return false,
                Err(_) => Err("The download stopped.".into()),
                Ok(result) => result,
            },
        };
        let question = self.maps.work.take().expect("checked").question;
        let result = result.and_then(|bytes| {
            if question.rooms == 0 && rooms(session) > 0 {
                // The question did not say that a map would be replaced.
                self.ask_map(session, question.from.clone(), Some(bytes));
                return Ok(None);
            }
            use_map(session, &bytes).map(Some)
        });
        match result {
            Ok(None) => false,
            Ok(Some(backup)) => {
                let mut text = format!(
                    "The map from {} is loaded. Rooms: {}.\n",
                    question.from.site(),
                    rooms(session)
                );
                if let Some(name) = backup {
                    text += &format!("Your earlier map is saved as map/{name} in this profile.\n");
                }
                notice(session, &text);
                let Known { game, url } = question.from;
                self.remember_map(session, &game, |e| {
                    e.never = false;
                    e.loaded = Some(url.into());
                });
                true
            }
            Err(error) => {
                notice(
                    session,
                    &format!("The game's map was not loaded, and your own map is unchanged. {error}\n"),
                );
                self.maps.declined.insert(question.from.game);
                false
            }
        }
    }
}

/// Replaces the map, after a backup if it has rooms. Returns the backup's name.
fn use_map(session: &Session, bytes: &[u8]) -> Result<Option<String>, String> {
    let map = &session.profile.map;
    if !offered::replaceable(&session.lua, map) {
        return Err("A script is using the map. Try again.".into());
    }
    let backup = (rooms(session) > 0)
        .then(|| back_up(session))
        .transpose()
        .map_err(|e| format!("It could not be backed up: {e}."))?;
    offered::replace(&session.lua, map, bytes)?;
    Ok(backup)
}
