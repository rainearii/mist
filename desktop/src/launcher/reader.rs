//! Screen reader mode, which every game starts in or not. A game that is open keeps what it has.
use super::{shared_reader, Launcher, Result};
use std::{fs, path::PathBuf, process::Command};
use tauri::State;

impl Launcher {
    fn reader_file(&self) -> PathBuf {
        self.directory.join("screen-reader")
    }

    pub(super) fn send_reader(&self, cmd: &mut Command) {
        cmd.env(shared_reader::FILE, self.reader_file());
        // The game reads and writes this one itself.
        cmd.env("MIST_DISCORD_FILE", self.directory.join("discord-status"));
    }
}

#[tauri::command(async)]
pub(super) fn reader(state: State<Launcher>) -> bool {
    shared_reader::read(&state.reader_file()) == Some(true)
}

#[tauri::command(async)]
pub(super) fn set_reader(state: State<Launcher>, on: bool) -> Result<()> {
    fs::create_dir_all(&state.directory)
        .and_then(|()| shared_reader::write(&state.reader_file(), on))
        .map_err(|e| format!("Could not save screen reader mode ({e})."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_get_the_file_beside_the_connection_list() {
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        let mut cmd = Command::new("game");
        launcher.send_reader(&mut cmd);
        let sent = cmd
            .get_envs()
            .map(|(k, v)| (k.to_owned(), v.unwrap().to_owned()))
            .collect::<Vec<_>>();
        assert_eq!(
            sent,
            [
                ("MIST_DISCORD_FILE".into(), tmp.path().join("discord-status").into()),
                (
                    "MIST_SCREEN_READER_FILE".into(),
                    tmp.path().join("screen-reader").into()
                )
            ]
        );
    }
}
