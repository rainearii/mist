//! Live recording belongs to the game connection, not the Lua VM.
pub(crate) mod privacy;
use super::replay::Recorder;
use serde::Serialize;
use std::{
    io,
    path::{Path, PathBuf},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Default, Serialize)]
pub struct View {
    revision: u64,
    active: bool,
    path: Option<String>,
    bytes: u64,
    error: Option<String>,
}

/// The recording of one game connection, at most one file at a time.
pub struct Capture {
    home: PathBuf,
    reconnect: Option<PathBuf>,
    writer: Option<Recorder>,
    state: View,
    privacy: privacy::Filter,
}

impl Capture {
    pub fn new(home: &Path, path: Option<&Path>) -> io::Result<Self> {
        let mut capture = Self {
            home: std::path::absolute(home)?,
            reconnect: path.map(Path::to_owned),
            writer: None,
            privacy: privacy::Filter::default(),
            state: View::default(),
        };
        if let Some(path) = path {
            capture.begin(Recorder::create(path, 0)?);
        }
        Ok(capture)
    }

    fn begin(&mut self, writer: Recorder) {
        self.state = View {
            revision: self.state.revision + 1,
            active: true,
            path: Some(writer.path.to_string_lossy().into_owned()),
            ..Default::default()
        };
        self.writer = Some(writer);
    }

    /// Starts a new privacy filter and restarts the clock.
    pub fn connected(&mut self) {
        self.privacy = privacy::Filter::default();
        if let Some(writer) = &mut self.writer {
            writer.start();
        }
    }

    fn fail(&mut self, operation: &str, error: io::Error) {
        self.privacy.stop();
        self.writer = None;
        self.state.active = false;
        self.state.revision += 1;
        let message = format!("{operation}. {error}");
        eprintln!("{message}");
        self.state.error = Some(message);
    }

    /// The game may echo a password on its next line.
    pub fn hide_line(&mut self) {
        self.privacy.hide_line();
    }

    /// Filters before writing. A failed write stops the recording.
    pub fn append(&mut self, bytes: &[u8]) {
        let filtered = self.privacy.feed(bytes, self.writer.is_some());
        if let Some(writer) = &mut self.writer {
            if let Err(error) = writer.append(&filtered, Instant::now()) {
                self.fail("Recording stopped", error);
            } else {
                self.state.bytes = writer.written;
            }
        }
    }

    pub fn disconnect(&mut self) {
        self.state.revision += 1;
        self.state.active = false;
        self.privacy.stop();
        self.writer = None;
    }

    /// Starts the next numbered file, only for a recording asked for on the command line.
    pub fn reconnect(&mut self, attempt: usize) {
        if let Some(path) = &self.reconnect {
            match Recorder::create(path, attempt) {
                Ok(writer) => self.begin(writer),
                Err(error) => self.fail("Could not record reconnect", error),
            }
        }
    }

    fn create(&self) -> io::Result<Recorder> {
        // A single generated component below the configured profile directory.
        // Never accept browser-supplied paths or overwrite a previous file.
        std::fs::create_dir_all(&self.home)?;
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let id = getrandom::u64().map_err(|e| io::Error::other(e.to_string()))?;
        Recorder::create(&self.home.join(format!("replay-{now}-{id:016x}.dat")), 0)
    }

    /// Ignored if the revision is stale.
    pub fn request(&mut self, revision: u64, start: bool) {
        if revision != self.state.revision || start == self.state.active {
            return;
        }
        // A manual stop also cancels any CLI-requested automatic reconnect files.
        self.reconnect = None;
        if start {
            match self.create() {
                Ok(writer) => self.begin(writer),
                Err(error) => self.fail("Cannot start recording", error),
            }
        } else {
            self.disconnect();
        }
    }

    pub fn view(&self) -> View {
        self.state.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn starting_or_restarting_mid_frame_never_records_the_tail() {
        let home = tempfile::tempdir().unwrap();
        let mut capture = Capture::new(home.path(), None).unwrap();
        capture.append(b"\xff\xfa\xc9Char.Login");
        capture.request(0, true);
        capture.append(b" hidden\xff\xf0hello\xff\xfa\xc9Room.Info ");
        let first = capture.state.path.clone().unwrap();
        capture.request(1, false);
        capture.request(2, true);
        capture.append(b"{}\xff\xf0\xff\xfb\x01");
        capture.append(b"hidden");
        capture.request(3, false);
        capture.append(b"hidden");
        capture.request(4, true);
        capture.append(b"hidden\xff\xfc\x01world");
        let last = capture.state.path.clone().unwrap();
        capture.disconnect();
        assert_eq!(&std::fs::read(first).unwrap()[8..], b"hello");
        assert_eq!(&std::fs::read(last).unwrap()[8..], b"world");
    }

    #[test]
    fn manual_stop_is_final_and_old_controls_cannot_restart_recording() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("voyage.dat");
        let mut recorder = Capture::new(home.path(), Some(&path)).unwrap();
        recorder.append(b"first");
        assert_eq!(recorder.state.bytes, 13);
        recorder.request(1, false);
        recorder.request(1, true);
        recorder.reconnect(1);
        assert!(!recorder.state.active);
        assert!(!path.with_extension("dat.1").exists());
        let revision = recorder.state.revision;
        recorder.request(revision, true);
        recorder.request(revision, false);
        assert!(recorder.state.active);
        let generated = Path::new(recorder.state.path.as_ref().unwrap());
        assert_eq!(generated.parent().unwrap(), home.path());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(generated.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
        recorder.disconnect();
        recorder.reconnect(1);
        assert!(!recorder.state.active);
    }

    #[test]
    fn write_failure_and_invalid_directory_are_visible() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("voyage.dat");
        let mut recorder = Capture::new(&path, Some(&path)).unwrap();
        recorder.append(&vec![0; 1024 * 1024 + 1]);
        assert!(!recorder.state.active);
        assert!(recorder.state.error.as_deref().unwrap().contains("limit"));
        recorder.request(recorder.state.revision, true);
        assert!(!recorder.state.active);
        assert!(recorder.state.error.as_deref().unwrap().contains("Cannot start"));
    }
}
