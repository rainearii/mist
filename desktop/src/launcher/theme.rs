//! The theme that this window, the tab strips and every game share.
use super::{shared_theme, Launcher, Result, MAX_DISPLAY_BYTES};
use shared_theme::Theme;
use std::{fs, io, path::PathBuf, process::Command, time::SystemTime};
use tauri::State;

impl Launcher {
    pub(super) fn theme_file(&self) -> PathBuf {
        self.directory.join("theme")
    }

    /// `last` is what this window used before. It counts only while there is no shared choice.
    fn theme(&self, last: Theme) -> Theme {
        let path = self.theme_file();
        match shared_theme::read(&path) {
            Ok(theme) => theme,
            // Older versions kept a mode in each game's own preferences.
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                // A connection list that cannot be read now may be readable next time.
                let Ok(played) = self.last_played_theme() else {
                    return last;
                };
                let theme = played.unwrap_or(last);
                let _ = shared_theme::write(&path, theme);
                theme
            }
            Err(_) => last,
        }
    }

    /// The saved mode of the game played last, out of those that have one.
    fn last_played_theme(&self) -> Result<Option<Theme>> {
        let saved = self.read()?.into_iter().filter_map(|profile| {
            let bytes = self.profile_file(&profile.name, "display.json", MAX_DISPLAY_BYTES)?;
            let mut display: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
            let theme: Theme = serde_json::from_value(display["interface"]["theme"].take()).ok()?;
            Some((self.last_played(&profile.name), theme))
        });
        Ok(saved.max_by_key(|(played, _)| *played).map(|(_, theme)| theme))
    }

    /// No version writes down when a game was played, but playing changes files in its folder.
    fn last_played(&self, name: &str) -> Option<SystemTime> {
        let home = self.directory.join("profiles").join(name);
        let inside = fs::read_dir(&home).ok()?.flatten().map(|entry| entry.path());
        inside
            .chain([home])
            .filter_map(|path| path.symlink_metadata().ok()?.modified().ok())
            .max()
    }

    pub(super) fn send_theme(&self, cmd: &mut Command) {
        cmd.env("MIST_UI_THEME", self.theme(Theme::Auto).name());
        cmd.env(shared_theme::FILE, self.theme_file());
    }
}

#[tauri::command(async)]
pub(super) fn theme(state: State<Launcher>, last: Theme) -> Theme {
    state.theme(last)
}

#[tauri::command(async)]
pub(super) fn set_theme(state: State<Launcher>, theme: Theme) -> Result<()> {
    fs::create_dir_all(&state.directory)
        .and_then(|()| shared_theme::write(&state.theme_file(), theme))
        .map_err(|e| format!("Could not save the theme ({e})."))
}

#[cfg(test)]
mod tests {
    use super::super::tests::example;
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_saved_mode_of_the_game_played_last_becomes_the_shared_theme() {
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        let mut names = Vec::new();
        // Name, saved mode, days since it was played.
        for (name, mode, days) in [
            ("Older", r#"{"interface":{"theme":"light"}}"#, 5),
            ("Newer", r#"{"interface":{"theme":"dark"}}"#, 3),
            ("Oldest", r#"{"interface":{"theme":"light"}}"#, 9),
            ("Unset", r#"{"interface":{"theme":null}}"#, 1),
            ("Damaged", r#"{"interface":{"theme":"blue"}}"#, 0),
        ] {
            let mut profile = example();
            profile.name = name.into();
            names.push(profile);
            let home = tmp.path().join("profiles").join(name);
            fs::create_dir_all(home.join("map")).unwrap();
            fs::write(home.join("display.json"), mode).unwrap();
            let played = SystemTime::now() - Duration::from_secs(days * 86400);
            // The preferences were saved long before; only the map shows the last visit.
            for (path, time) in [
                (home.join("display.json"), SystemTime::UNIX_EPOCH),
                (home.join("map"), played),
                (home.clone(), SystemTime::UNIX_EPOCH),
            ] {
                set_time(&path, time);
            }
        }
        // A folder that is not in the list of connections.
        let stray = tmp.path().join("profiles/Stray");
        fs::create_dir_all(&stray).unwrap();
        fs::write(stray.join("display.json"), r#"{"interface":{"theme":"light"}}"#).unwrap();

        let list = tmp.path().join("connections.json");
        fs::write(&list, "{").unwrap();
        assert_eq!(launcher.theme(Theme::Light), Theme::Light);
        assert!(!launcher.theme_file().exists(), "decided without the list");

        fs::write(&list, serde_json::to_vec(&names).unwrap()).unwrap();
        assert_eq!(launcher.theme(Theme::Light), Theme::Dark);
        // Once only: from here on the shared choice counts.
        shared_theme::write(&launcher.theme_file(), Theme::Auto).unwrap();
        assert_eq!(launcher.theme(Theme::Light), Theme::Auto);
        let kept = fs::read_to_string(tmp.path().join("profiles/Newer/display.json")).unwrap();
        assert!(kept.contains("dark"), "an older version still needs it");
    }

    #[cfg(unix)]
    fn set_time(path: &std::path::Path, time: SystemTime) {
        fs::File::open(path).unwrap().set_modified(time).unwrap();
    }
    #[cfg(windows)]
    fn set_time(path: &std::path::Path, time: SystemTime) {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_WRITE_ATTRIBUTES, and FILE_FLAG_BACKUP_SEMANTICS for folders.
        let file = fs::OpenOptions::new()
            .access_mode(0x100)
            .custom_flags(0x0200_0000)
            .open(path);
        file.unwrap().set_modified(time).unwrap();
    }

    #[test]
    fn without_a_saved_mode_the_connection_manager_keeps_its_own() {
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        assert_eq!(launcher.theme(Theme::Light), Theme::Light);
        assert_eq!(launcher.theme(Theme::Dark), Theme::Light);
        // Damage does not bring the old modes back.
        fs::write(launcher.theme_file(), "blue").unwrap();
        assert_eq!(launcher.theme(Theme::Dark), Theme::Dark);
        assert_eq!(fs::read(launcher.theme_file()).unwrap(), b"blue");
    }

    #[test]
    fn games_get_the_shared_theme_and_its_file() {
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        shared_theme::write(&launcher.theme_file(), Theme::Dark).unwrap();
        let mut cmd = Command::new("game");
        launcher.send_theme(&mut cmd);
        let env: Vec<_> = cmd.get_envs().map(|(k, v)| (k.to_str().unwrap(), v.unwrap())).collect();
        assert!(env.contains(&("MIST_UI_THEME", "dark".as_ref())));
        assert!(env.contains(&("MIST_UI_THEME_FILE", tmp.path().join("theme").as_os_str())));
    }
}
