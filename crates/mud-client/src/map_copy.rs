//! The console may publish only new map copies under this profile.
use mud_client::Session;
use mud_core::map::{file, json};
use serde::Deserialize;
use std::{fs, io::Write, path::PathBuf};

pub struct Directory(pub PathBuf);

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Dat,
    Json,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    profile: u64,
    generation: u32,
    name: String,
    format: Format,
}

impl Request {
    pub fn save(self, session: &Session, profile: u64) -> Result<String, &'static str> {
        if self.profile != profile || session.remote_echo || !session.profile.automation.borrow().connected {
            return Err("Session unavailable.");
        }
        if self.name.is_empty()
            || self.name.len() > 100
            || self.name.trim() != self.name
            || !self
                .name
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '_' | '-'))
        {
            return Err("Choose letters, numbers, spaces, dashes or underscores, up to 100 UTF-8 bytes.");
        }
        let root = session.lua.app_data_ref::<Directory>().ok_or("No map directory.")?;
        let map = session.profile.map.borrow();
        if map.rooms.map_generation() != self.generation || map.player_room.and_then(|id| map.rooms.room(id)).is_none()
        {
            return Err("Map changed. Reopen room tools.");
        }
        let dir = &root.0;
        fs::create_dir_all(dir).map_err(|_| "Cannot create the profile map directory.")?;
        if !dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err("The map folder must be a directory without a link.");
        }
        let ext = match self.format {
            Format::Dat => "dat",
            Format::Json => "json",
        };
        let name = format!("map-{}.{ext}", self.name);
        let target = dir.join(&name);
        if target.try_exists().unwrap_or(true) {
            return Err("Name in use. Choose a new name.");
        }
        let bytes = match self.format {
            Format::Dat => file::save(&map, 0).map_err(|_| "Could not encode the map.")?,
            Format::Json => json::save(&map).into_bytes(),
        };
        let mut stage = tempfile::NamedTempFile::new_in(dir).map_err(|_| "Cannot create a new map file.")?;
        stage
            .write_all(&bytes)
            .and_then(|()| stage.as_file().sync_all())
            .map_err(|_| "Could not write map.")?;
        crate::storage::publish_new(stage, &target)
            .map_err(|_| "Could not publish map. Check permissions and choose a new name.")?;
        Ok(format!("Saved map/{name} in this profile."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mud_core::map::Map;
    #[test]
    fn copies_round_trip_without_overwrite_or_traversal() {
        let temp = tempfile::tempdir().unwrap();
        let mut s = Session::new("Test", temp.path()).unwrap();
        s.connect("localhost", 5555);
        let dir = temp.path().join("map");
        s.lua.set_app_data(Directory(dir.clone()));
        s.lua
            .load("addRoom(1,addAreaName('Docks'));setRoomName(1,'Pier');centerview(1)")
            .exec()
            .unwrap();
        let generation = s.profile.map.borrow().rooms.map_generation();
        let req = |name: &str, format| Request {
            profile: 1,
            generation,
            name: name.into(),
            format,
        };
        assert!(req("../out", Format::Dat).save(&s, 1).is_err());
        assert!(req("Ship", Format::Dat).save(&s, 2).is_err());
        s.mark_remote_echo(true);
        assert!(req("Ship", Format::Dat).save(&s, 1).is_err());
        assert!(!dir.exists());
        s.mark_remote_echo(false);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(temp.path(), &dir).unwrap();
            assert!(req("Ship", Format::Dat).save(&s, 1).is_err());
            fs::remove_file(&dir).unwrap();
        }
        req("Ship", Format::Dat).save(&s, 1).unwrap();
        req("Ship", Format::Json).save(&s, 1).unwrap();
        s.lua.load("setRoomName(1,'Pier 2')").exec().unwrap();
        assert!(req("Ship", Format::Dat).save(&s, 1).is_err());
        let mut restored = Map::new();
        file::load_file(&mut restored, &dir.join("map-Ship.dat")).unwrap();
        assert_eq!(restored.rooms.room(1).unwrap().name, "Pier");
        json::load_file(&mut restored, &dir.join("map-Ship.json")).unwrap();
        assert_eq!(restored.rooms.room(1).unwrap().name, "Pier");
    }
}
