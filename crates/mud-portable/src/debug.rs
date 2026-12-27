//! Dedicated console process. The launcher's pipe reader keeps draining
//! diagnostics even if the user closes or pauses this console.
use std::{
    ffi::OsStr,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

/// Whether to open the console. It stays closed unless `enable-debug.txt` is next to the
/// launcher or `MUD_DEBUG_CONSOLE` is 1. The setting wins over the files, and the older
/// `disable-debug.txt` wins over `enable-debug.txt`.
fn wanted(setting: Option<&OsStr>, root: &Path) -> bool {
    match setting.and_then(OsStr::to_str) {
        Some("0") => false,
        Some("1") => true,
        _ => root.join("enable-debug.txt").is_file() && !root.join("disable-debug.txt").is_file(),
    }
}

fn line(label: &str, message: &str) -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let seconds = millis / 1000;
    let cleaned: String = message.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    format!(
        "[{:02}:{:02}:{:02}.{:03} UTC] {label} {cleaned}\r\n",
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60,
        millis % 1000
    )
}

fn visible(message: &str) -> bool {
    ![
        "Console:",
        "MudWindow:",
        "MudFocus:",
        "MudReady:",
        "Authorization: Bearer ",
        "MUD_DESKTOP_RESIZE_KEY=",
    ]
    .iter()
    .any(|tag| message.contains(tag))
        && !(message.contains("127.0.0.1:") && message.contains("/#"))
}

#[cfg(windows)]
mod native {
    use super::*;
    use std::{
        env,
        fs::OpenOptions,
        io::{self, BufRead, Write},
        os::windows::{io::AsRawHandle, process::CommandExt},
        path::PathBuf,
        process::{Child, Command, Stdio},
        sync::mpsc::{self, SyncSender},
        thread,
    };
    use windows_sys::Win32::System::Console::{SetConsoleTitleW, WriteConsoleW};

    /// The console window that shows file changes and the messages of the desktop program.
    pub struct Monitor {
        helper: Child,
        sender: SyncSender<String>,
    }

    impl Monitor {
        /// Opens the console if the player turned it on (see `wanted`), else returns None.
        pub fn start(root: &Path, args: &[std::ffi::OsString]) -> io::Result<Option<Self>> {
            if !wanted(env::var_os("MUD_DEBUG_CONSOLE").as_deref(), root) {
                return Ok(None);
            }
            const CREATE_NEW_CONSOLE: u32 = 0x10;
            let mut cmd = Command::new(env::current_exe()?);
            cmd.arg("--debug-monitor").arg(root);
            for pair in args.windows(2) {
                if pair[0] == "--home" {
                    cmd.arg(root.join("data").join(&pair[1]));
                }
            }
            let mut helper = cmd
                .creation_flags(CREATE_NEW_CONSOLE)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?;
            let mut input = helper.stdin.take().unwrap();
            let (sender, receiver) = mpsc::sync_channel::<String>(1024);
            thread::spawn(move || {
                for text in receiver {
                    if writeln!(input, "{text}").is_err() {
                        break;
                    }
                }
            });
            Ok(Some(Self { helper, sender }))
        }

        /// Queues a line. It is dropped when the console is busy, so a paused console never blocks the game.
        pub fn note(&self, text: String) {
            let _ = self.sender.try_send(text);
        }

        /// Lets another thread queue lines. As with `note`, a line may be dropped when the console is busy.
        pub fn notes(&self) -> SyncSender<String> {
            self.sender.clone()
        }

        /// Starts the desktop program, copies its messages to the console and returns its exit code.
        pub fn launch(mut self, cmd: &mut Command) -> io::Result<i32> {
            let mut desktop = cmd
                .env("MUD_DEBUG_CONSOLE_ACTIVE", "1")
                .stderr(Stdio::piped())
                .spawn()?;
            self.note(format!("Desktop started (PID {})", desktop.id()));
            let mut skipped = 0u64;
            for bytes in io::BufReader::new(desktop.stderr.take().unwrap())
                .split(b'\n')
                .map_while(Result::ok)
            {
                let text = String::from_utf8_lossy(&bytes);
                if !visible(&text) {
                    continue;
                }
                if skipped > 0
                    && self
                        .sender
                        .try_send(format!("Console busy, {skipped} diagnostic messages skipped"))
                        .is_ok()
                {
                    skipped = 0;
                }
                if self
                    .sender
                    .try_send(text.trim_end().chars().take(16384).collect())
                    .is_err()
                {
                    skipped += 1;
                }
            }
            let status = desktop.wait()?;
            self.note(format!("Desktop exited ({status})"));
            drop(self.sender);
            // Do not wait on a paused console or keep the launcher alive for it.
            let _ = self.helper.try_wait();
            Ok(status.code().unwrap_or(1))
        }
    }

    pub fn run() -> io::Result<()> {
        let title: Vec<_> = "M*st • live file changes and diagnostics\0".encode_utf16().collect();
        let console = OpenOptions::new().write(true).open("CONOUT$")?;
        // SAFETY: the title is NUL terminated and kept alive during the call.
        unsafe {
            SetConsoleTitleW(title.as_ptr());
        }
        let (sender, receiver) = mpsc::sync_channel::<String>(8192);
        thread::spawn(move || {
            for message in receiver {
                let text: Vec<_> = message.encode_utf16().collect();
                let mut written = 0;
                // SAFETY: console owns the handle, text and the count outlive this call.
                if unsafe {
                    WriteConsoleW(
                        console.as_raw_handle(),
                        text.as_ptr(),
                        text.len() as u32,
                        &mut written,
                        std::ptr::null(),
                    )
                } == 0
                {
                    break;
                }
            }
        });
        let _ = sender.send(line(
            "INFO",
            "Close this window to stop viewing diagnostics. No log is saved.",
        ));
        let mut roots = Vec::<PathBuf>::new();
        for root in env::args_os().skip(2).map(PathBuf::from) {
            let root = root.canonicalize().unwrap_or(root);
            if roots.iter().any(|p| root.starts_with(p)) {
                continue;
            }
            let prefix = format!("FS{}", roots.len() + 1);
            roots.push(root.clone());
            let tx = sender.clone();
            thread::spawn(move || {
                let _ = tx.send(line(&prefix, &format!("Watching {}", root.display())));
                crate::reconcile::run(root, move |s| {
                    let _ = tx.send(line(&prefix, s));
                });
            });
        }
        for message in io::stdin().lock().lines() {
            let message = message?;
            if visible(&message) && sender.send(line("APP", &message)).is_err() {
                break;
            }
        }
        thread::sleep(std::time::Duration::from_millis(200));
        Ok(())
    }
}

#[cfg(windows)]
pub use native::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_console_stays_closed_until_the_player_turns_it_on() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let on = |setting: &str| wanted((!setting.is_empty()).then(|| OsStr::new(setting)), root);
        assert_eq!(["", "0", "1", "yes"].map(on), [false, false, true, false]);
        std::fs::write(root.join("enable-debug.txt"), "").unwrap();
        assert_eq!(["", "0", "1"].map(on), [true, false, true]);
        std::fs::write(root.join("disable-debug.txt"), "").unwrap();
        assert_eq!(["", "0", "1"].map(on), [false, false, true]);
    }

    #[test]
    fn keep_diagnostics_but_hide_control_messages_and_escape_controls() {
        for private in [
            "Console: http://localhost/",
            "x MudFocus: key",
            "x MudReady: key",
            "MudWindow: key 1 1",
            "open http://127.0.0.1:9090/#secret",
            "Authorization: Bearer abc",
        ] {
            assert!(!visible(private));
        }
        assert!(visible("Lua debug: ready"));
        let record = line("FS1", "modified 中文\nX\x1b[2J");
        assert!(record.contains(" UTC] FS1 modified 中文 X [2J"));
        assert_eq!(record.lines().count(), 1);
    }
}
