//! Copy this game's map straight into other saved games. Each copy is a new
//! timestamped snapshot, the kind that profile restores at its next start.
use mud_client::Session;
use mud_core::map::file;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, io::Write, path::PathBuf};

/// The profile folder and name of the running game.
pub struct Source {
    pub home: PathBuf,
    pub profile: String,
}

/// Without `games` this lists the games a map can go to.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    profile: u64,
    #[serde(default)]
    generation: u32,
    games: Option<Vec<String>>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Game {
    name: String,
    /// Why the game cannot take a copy now.
    #[serde(skip_serializing_if = "Option::is_none")]
    blocked: Option<&'static str>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reply {
    Games(Vec<Game>),
    Copied { done: Vec<String>, failed: Vec<Game> },
}

#[derive(Deserialize)]
struct Saved {
    name: String,
    #[serde(default)]
    map: String,
}

/// Matches the names `saveMap()` gives its snapshots: 2026-12-24#15-04-05map.dat
pub fn is_snapshot(name: &str) -> bool {
    let pattern = b"0000-00-00#00-00-00map.dat";
    name.len() == pattern.len()
        && name
            .bytes()
            .zip(pattern)
            .all(|(c, &p)| if p == b'0' { c.is_ascii_digit() } else { c == p })
}

impl Source {
    fn games(&self, session: &Session) -> Vec<Game> {
        let Some(base) = crate::preferences::profile_base(&self.home, &self.profile) else {
            return Vec::new();
        };
        let maps: HashMap<String, String> = base
            .parent()
            .and_then(|root| crate::storage::read(&root.join("connections.json"), 1 << 20).ok()?)
            .and_then(|bytes| serde_json::from_slice::<Vec<Saved>>(&bytes).ok())
            .unwrap_or_default()
            .into_iter()
            .map(|saved| (saved.name, saved.map))
            .collect();
        let mut games: Vec<Game> = base
            .read_dir()
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| *name != self.profile && !name.starts_with('.') && !name.chars().any(char::is_control))
            .map(|name| Game {
                blocked: if crate::script_io::peers::loaded(&session.lua, &name) {
                    Some("open now, close it first")
                } else if maps.get(&name).is_some_and(|map| !map.is_empty()) {
                    Some("starts with its own Map file setting")
                } else {
                    None
                },
                name,
            })
            .collect();
        games.sort_by_key(|game| game.name.to_lowercase());
        games
    }
}

impl Request {
    pub fn run(self, session: &Session, profile: u64) -> Result<Reply, &'static str> {
        if self.profile != profile || session.remote_echo {
            return Err("Session unavailable.");
        }
        let source = session.lua.app_data_ref::<Source>().ok_or("No profile folder.")?;
        let games = source.games(session);
        let Some(chosen) = self.games else {
            return Ok(Reply::Games(games));
        };
        let map = session.profile.map.borrow();
        if map.rooms.map_generation() != self.generation || map.rooms.room_count() == 0 {
            return Err("Map changed. Reopen room tools.");
        }
        let stamp: String = session
            .lua
            .load("return os.date('%Y-%m-%d#%H-%M-%S')")
            .eval()
            .map_err(|_| "Could not read the clock.")?;
        let file_name = format!("{stamp}map.dat");
        // Scripts can replace os.date.
        if !is_snapshot(&file_name) {
            return Err("Could not read the clock.");
        }
        let bytes = file::save(&map, 0).map_err(|_| "Could not encode the map.")?;
        let (mut done, mut failed) = (Vec::new(), Vec::new());
        // Only names from the listing are ever joined to a path.
        for game in games.into_iter().filter(|game| chosen.contains(&game.name)) {
            let blocked = game.blocked.or_else(|| {
                let home = source.home.with_file_name(&game.name);
                put(&home.join("map"), &file_name, &bytes).err()
            });
            match blocked {
                None => done.push(game.name),
                blocked => failed.push(Game { blocked, ..game }),
            }
        }
        if done.is_empty() && failed.is_empty() {
            return Err("Choose at least one game.");
        }
        Ok(Reply::Copied { done, failed })
    }
}

pub(crate) fn put(dir: &std::path::Path, name: &str, bytes: &[u8]) -> Result<(), &'static str> {
    fs::create_dir_all(dir).map_err(|_| "its map folder cannot be created")?;
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return Err("its map folder is a link");
    }
    let mut stage = tempfile::NamedTempFile::new_in(dir).map_err(|_| "its map folder cannot be written")?;
    stage
        .write_all(bytes)
        .and_then(|()| stage.as_file().sync_all())
        .map_err(|_| "the copy could not be written")?;
    crate::storage::publish_new(stage, &dir.join(name)).map_err(|_| "a copy was just made, wait a second")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn copy(session: &Session, games: serde_json::Value) -> Result<serde_json::Value, &'static str> {
        let generation = session.profile.map.borrow().rooms.map_generation();
        let request = json!({"profile":1,"generation":generation,"games":games});
        serde_json::from_value::<Request>(request)
            .unwrap()
            .run(session, 1)
            .map(|reply| serde_json::to_value(reply).unwrap())
    }

    #[test]
    fn maps_reach_only_listed_games_and_load_there() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("profiles");
        for name in ["Here", "Alpha", "beta", "Pinned"] {
            fs::create_dir_all(base.join(name)).unwrap();
        }
        fs::create_dir(temp.path().join("outside")).unwrap();
        fs::write(
            temp.path().join("connections.json"),
            r#"[{"name":"Pinned","map":"coast.dat"},{"name":"Alpha","map":""}]"#,
        )
        .unwrap();
        let session = Session::new("Here", &base.join("Here")).unwrap();
        session.lua.set_app_data(Source {
            home: base.join("Here"),
            profile: "Here".into(),
        });
        assert_eq!(
            copy(&session, json!(null)).unwrap(),
            json!({"games":[{"name":"Alpha"},{"name":"beta"},
                {"name":"Pinned","blocked":"starts with its own Map file setting"}]})
        );
        assert!(
            copy(&session, json!(["Alpha"])).is_err(),
            "an empty map replaces nothing"
        );
        session
            .lua
            .load("addRoom(1,addAreaName('Docks'));setRoomName(1,'Pier');centerview(1)")
            .exec()
            .unwrap();
        // An older autosave must lose to the copy.
        let old = Session::new("Alpha", &base.join("Alpha")).unwrap();
        old.lua.load("addRoom(9,addAreaName('Old'))").exec().unwrap();
        fs::create_dir(base.join("Alpha/map")).unwrap();
        file::save_to(&mut old.profile.map.borrow_mut(), "map/autosave.dat", "", 0).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));

        assert!(copy(&session, json!(["../outside", "Here", "Missing"])).is_err());
        assert_eq!(
            copy(&session, json!(["Alpha", "Pinned", "../outside"])).unwrap(),
            json!({"copied":{"done":["Alpha"],
                "failed":[{"name":"Pinned","blocked":"starts with its own Map file setting"}]}})
        );
        assert!(!base.join("Pinned/map").exists() && !base.join("beta/map").exists());
        assert_eq!(fs::read_dir(temp.path().join("outside")).unwrap().count(), 0);
        let next = Session::new("Alpha", &base.join("Alpha")).unwrap();
        crate::restore_profile_map(&next, &base.join("Alpha"));
        let map = next.profile.map.borrow();
        assert_eq!(map.rooms.room(1).unwrap().name, "Pier");
        assert!(map.rooms.room(9).is_none());
        assert!(
            base.join("Alpha/map/autosave.dat").exists(),
            "the old map stays on disk"
        );
    }

    #[cfg(unix)]
    #[test]
    fn linked_folders_are_refused() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("profiles");
        fs::create_dir_all(base.join("Here")).unwrap();
        fs::create_dir_all(base.join("Alpha")).unwrap();
        let outside = temp.path().join("outside");
        fs::create_dir(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, base.join("Linked")).unwrap();
        std::os::unix::fs::symlink(&outside, base.join("Alpha/map")).unwrap();
        let session = Session::new("Here", &base.join("Here")).unwrap();
        session.lua.set_app_data(Source {
            home: base.join("Here"),
            profile: "Here".into(),
        });
        session.lua.load("addRoom(1,addAreaName('Docks'))").exec().unwrap();
        assert_eq!(
            copy(&session, json!(null)).unwrap(),
            json!({"games":[{"name":"Alpha"}]})
        );
        assert_eq!(
            copy(&session, json!(["Alpha", "Linked"])).unwrap(),
            json!({"copied":{"done":[],"failed":[{"name":"Alpha","blocked":"its map folder is a link"}]}})
        );
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    }
}
