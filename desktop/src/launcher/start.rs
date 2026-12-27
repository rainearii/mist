//! What the launcher does by itself when the app starts: it opens the games
//! that the player marked, once, and only on a normal start. A start for MCP
//! also opens the game that it names. After a click on a `telnet://` link the
//! launcher shows that address instead.
use super::*;
use std::{ffi::OsString, process::Command};

const RUNNING: &str = "MIST_GAME_LOCK";

pub enum Start {
    Games {
        marked: bool,
        /// The game that an MCP launch gives access to.
        named: Option<String>,
    },
    /// None if the link was not valid.
    Link(Option<link::Link>),
}

#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Started {
    Games(Vec<String>),
    Link { host: String, port: u16 },
    Refused,
}

/// The file, unless another process holds it. The system frees it when that process ends.
fn hold(path: &Path) -> Option<fs::File> {
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
        .ok()?;
    (!locked(&file)).then_some(file)
}

fn locked(file: &fs::File) -> bool {
    matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock))
}

fn lock_path(directory: &Path, name: &str) -> PathBuf {
    directory.join("running").join(format!("{name}.lock"))
}

/// Lets a game window show later launchers that it is still open: windows stay when the launcher closes.
pub fn mark_running(directory: &Path, name: &str, cmd: &mut Command) {
    let path = lock_path(directory, name);
    if fs::create_dir_all(path.parent().unwrap()).is_ok() {
        cmd.env(RUNNING, path);
    }
}

/// Called by the game window that `mark_running` prepared. Keep the result until the process ends.
pub fn hold_game() -> Option<fs::File> {
    hold(Path::new(&env::var_os(RUNNING)?))
}

/// Plans the marked games and `named`. A second launcher beside an open one gets no marked games.
/// With arguments it plans only the link, which must be the single one.
pub fn prepare(launcher: &Launcher, args: &[OsString], named: Option<String>) -> Option<fs::File> {
    if !args.is_empty() {
        let link = match args {
            [link] => link.to_str().and_then(link::parse),
            _ => None,
        };
        *launcher.start.lock().unwrap() = Some(Start::Link(link));
        return None;
    }
    let first = hold(&launcher.directory.join("launcher.lock"));
    let marked = first.is_some();
    let named = named.filter(|name| !name.is_empty());
    if marked || named.is_some() {
        *launcher.start.lock().unwrap() = Some(Start::Games { marked, named });
    }
    first
}

impl Launcher {
    fn started(&self) -> Result<Option<Started>> {
        // Taken, so that a page that loads again opens nothing twice.
        let Some(start) = self.start.lock().unwrap().take() else {
            return Ok(None);
        };
        Ok(Some(match start {
            Start::Games { marked, named } => {
                let saved = self.read()?;
                // The page says so when no saved game has this name.
                let unknown = named.clone().filter(|name| saved.iter().all(|p| p.name != *name));
                Started::Games(
                    saved
                        .into_iter()
                        .filter(|p| (marked && p.open_at_start) || named.as_ref() == Some(&p.name))
                        .map(|p| p.name)
                        .filter(|name| !fs::File::open(lock_path(&self.directory, name)).is_ok_and(|f| locked(&f)))
                        .chain(unknown)
                        .collect(),
                )
            }
            Start::Link(Some(link)) => Started::Link {
                host: link.host,
                port: link.port,
            },
            Start::Link(None) => Started::Refused,
        }))
    }
}

/// Asked once by the page when it is ready.
#[tauri::command]
pub fn started(state: State<Launcher>) -> Result<Option<Started>> {
    state.started()
}

#[cfg(test)]
mod tests {
    use super::super::tests::example;
    use super::*;

    fn marked(name: &str) -> Profile {
        Profile {
            name: name.into(),
            character: "Robin".into(),
            open_at_start: true,
            ..example()
        }
    }

    fn games(names: &[&str]) -> Option<Started> {
        Some(Started::Games(names.iter().map(|n| n.to_string()).collect()))
    }

    #[test]
    fn the_mark_stays_out_of_files_that_older_launchers_read() {
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        let profile = marked("One");
        launcher.change(None, Some(profile.clone())).unwrap();
        assert_eq!(launcher.read().unwrap(), std::slice::from_ref(&profile));
        let mut found = Vec::new();
        for entry in fs::read_dir(tmp.path()).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() && fs::read_to_string(&path).unwrap().contains("open_at_start") {
                found.push(path.file_name().unwrap().to_owned());
            }
        }
        assert_eq!(found, ["open-at-start.json"]);
        let copy = CopySettings {
            name: "Two".into(),
            user: String::new(),
            map: true,
            packages: true,
        };
        assert!(!profile.duplicate(copy).open_at_start);
        // Clearing the box is remembered, and losing or damaging the file is harmless.
        let plain = Profile {
            open_at_start: false,
            ..profile.clone()
        };
        launcher.change(Some(profile.clone()), Some(plain.clone())).unwrap();
        assert_eq!(launcher.read().unwrap(), std::slice::from_ref(&plain));
        launcher.change(Some(plain.clone()), Some(profile)).unwrap();
        fs::remove_file(tmp.path().join("open-at-start.json")).unwrap();
        assert_eq!(launcher.read().unwrap(), std::slice::from_ref(&plain));
        fs::write(tmp.path().join("open-at-start.json"), "{").unwrap();
        assert_eq!(launcher.read().unwrap(), [plain]);
    }

    #[test]
    fn marked_games_open_once_for_the_first_launcher_only() {
        let tmp = tempfile::tempdir().unwrap();
        let new = || Launcher::new(Some(tmp.path().to_owned())).unwrap();
        let first = new();
        for profile in [marked("One"), marked("Two"), example()] {
            first.change(None, Some(profile)).unwrap();
        }
        // Nothing is planned until the app says that this is a normal start.
        assert_eq!(first.started().unwrap(), None);
        let lock = prepare(&first, &[], None);
        assert_eq!(first.started().unwrap(), games(&["One", "Two"]));
        assert_eq!(first.started().unwrap(), None);
        let second = new();
        assert!(prepare(&second, &[], None).is_none());
        assert_eq!(second.started().unwrap(), None);
        drop(lock);

        // A game window that outlived its launcher is not opened again.
        let mut cmd = Command::new("unused");
        mark_running(tmp.path(), "One", &mut cmd);
        let path = cmd.get_envs().next().unwrap().1.unwrap().to_owned();
        let window = hold(Path::new(&path)).unwrap();
        let third = new();
        let _lock = prepare(&third, &[], None).unwrap();
        assert_eq!(third.started().unwrap(), games(&["Two"]));
        drop(window);
        *third.start.lock().unwrap() = Some(Start::Games {
            marked: true,
            named: None,
        });
        assert_eq!(third.started().unwrap(), games(&["One", "Two"]));
    }

    #[test]
    fn a_start_for_mcp_opens_the_game_that_it_names() {
        let tmp = tempfile::tempdir().unwrap();
        let new = || Launcher::new(Some(tmp.path().to_owned())).unwrap();
        let first = new();
        let plain = Profile {
            open_at_start: false,
            ..marked("Two")
        };
        for profile in [marked("One"), plain] {
            first.change(None, Some(profile)).unwrap();
        }
        let named = |name: &str| Some(name.to_string());
        let _lock = prepare(&first, &[], named("Two"));
        assert_eq!(first.started().unwrap(), games(&["One", "Two"]));
        // Beside an open launcher only the named game opens, and only if it is not open yet.
        let second = new();
        assert!(prepare(&second, &[], named("Two")).is_none());
        assert_eq!(second.started().unwrap(), games(&["Two"]));
        let mut cmd = Command::new("unused");
        mark_running(tmp.path(), "Two", &mut cmd);
        let path = cmd.get_envs().next().unwrap().1.unwrap().to_owned();
        let _window = hold(Path::new(&path)).unwrap();
        prepare(&second, &[], named("Two"));
        assert_eq!(second.started().unwrap(), games(&[]));
        // The page reports a name that is not saved.
        prepare(&second, &[], named("Three"));
        assert_eq!(second.started().unwrap(), games(&["Three"]));
        prepare(&second, &[], named(""));
        assert_eq!(second.started().unwrap(), None);
    }

    #[test]
    fn a_link_is_shown_and_opens_no_game() {
        let tmp = tempfile::tempdir().unwrap();
        let launcher = Launcher::new(Some(tmp.path().to_owned())).unwrap();
        launcher.change(None, Some(marked("One"))).unwrap();
        let start = |args: &[&str]| {
            let args: Vec<OsString> = args.iter().map(OsString::from).collect();
            // A link does not count as the open launcher: a normal start still opens the games.
            assert!(prepare(&launcher, &args, Some("One".into())).is_none());
            let started = launcher.started().unwrap().unwrap();
            assert_eq!(launcher.started().unwrap(), None);
            serde_json::to_value(started).unwrap()
        };
        assert_eq!(
            start(&["telnet://Game.example:4000/"]),
            serde_json::json!({"link":{"host":"game.example","port":4000}})
        );
        assert_eq!(start(&["telnet://robin@game.example"]), "refused");
        assert_eq!(start(&["telnet://game.example", "--command"]), "refused");
        let _lock = prepare(&launcher, &[], None).unwrap();
        assert_eq!(launcher.started().unwrap(), games(&["One"]));
    }
}
