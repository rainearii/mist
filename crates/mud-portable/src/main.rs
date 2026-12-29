//! Stable entry point for a movable folder. Only the two versioned programs
//! are replaced by automatic updates. Profiles never enter the release tree.
#[cfg(any(windows, test))]
mod debug;
#[cfg(any(windows, test))]
mod reconcile;
mod update;
#[cfg(any(windows, test))]
mod watch;
#[cfg(windows)]
mod windows;

use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone, Copy)]
#[serde(deny_unknown_fields)]
struct State {
    current: u64,
    previous: Option<u64>,
    highest: u64,
}

fn executable(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}
fn version(root: &Path, n: u64) -> PathBuf {
    root.join("versions").join(n.to_string())
}

fn open_lock(root: &Path, name: &str) -> io::Result<fs::File> {
    fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join(name))
}

fn require_directory(path: &Path) -> Result<()> {
    if !path.symlink_metadata()?.is_dir() {
        return Err(format!("expected directory: {}", path.display()).into());
    }
    Ok(())
}

impl State {
    fn read(root: &Path) -> Result<Self> {
        let state: State = serde_json::from_slice(&update::small(&root.join("active.json"))?)?;
        if state.current == 0
            || state.highest < state.current
            || state.previous.is_some_and(|p| p == 0 || p >= state.current)
        {
            return Err("invalid portable release selection".into());
        }
        Ok(state)
    }
    fn save(self, root: &Path) -> Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(root)?;
        file.write_all(&serde_json::to_vec(&self)?)?;
        file.as_file().sync_all()?;
        update::persist(file, &root.join("active.json"), false)?;
        Ok(())
    }
    fn release(self, root: &Path) -> Result<PathBuf> {
        let path = version(root, self.current);
        require_directory(&path)?;
        for name in ["mist-client", "mist-desktop"] {
            if !path.join(executable(name)).symlink_metadata()?.is_file() {
                return Err("incomplete portable release".into());
            }
        }
        Ok(path)
    }
    fn rollback(self, root: &Path) -> Result<()> {
        let restored = Self {
            current: self.previous.ok_or("no previous version")?,
            previous: None,
            highest: self.highest,
        };
        restored.release(root)?;
        restored.save(root)?;
        println!("Restored release {}", restored.current);
        Ok(())
    }
}

fn command(root: &Path, state: State, terminal: bool) -> Result<Command> {
    let release = state.release(root)?;
    let data = root.join("data");
    fs::create_dir_all(&data)?;
    require_directory(&data)?;
    let client = release.join(executable("mist-client"));
    let mut child = Command::new(if terminal {
        client.clone()
    } else {
        release.join(executable("mist-desktop"))
    });
    child
        .current_dir(&data)
        .env("MUD_PORTABLE_DATA", &data)
        .env("MUD_CLIENT", client)
        .env_remove("MUD_DESKTOP_RESIZE_KEY");
    // The launcher registers web links for the player, not inside the pack.
    #[cfg(not(windows))]
    for (var, name) in [
        ("HOME", "MIST_USER_HOME"),
        ("XDG_DATA_HOME", "MIST_USER_DATA"),
        ("XDG_CONFIG_HOME", "MIST_USER_CONFIG"),
    ] {
        match env::var_os(var) {
            Some(value) => child.env(name, value),
            None => child.env_remove(name),
        };
    }
    for (var, dir) in [
        ("HOME", "home"),
        ("XDG_CONFIG_HOME", "config"),
        ("XDG_DATA_HOME", "local"),
        ("XDG_CACHE_HOME", "cache"),
        ("XDG_STATE_HOME", "state"),
        ("APPDATA", "config"),
        ("LOCALAPPDATA", "local"),
        ("USERPROFILE", "home"),
        ("TEMP", "tmp"),
        ("TMP", "tmp"),
        ("TMPDIR", "tmp"),
    ] {
        let path = data.join(dir);
        fs::create_dir_all(&path)?;
        require_directory(&path)?;
        child.env(var, path);
    }
    #[cfg(windows)]
    {
        // An inherited override wins over the launcher's and game's separate
        // WebView2 data directories, potentially writing outside the pack.
        child.env_remove("WEBVIEW2_USER_DATA_FOLDER");
        if !terminal {
            let webview = data.join("webview");
            for path in [&webview, &webview.join("launcher"), &webview.join("game")] {
                fs::create_dir_all(path)?;
                require_directory(path)?;
            }
        }
    }
    Ok(child)
}

/// Started from the desktop: without options, or with only a link from a web site.
#[cfg(any(windows, test))]
fn from_desktop(args: &[std::ffi::OsString]) -> bool {
    match args {
        [] => true,
        [link] => link
            .to_string_lossy()
            .get(..7)
            .is_some_and(|s| s.eq_ignore_ascii_case("telnet:")),
        _ => false,
    }
}

/// Switches that work on the portable folder and then stop.
const MAINTENANCE: [&str; 7] = [
    "--check-update",
    "--update",
    "--rollback",
    "--portable-status",
    "--configure-updates",
    "--enable-auto-update",
    "--disable-auto-update",
];
/// Switches of the desktop program that print an answer.
#[cfg(any(windows, test))]
const QUESTIONS: [&str; 4] = ["--help", "-h", "--inspect-module", "--inspect-package"];

/// Whether these arguments ask for text, so the player needs a console to read it.
#[cfg(any(windows, test))]
fn prints(args: &[std::ffi::OsString]) -> bool {
    args.first()
        .and_then(|v| v.to_str())
        .is_some_and(|v| v == "--terminal" || MAINTENANCE.contains(&v) || QUESTIONS.contains(&v))
}

fn run(#[cfg(windows)] detached: bool) -> Result<i32> {
    let root = env::current_exe()?
        .parent()
        .ok_or("missing portable directory")?
        .to_owned();
    require_directory(&root.join("versions"))?;
    let mut args = env::args_os().skip(1).peekable();
    let first = args.peek().and_then(|v| v.to_str()).unwrap_or("").to_owned();
    let terminal = first == "--terminal";
    if terminal {
        args.next();
    }
    let manual = MAINTENANCE.contains(&first.as_str());
    if first == "--configure-updates" {
        if args.len() != 3 {
            return Err("expected --configure-updates FEED HEX_PUBLIC_KEY".into());
        }
    } else if manual && args.len() != 1 {
        return Err("use portable maintenance switches alone".into());
    }
    #[cfg(windows)]
    let monitor = if !manual && !terminal && !QUESTIONS.contains(&first.as_str()) {
        debug::Monitor::start(&root, &env::args_os().skip(1).collect::<Vec<_>>()).unwrap_or_else(|err| {
            eprintln!("Debug console unavailable: {err}");
            None
        })
    } else {
        None
    };
    let lock = open_lock(&root, ".update.lock")?;
    let locked = match lock.try_lock() {
        Ok(()) => true,
        Err(fs::TryLockError::WouldBlock) if !manual => false,
        Err(err) => return Err(err.into()),
    };
    let state = State::read(&root)?;
    if first == "--configure-updates" {
        let mut values = args.skip(1).map(|a| a.into_string().map_err(|_| "expected UTF-8"));
        update::configure(&root, Some((values.next().unwrap()?, values.next().unwrap()?)), false)?;
        return Ok(0);
    }
    if matches!(first.as_str(), "--enable-auto-update" | "--disable-auto-update") {
        update::configure(&root, None, first == "--enable-auto-update")?;
        return Ok(0);
    }
    if first == "--rollback" {
        state.rollback(&root)?;
        return Ok(0);
    }
    if first == "--portable-status" {
        println!("Release {}\nData {}", state.current, root.join("data").display());
        return Ok(0);
    }
    if manual {
        update::apply(&root, state, first == "--check-update")?;
        return Ok(0);
    }
    let mut update = None;
    if locked && !terminal && args.len() == 0 {
        #[cfg(windows)]
        let notes = monitor.as_ref().map(debug::Monitor::notes);
        let report = move |message: String| {
            #[cfg(windows)]
            if let Some(notes) = &notes {
                let _ = notes.try_send(message.clone());
            }
            eprintln!("{message}");
        };
        // A folder that cannot take the update can still open the game.
        update = update::Automatic::start(&root, report).unwrap_or_else(|err| {
            eprintln!("Automatic update skipped. {err}");
            None
        });
    }
    drop(lock);
    let open = || -> Result<i32> {
        let mut child = command(&root, state, terminal)?;
        #[cfg(windows)]
        if detached {
            windows::prepare_gui(&mut child);
        } else if terminal {
            windows::share_console(&mut child);
        }
        child.args(args);
        // Windows lets this program take the keyboard, because the player started it. Pass that on.
        #[cfg(windows)]
        if !terminal {
            use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
            // SAFETY: It takes a number, and Windows may refuse.
            unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        }
        #[cfg(windows)]
        if let Some(monitor) = monitor {
            monitor.note(format!("Portable release {}", state.current));
            return Ok(monitor.launch(&mut child)?);
        }
        Ok(child.status()?.code().unwrap_or(1))
    };
    let result = open();
    if let Some(update) = update {
        update.finish(!matches!(result, Ok(0)));
    }
    result
}

fn main() {
    #[cfg(windows)]
    if env::args_os().nth(1).is_some_and(|s| s == "--debug-monitor") {
        windows::need_console();
        std::process::exit(if debug::run().is_ok() { 0 } else { 1 });
    }
    #[cfg(windows)]
    let detached = windows::detach();
    let code = run(
        #[cfg(windows)]
        detached,
    )
    .unwrap_or_else(|e| {
        #[cfg(windows)]
        if detached {
            windows::report(e.as_ref());
            return 1;
        }
        let _ = writeln!(io::stderr(), "Portable client: {e}");
        1
    });
    std::process::exit(code);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_text_switches_open_a_console() {
        let prints = |args: &[&str]| prints(&args.iter().map(Into::into).collect::<Vec<_>>());
        for args in [
            &["--terminal"][..],
            &["--terminal", "host", "23"],
            &["--rollback"],
            &["-h"],
        ] {
            assert!(prints(args), "{args:?}");
        }
        for args in [&[][..], &["telnet://example.org"], &["--home", "--terminal"]] {
            assert!(!prints(args), "{args:?}");
        }
    }

    #[test]
    fn moved_pack_resolves_both_launch_modes_under_its_new_root() -> Result<()> {
        let parent = tempfile::tempdir()?;
        let original = parent.path().join("Old location");
        let release = version(&original, 3);
        fs::create_dir_all(&release)?;
        for name in ["mist-client", "mist-desktop"] {
            fs::write(release.join(executable(name)), "fixture")?;
        }
        State {
            current: 3,
            previous: None,
            highest: 3,
        }
        .save(&original)?;
        let root = parent.path().join("海 Harbour");
        fs::rename(&original, &root)?;
        let state = State::read(&root)?;
        let data = root.join("data");
        for (terminal, name) in [(true, "mist-client"), (false, "mist-desktop")] {
            let child = command(&root, state, terminal)?;
            assert_eq!(
                child.get_program(),
                version(&root, 3).join(executable(name)).as_os_str()
            );
            assert_eq!(child.get_current_dir(), Some(data.as_path()));
            for (key, path) in [
                ("MUD_CLIENT", version(&root, 3).join(executable("mist-client"))),
                ("MUD_PORTABLE_DATA", data.clone()),
                ("APPDATA", data.join("config")),
                ("LOCALAPPDATA", data.join("local")),
                ("USERPROFILE", data.join("home")),
                ("TEMP", data.join("tmp")),
            ] {
                assert!(child.get_envs().any(|(k, v)| k == key && v == Some(path.as_os_str())));
            }
        }
        #[cfg(windows)]
        for role in ["launcher", "game"] {
            assert!(data.join("webview").join(role).is_dir());
        }
        Ok(())
    }

    #[test]
    fn a_single_web_link_starts_like_a_double_click() {
        for (args, expected) in [
            (&[][..], true),
            (&["telnet://game.example:4000"], true),
            (&["TELNET:"], true),
            (&["telnet://game.example", "--command"], false),
            (&["--update"], false),
            (&["game.example"], false),
        ] {
            let args: Vec<_> = args.iter().map(std::ffi::OsString::from).collect();
            assert_eq!(from_desktop(&args), expected, "{args:?}");
        }
    }

    #[cfg(not(windows))]
    #[test]
    fn the_launcher_learns_the_folders_of_the_player() -> Result<()> {
        let root = tempfile::tempdir()?;
        let release = version(root.path(), 1);
        fs::create_dir_all(&release)?;
        for name in ["mist-client", "mist-desktop"] {
            fs::write(release.join(executable(name)), "fixture")?;
        }
        let state = State {
            current: 1,
            previous: None,
            highest: 1,
        };
        let child = command(root.path(), state, false)?;
        let env: std::collections::BTreeMap<_, _> = child.get_envs().collect();
        for (own, var) in [
            ("MIST_USER_HOME", "HOME"),
            ("MIST_USER_DATA", "XDG_DATA_HOME"),
            ("MIST_USER_CONFIG", "XDG_CONFIG_HOME"),
        ] {
            // Unset ones are cleared, so that an outer M*st does not leak its own.
            assert_eq!(env[std::ffi::OsStr::new(own)], env::var_os(var).as_deref(), "{own}");
        }
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn state_save_tolerates_a_short_windows_sharing_violation() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let root = tempfile::tempdir()?;
        let initial = State {
            current: 1,
            previous: None,
            highest: 1,
        };
        initial.save(root.path())?;
        let reader = fs::OpenOptions::new()
            .read(true)
            .share_mode(3)
            .open(root.path().join("active.json"))?;
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(60));
            drop(reader);
        });
        let next = State {
            current: 2,
            previous: Some(1),
            highest: 2,
        };
        next.save(root.path())?;
        release.join().unwrap();
        assert_eq!(State::read(root.path())?, next);
        Ok(())
    }
}
