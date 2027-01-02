//! Live tab sessions share the launcher's profile relay, including during SSH startup.
use super::relay;
use crate::Session;
use std::{
    io::{self, BufRead, BufReader},
    panic::{catch_unwind, AssertUnwindSafe},
    process::{ChildStderr, Command, Stdio},
    sync::{
        mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender},
        OnceLock,
    },
    thread,
    time::Duration,
};

/// What a tab's client process reports to the launcher.
pub enum Event {
    Ready(tauri::Url),
    Focus,
    Status(u8),
    /// Whether the game has texts that are not saved.
    Unsaved(bool),
    Resize((i32, i32)),
    /// True only for a successful exit after the console opened.
    Exit(bool),
}

/// Keeps a tab's client alive. Dropping it stops the client.
pub struct Handle {
    session: Session,
}

// The owner holds the tab layout lock, so the client gets its time to save
// on another thread. The monitor reports when it has gone.
impl Drop for Handle {
    fn drop(&mut self) {
        let session = self.session.clone();
        if thread::Builder::new().spawn(move || session.stop()).is_err() {
            self.session.stop();
        }
    }
}

struct Monitor {
    session: Session,
    name: String,
    relay_key: String,
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.session.stop();
        relay::detach(&self.name, &self.relay_key);
    }
}

/// Starts the client of one tab. `callback` runs on a monitor thread, and `Exit` is its last event.
pub fn start(
    mut cmd: Command,
    name: String,
    asks: bool,
    callback: impl Fn(Event) + Send + Sync + 'static,
) -> Result<Handle, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    cmd.env("MUD_DESKTOP_TAB", "1")
        .env("MUD_DESKTOP_RESIZE_KEY", &key)
        .stderr(Stdio::piped());
    #[cfg(any(target_os = "linux", windows))]
    cmd.env("MUD_DESKTOP_DIALOG_PID", std::process::id().to_string());

    let (mut child, relay_key) = relay::spawn(cmd, name.clone(), asks).map_err(|e| e.to_string())?;
    let stderr = child.stderr.take();
    let session = Session::new(child);
    let console = session.console.clone();
    let monitor = Monitor {
        session: session.clone(),
        name,
        relay_key,
    };
    let stderr = stderr.ok_or("Missing game host diagnostic pipe.")?;
    let (tx, rx) = sync_channel(32);
    let monitor_key = monitor.relay_key.clone();
    thread::Builder::new()
        .spawn(move || {
            if read_events(stderr, &key, &monitor_key, &console, &tx).is_err() {
                let _ = tx.send(Err(()));
            }
        })
        .map_err(|e| e.to_string())?;
    thread::Builder::new()
        .spawn(move || {
            let ok = catch_unwind(AssertUnwindSafe(|| monitor.run(rx, &callback))).unwrap_or(false);
            // Release the profile before notifying the launcher, which may reopen it.
            drop(monitor);
            let _ = catch_unwind(AssertUnwindSafe(|| callback(Event::Exit(ok))));
        })
        .map_err(|e| e.to_string())?;
    Ok(Handle { session })
}

impl Monitor {
    fn run(&self, rx: Receiver<Result<Event, ()>>, callback: &impl Fn(Event)) -> bool {
        let mut ready = false;
        loop {
            // The end of its output tells that the client is gone. Looking is only for a client whose
            // output a descendant keeps open, so it can be rare: each look wakes this process.
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(Ok(event)) => {
                    ready |= matches!(event, Event::Ready(_));
                    callback(event);
                }
                Ok(Err(())) => return false,
                Err(RecvTimeoutError::Disconnected) if !ready => return false,
                Err(RecvTimeoutError::Disconnected) => thread::sleep(Duration::from_millis(100)),
                Err(RecvTimeoutError::Timeout) => {}
            }
            match self.session.child.lock().unwrap().try_wait() {
                Ok(Some(status)) => return ready && status.success(),
                Ok(None) => {}
                Err(_) => return false,
            }
        }
    }
}

fn read_events(
    stderr: ChildStderr,
    key: &str,
    relay_key: &str,
    console: &OnceLock<tauri::Url>,
    tx: &SyncSender<Result<Event, ()>>,
) -> io::Result<()> {
    let mut token = None::<String>;
    for bytes in BufReader::new(stderr).split(b'\n') {
        let bytes = bytes?;
        let text = String::from_utf8_lossy(&bytes);
        let line = text.trim_end_matches('\r');
        let event = if token.is_none() && line.starts_with("Console:") {
            let url = crate::console_url(line).ok_or_else(|| io::Error::other("invalid console address"))?;
            token = url.fragment().map(str::to_owned);
            let _ = console.set(url.clone());
            Event::Ready(url)
        } else if let Some(status) = line.strip_prefix("MudTab: ") {
            let Some((nonce, flags)) = status.split_once(' ') else {
                continue;
            };
            if nonce != key || !matches!(flags, "0" | "1" | "3" | "5" | "7") {
                continue;
            }
            Event::Status(flags.as_bytes()[0] - b'0')
        } else if let Some(unsaved) = line.strip_prefix("MudUnsaved: ") {
            match unsaved.split_once(' ') {
                Some((nonce, flag @ ("0" | "1"))) if nonce == key => Event::Unsaved(flag == "1"),
                _ => continue,
            }
        } else if token.is_some() && line.strip_prefix("MudFocus: ") == Some(key) {
            Event::Focus
        } else if let Some(delta) = token.as_ref().and_then(|_| crate::resize_delta(line, key)) {
            Event::Resize(delta)
        } else {
            if !line.contains(key) && !line.contains(relay_key) && !token.as_ref().is_some_and(|t| line.contains(t)) {
                crate::diagnostic(&mut io::stderr(), line);
            }
            continue;
        };
        if tx.send(Ok(event)).is_err() {
            break;
        }
    }
    Ok(())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::QUIT_TIME;
    use std::time::Instant;

    #[test]
    fn the_end_of_a_client_is_noticed_at_once_and_soon_if_its_output_stays_open() {
        for (script, limit) in [
            ("sleep 0.3", 700),
            // The sleeping descendant keeps the output open.
            ("sleep 3 & sleep 0.3", 1900),
        ] {
            let (tx, rx) = std::sync::mpsc::channel();
            let began = Instant::now();
            let mut cmd = Command::new("sh");
            // Without an open console the end of the output is enough.
            let ready = format!("echo 'Console: http://127.0.0.1:9/#{}' >&2; {script}", "cd".repeat(32));
            cmd.args(["-c", &ready]);
            let _tab = start(cmd, "test".into(), false, move |event| {
                let _ = tx.send(match event {
                    Event::Ready(_) => "ready",
                    Event::Exit(true) => "ended well",
                    _ => "something else",
                });
            })
            .unwrap();
            for want in ["ready", "ended well"] {
                assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), want);
            }
            let took = began.elapsed();
            assert!(took < Duration::from_millis(limit), "{script}: {took:?}");
        }
    }

    #[test]
    fn a_tab_that_closes_never_waits_for_its_client() {
        // The address accepts a connection and never answers.
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let session = Session::new(Command::new("sleep").arg("30").spawn().unwrap());
        let url = format!("http://{}/#{}", silent.local_addr().unwrap(), "cd".repeat(32));
        session.console.set(tauri::Url::parse(&url).unwrap()).unwrap();
        let began = Instant::now();
        drop(Handle {
            session: session.clone(),
        });
        assert!(began.elapsed() < Duration::from_millis(500));
        while session.running() {
            assert!(
                began.elapsed() < QUIT_TIME + Duration::from_secs(5),
                "client left running"
            );
            thread::sleep(Duration::from_millis(20));
        }
        assert!(began.elapsed() >= QUIT_TIME, "client had no time to save");
    }
}
