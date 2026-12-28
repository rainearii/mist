//! The picture and colour that the player gives a saved game in the list.
use super::{icons, Launcher, Result};
use std::{
    fs, io,
    io::Write,
    path::{Path, PathBuf},
};
use tauri::State;

const PICTURE: &str = "icon.png";
const COLOUR: &str = "tile-colour";
/// Says "background" when the picture fills the tile. Without it, the picture is an icon.
const LAYOUT: &str = "tile-picture";
const BACKGROUND: &[u8] = b"background";
const LOOK: [&str; 3] = [PICTURE, COLOUR, LAYOUT];
/// style.css has two shades of each.
const COLOURS: [&str; 8] = ["red", "orange", "yellow", "green", "teal", "blue", "purple", "grey"];

/// A game gets these before it is ever opened, so they say nothing about that.
pub(super) fn is_look(file: &std::ffi::OsStr) -> bool {
    LOOK.iter().any(|look| file == *look)
}

fn failed(e: io::Error) -> String {
    format!("Could not save this ({e}).")
}

fn remove(file: &Path) -> Result<()> {
    match fs::remove_file(file) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(failed(e)),
        _ => Ok(()),
    }
}

impl Launcher {
    // Only the selected, saved profile may supply an image. Do not expose
    // arbitrary filesystem paths to the launcher webview.
    fn icon(&self, name: &str) -> Option<Vec<u8>> {
        self.look_folder(name).ok()?;
        let bytes = self.profile_file(name, PICTURE, icons::MAX_LABEL_PNG_BYTES as u64)?;
        icons::valid_icon_png(&bytes).then_some(bytes)
    }

    fn colour(&self, name: &str) -> Option<&'static str> {
        self.look_folder(name).ok()?;
        let bytes = self.profile_file(name, COLOUR, 16)?;
        COLOURS
            .into_iter()
            .find(|colour| colour.as_bytes() == bytes.trim_ascii_end())
    }

    fn background(&self, name: &str) -> bool {
        self.look_folder(name).is_ok()
            && self
                .profile_file(name, LAYOUT, 16)
                .is_some_and(|bytes| bytes.trim_ascii_end() == BACKGROUND)
    }

    fn look_folder(&self, name: &str) -> Result<PathBuf> {
        let profile = self.read()?.into_iter().find(|p| p.name == name);
        let profile = profile.ok_or("Save this game first.")?;
        self.expand_profile(profile)?.args()?;
        Ok(self.directory.join("profiles").join(name))
    }

    /// The profile's own folder, or nothing if there is none and `create` is not set. Never a link.
    fn own_folder(&self, name: &str, create: bool) -> Result<Option<PathBuf>> {
        let home = self.look_folder(name)?;
        if create {
            // Like the client's own. Scripts may write private files here.
            let mut builder = fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            builder.create(&home).map_err(failed)?;
        }
        for folder in [home.parent().unwrap(), &home] {
            match folder.symlink_metadata() {
                Ok(meta) if meta.is_dir() => {}
                Ok(_) => return Err("The folder of this game is a link. Nothing was saved.".into()),
                Err(e) if !create && e.kind() == io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(failed(e)),
            }
        }
        Ok(Some(home))
    }

    /// Replaces a file in the profile's own folder, or removes it.
    fn save_look(&self, name: &str, file: &str, data: Option<&[u8]>) -> Result<()> {
        let Some(home) = self.own_folder(name, data.is_some())? else {
            return Ok(());
        };
        let Some(data) = data else {
            return remove(&home.join(file));
        };
        let mut temp = tempfile::NamedTempFile::new_in(&home).map_err(failed)?;
        temp.write_all(data)
            .and_then(|()| temp.as_file().sync_all())
            .map_err(failed)?;
        temp.persist(home.join(file)).map_err(|e| failed(e.error))?;
        Ok(())
    }

    /// Moves the picture and colour of a renamed profile. They replace what an earlier game left there.
    pub(super) fn look_renamed(&self, old: &str, new: &str) -> Result<()> {
        let limit = icons::MAX_LABEL_PNG_BYTES as u64;
        let found = LOOK.map(|file| self.profile_file(old, file, limit).is_some());
        if old == new || found == [false; 3] {
            return Ok(());
        }
        let from = self.directory.join("profiles").join(old);
        let to = self.own_folder(new, true)?.ok_or("This game has no folder.")?;
        // Where case does not count, both names can be the same folder. A move leaves the file there.
        for (file, found) in LOOK.into_iter().zip(found) {
            if found {
                fs::rename(from.join(file), to.join(file)).map_err(failed)?;
            } else {
                remove(&to.join(file))?;
            }
        }
        // An empty folder would say that the old name was opened before. One with files stays.
        let _ = fs::remove_dir(from);
        Ok(())
    }

    /// Removes the picture and colour of a forgotten profile that was never opened, so that a new one
    /// with its name starts clean. A folder that holds anything else stays as it is.
    pub(super) fn look_forgotten(&self, name: &str) -> io::Result<()> {
        let profiles = self.directory.join("profiles");
        let home = profiles.join(name);
        if !profiles.symlink_metadata()?.is_dir() || !home.symlink_metadata()?.is_dir() {
            return Ok(());
        }
        let files = fs::read_dir(&home)?.collect::<io::Result<Vec<_>>>()?;
        if files.iter().all(|file| is_look(&file.file_name())) {
            for file in files {
                fs::remove_file(file.path())?;
            }
            fs::remove_dir(home)?;
        }
        Ok(())
    }

    fn set_icon(&self, name: &str, image: Option<&[u8]>) -> Result<()> {
        if image.is_some_and(|bytes| !icons::valid_icon_png(bytes)) {
            return Err("This picture cannot be used.".into());
        }
        self.save_look(name, PICTURE, image)
    }

    fn set_colour(&self, name: &str, colour: Option<&str>) -> Result<()> {
        if colour.is_some_and(|colour| !COLOURS.contains(&colour)) {
            return Err("Unknown colour.".into());
        }
        self.save_look(name, COLOUR, colour.map(str::as_bytes))
    }

    fn set_background(&self, name: &str, background: bool) -> Result<()> {
        self.save_look(name, LAYOUT, background.then_some(BACKGROUND))
    }
}

/// The icon image of a profile, or an empty reply when it has none.
#[tauri::command]
pub(super) async fn profile_icon(state: State<'_, Launcher>, name: String) -> Result<tauri::ipc::Response> {
    Ok(tauri::ipc::Response::new(state.icon(&name).unwrap_or_default()))
}

#[tauri::command(async)]
pub(super) fn profile_colour(state: State<Launcher>, name: String) -> Option<&'static str> {
    state.colour(&name)
}

/// The page sends a PNG that it made from the chosen file, or nothing to remove the picture.
#[tauri::command(async)]
pub(super) fn set_profile_icon(state: State<Launcher>, name: String, image: Option<Vec<u8>>) -> Result<()> {
    state.set_icon(&name, image.as_deref())
}

#[tauri::command(async)]
pub(super) fn set_profile_colour(state: State<Launcher>, name: String, colour: Option<String>) -> Result<()> {
    state.set_colour(&name, colour.as_deref())
}

/// Whether the picture fills the tile instead of being an icon.
#[tauri::command(async)]
pub(super) fn profile_background(state: State<Launcher>, name: String) -> bool {
    state.background(&name)
}

#[tauri::command(async)]
pub(super) fn set_profile_background(state: State<Launcher>, name: String, background: bool) -> Result<()> {
    state.set_background(&name, background)
}

#[cfg(test)]
mod tests {
    use super::super::tests::example;
    use super::*;

    const IMAGE: &[u8] = include_bytes!("../../icons/icon.png");

    fn saved() -> (tempfile::TempDir, Launcher, String, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(root.path().to_owned())).unwrap();
        let profile = example();
        let name = profile.name.clone();
        launcher.change(None, Some(profile)).unwrap();
        let home = root.path().join("profiles").join(&name);
        (root, launcher, name, home)
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_made_for_a_look_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let (_root, launcher, name, home) = saved();
        launcher.set_colour(&name, Some("blue")).unwrap();
        for folder in [home.parent().unwrap(), &home] {
            assert_eq!(
                folder.metadata().unwrap().permissions().mode() & 0o777,
                0o700,
                "{folder:?}"
            );
        }
    }

    #[test]
    fn an_icon_needs_a_saved_profile_and_a_valid_local_png() {
        let (_root, launcher, name, home) = saved();
        assert!(launcher.icon(&name).is_none());
        fs::create_dir_all(&home).unwrap();
        let path = home.join(PICTURE);
        fs::write(&path, IMAGE).unwrap();
        assert_eq!(launcher.icon(&name).unwrap(), IMAGE);
        launcher.change(Some(example()), None).unwrap();
        assert!(launcher.icon(&name).is_none());
        launcher.change(None, Some(example())).unwrap();
        fs::create_dir_all(&home).unwrap();
        fs::write(&path, b"bad png").unwrap();
        assert!(launcher.icon(&name).is_none());
        #[cfg(unix)]
        {
            let target = home.join("../external.png");
            fs::write(&target, IMAGE).unwrap();
            fs::remove_file(&path).unwrap();
            std::os::unix::fs::symlink(&target, path).unwrap();
            assert!(launcher.icon(&name).is_none());
            // Saving replaces the link, not the file it points to.
            launcher.set_colour(&name, Some("blue")).unwrap();
            launcher.set_icon(&name, None).unwrap();
            assert!(target.exists());
        }
    }

    #[test]
    fn the_player_sets_and_clears_a_picture_and_a_colour() {
        let (_root, launcher, name, home) = saved();
        launcher.set_icon(&name, None).unwrap();
        assert!(!home.exists());
        launcher.set_icon(&name, Some(IMAGE)).unwrap();
        launcher.set_colour(&name, Some("red")).unwrap();
        launcher.set_colour(&name, Some("teal")).unwrap();
        assert_eq!(launcher.icon(&name).unwrap(), IMAGE);
        assert_eq!(launcher.colour(&name), Some("teal"));
        assert_eq!(fs::read_dir(&home).unwrap().count(), 2);
        // What is there stays when the new choice is refused.
        assert!(launcher.set_icon(&name, Some(b"bad png")).is_err());
        assert!(launcher.set_colour(&name, Some("url(x)")).is_err());
        assert_eq!(launcher.icon(&name).unwrap(), IMAGE);
        assert_eq!(launcher.colour(&name), Some("teal"));
        launcher.set_icon(&name, None).unwrap();
        launcher.set_colour(&name, None).unwrap();
        assert!(launcher.icon(&name).is_none() && launcher.colour(&name).is_none());
        fs::write(home.join(COLOUR), "url(x)").unwrap();
        assert!(launcher.colour(&name).is_none());
        for stranger in ["Stranger", "../outside", ""] {
            assert!(launcher.set_colour(stranger, Some("red")).is_err());
            assert!(launcher.set_icon(stranger, None).is_err());
        }
        assert_eq!(fs::read_dir(home.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn a_picture_is_an_icon_until_the_player_makes_it_the_background() {
        let (_root, launcher, name, home) = saved();
        assert!(!launcher.background(&name));
        launcher.set_background(&name, true).unwrap();
        assert!(launcher.background(&name));
        fs::write(home.join(LAYOUT), "sideways").unwrap();
        assert!(!launcher.background(&name));
        launcher.set_background(&name, true).unwrap();
        launcher.set_background(&name, false).unwrap();
        assert!(!launcher.background(&name) && !home.join(LAYOUT).exists());
        assert!(launcher.set_background("Stranger", true).is_err());
    }

    #[test]
    fn a_forgotten_game_leaves_its_picture_only_with_other_data() {
        let (_root, launcher, name, home) = saved();
        launcher.set_icon(&name, Some(IMAGE)).unwrap();
        launcher.set_colour(&name, Some("red")).unwrap();
        launcher.change(Some(example()), None).unwrap();
        assert!(!home.exists());

        launcher.change(None, Some(example())).unwrap();
        launcher.set_colour(&name, Some("red")).unwrap();
        fs::write(home.join("notes.lua"), "").unwrap();
        launcher.change(Some(example()), None).unwrap();
        assert_eq!(fs::read_dir(&home).unwrap().count(), 2);
    }

    #[test]
    fn a_renamed_game_keeps_its_picture_and_colour() {
        let (_root, launcher, name, home) = saved();
        let rename = |from: &str, to: &str| {
            let old = launcher.read().unwrap().into_iter().find(|p| p.name == from).unwrap();
            let mut new = old.clone();
            new.name = to.into();
            launcher.change(Some(old), Some(new)).unwrap();
        };
        let other = home.with_file_name("Other");
        fs::create_dir_all(&other).unwrap();
        fs::write(other.join(COLOUR), "red").unwrap();
        fs::write(other.join("notes.lua"), "").unwrap();
        // A game without them changes nothing at its new name.
        rename(&name, "Other");
        assert_eq!(launcher.colour("Other"), Some("red"));
        rename("Other", &name);
        assert_eq!(launcher.colour(&name), Some("red"));
        assert!(other.join("notes.lua").exists());

        // What an earlier game left there does not mix in.
        fs::write(other.join(LAYOUT), BACKGROUND).unwrap();
        launcher.set_icon(&name, Some(IMAGE)).unwrap();
        rename(&name, "Other");
        assert_eq!(launcher.icon("Other").unwrap(), IMAGE);
        assert_eq!(launcher.colour("Other"), Some("red"));
        assert!(!launcher.background("Other"));
        assert!(!home.exists());
        // Another spelling can be the same folder, as on Windows.
        rename("Other", "OTHER");
        assert_eq!(launcher.icon("OTHER").unwrap(), IMAGE);
        assert_eq!(launcher.colour("OTHER"), Some("red"));
        assert!(other.join("notes.lua").exists());
    }

    #[test]
    #[cfg(unix)]
    fn nothing_is_saved_through_a_linked_folder() {
        let (root, launcher, name, home) = saved();
        let outside = root.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::create_dir_all(home.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&outside, &home).unwrap();
        assert!(launcher.set_colour(&name, Some("red")).is_err());
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
        fs::write(outside.join(COLOUR), "red").unwrap();
        assert!(launcher.set_colour(&name, None).is_err());
        assert!(outside.join(COLOUR).exists());
    }
}
