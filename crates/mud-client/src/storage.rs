//! Explicitly trusted automation and package list files. Lua can change the working directory,
//! so resolve the caller's path before running any scripts.
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

const LIMIT: usize = 8 * 1024 * 1024;

/// A file and the bytes it held when loaded. Writes are refused if it changed since.
pub struct Storage {
    limit: usize,
    path: PathBuf,
    saved: Option<Vec<u8>>,
    pub(super) failing: Option<crate::rules_save::Failing>,
    /// The page that waits until its rules are on the disk.
    pub(super) page: Option<crate::edit_automation::Answer>,
    running: Option<Running>,
    done: Option<Done>,
}

/// How a save ended, with a warning to show if only its backup failed.
pub(super) type Done = io::Result<Option<String>>;

/// A save whose slow part is on another thread. A disk can take seconds to
/// confirm a write, and the game connection must not wait for it.
struct Running {
    result: mpsc::Receiver<Done>,
    previous: Option<Vec<u8>>,
}

static RUNNING: AtomicUsize = AtomicUsize::new(0);

struct Counted;

impl Counted {
    fn new() -> Self {
        RUNNING.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// For an end without the usual exit: lets the saves that already run finish.
pub(super) fn wait_for_saves(most: Duration) {
    let end = Instant::now() + most;
    while RUNNING.load(Ordering::SeqCst) != 0 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// How a test makes the disk slow or broken for the saves of its thread.
#[derive(Clone, Copy, Default)]
pub(super) struct Disk {
    #[cfg(test)]
    pub slow: Duration,
    #[cfg(test)]
    pub broken: bool,
    /// How many tries find the file held open by another program.
    #[cfg(test)]
    pub held: u32,
}

#[cfg(test)]
thread_local!(pub(super) static DISK: std::cell::Cell<Disk> = const { std::cell::Cell::new(Disk { slow: Duration::ZERO, broken: false, held: 0 }) });

impl Disk {
    pub(super) fn now() -> Self {
        #[cfg(test)]
        return DISK.get();
        #[cfg(not(test))]
        Self {}
    }

    /// Waits until the file is on the disk.
    pub(super) fn sync(self, file: &File) -> io::Result<()> {
        #[cfg(test)]
        {
            std::thread::sleep(self.slow);
            if self.broken {
                return Err(io::Error::other("the disk is broken"));
            }
        }
        file.sync_all()
    }

    fn replace(
        self,
        file: tempfile::NamedTempFile,
        path: &Path,
        _attempt: u32,
    ) -> Result<File, tempfile::PersistError> {
        #[cfg(test)]
        if _attempt <= self.held {
            let error = io::Error::from_raw_os_error(5);
            return Err(tempfile::PersistError { error, file });
        }
        file.persist(path)
    }
}

/// How often a save tries to put its file in place.
const TRIES: u32 = 3;

/// Whether Windows refuses because another program, such as a virus scanner or
/// a backup, has the file open: access denied, sharing or lock violation.
fn in_use(error: &io::Error) -> bool {
    cfg!(any(windows, test)) && matches!(error.raw_os_error(), Some(5 | 32 | 33))
}

/// Tries again for 0.4 seconds while another program has the file open.
pub(crate) fn while_in_use<T>(mut change: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for wait in [100, 300] {
        match change() {
            Err(error) if in_use(&error) => std::thread::sleep(Duration::from_millis(wait)),
            result => return result,
        }
    }
    change()
}

/// A finished copy of the new bytes beside the file it replaces.
struct Next {
    file: tempfile::NamedTempFile,
    path: PathBuf,
    limit: usize,
    disk: Disk,
    /// Dropped last, so that no other client writes before the file is in place.
    _locks: (WriteLock, Option<WriteLock>),
}

impl Next {
    fn publish<T>(mut self, previous: Option<&[u8]>, before: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
        self.disk.sync(self.file.as_file())?;
        self.unchanged(previous)?;
        let result = before()?;
        for attempt in 1.. {
            let put = if previous.is_some() {
                self.disk.replace(self.file, &self.path, attempt)
            } else {
                publish_new(self.file, &self.path)
            };
            match put {
                Ok(_) => break,
                Err(e) if attempt < TRIES && in_use(&e.error) => self.file = e.file,
                Err(e) => return Err(e.error),
            }
            // Short, because some saves are waited for: 0.4 seconds in all.
            std::thread::sleep(Duration::from_millis(if attempt == 1 { 100 } else { 300 }));
            // That program may have written the file meanwhile.
            self.unchanged(previous)?;
        }
        Ok(result)
    }

    fn unchanged(&self, previous: Option<&[u8]>) -> io::Result<()> {
        if read(&self.path, self.limit)?.as_deref() != previous {
            return Err(changed_since());
        }
        Ok(())
    }
}

fn changed_since() -> io::Error {
    io::Error::other("profile file changed since loading, refusing to overwrite it")
}

// A child spawned by another thread may hold a duplicate descriptor until
// exec. Release our lock explicitly at the end of the critical section so
// a subsequent save does not wait for every copy of the handle to close.
struct WriteLock(File);

/// Hold `file` against other clients that share this profile. A web page has
/// no file locks, and its storage belongs to that one page.
pub(super) fn claim(file: &File) -> io::Result<()> {
    if cfg!(target_os = "emscripten") {
        return Ok(());
    }
    file.try_lock().map_err(io::Error::from)
}

/// Whether the client that claimed `file` is gone. Without locks nobody can
/// tell, so a web page leaves the file alone.
pub(super) fn abandoned(file: &File) -> bool {
    !cfg!(target_os = "emscripten") && file.try_lock().is_ok()
}

/// Put a finished file in place unless something is already there. A web
/// page's storage has no hard links, but only this client writes to it.
pub(super) fn publish_new(file: tempfile::NamedTempFile, path: &Path) -> Result<File, tempfile::PersistError> {
    if !cfg!(target_os = "emscripten") {
        return file.persist_noclobber(path);
    }
    if path.symlink_metadata().is_ok() {
        return Err(tempfile::PersistError {
            error: io::ErrorKind::AlreadyExists.into(),
            file,
        });
    }
    file.persist(path)
}

impl Drop for WriteLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

fn check_size(size: u64, limit: usize) -> io::Result<()> {
    if size > limit as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("profile file exceeds {} MiB", limit / (1024 * 1024)),
        ));
    }
    Ok(())
}

// Check before opening to avoid blocking on special files. On Unix, also
// refuse a symlink or FIFO substituted between the check and the open.
pub(super) fn regular(path: &Path, lock: bool) -> io::Result<File> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected a regular file, not a link or device",
        )
    };
    match path.symlink_metadata() {
        Ok(meta) if !meta.is_file() => return Err(invalid()),
        Err(e) if lock && e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
        _ => {}
    }
    let mut options = OpenOptions::new();
    options.read(true).write(lock).create(lock);
    #[cfg(unix)]
    {
        use rustix::fs::OFlags;
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }
    let file = options.open(path)?;
    if !file.metadata()?.is_file() {
        return Err(invalid());
    }
    Ok(file)
}

/// None if the file is missing. A file above the limit is an error.
pub(super) fn read(path: &Path, limit: usize) -> io::Result<Option<Vec<u8>>> {
    let file = match regular(path, false) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    check_size(file.metadata()?.len(), limit)?;
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    check_size(bytes.len() as u64, limit)?;
    Ok(Some(bytes))
}

impl Storage {
    /// Reads at most 8 MiB. A missing file is fine.
    pub fn open(path: &Path) -> io::Result<Self> {
        Self::open_bounded(path, LIMIT)
    }
    // Escaped XML and repeated element names can exceed the snapshot
    // budget. Keep the ordinary profile readers at their existing limit.
    pub(super) fn open_xml(path: &Path) -> io::Result<Self> {
        Self::open_bounded(path, 64 * 1024 * 1024)
    }
    fn open_bounded(path: &Path, limit: usize) -> io::Result<Self> {
        let path = std::path::absolute(path)?;
        if path.file_name().is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a profile filename",
            ));
        }
        let saved = read(&path, limit)?;
        Ok(Self {
            path,
            saved,
            limit,
            failing: None,
            page: None,
            running: None,
            done: None,
        })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    /// Whether the file now holds something other than this client loaded or
    /// saved. A file that is gone has nothing to lose, so it is written anew.
    pub(super) fn changed(&mut self) -> io::Result<bool> {
        self.settle();
        let now = read(&self.path, self.limit)?;
        if now.is_none() {
            self.saved = None;
        }
        Ok(now != self.saved)
    }

    /// `NAME.LABEL.EXT` beside this file, numbered from the second one.
    fn beside(&self, label: &str, number: u32) -> PathBuf {
        let mut name = self.path.file_stem().unwrap_or_default().to_owned();
        name.push(format!(".{label}"));
        if number > 1 {
            name.push(format!("-{number}"));
        }
        if let Some(extension) = self.path.extension() {
            name.push(".");
            name.push(extension);
        }
        self.path.with_file_name(name)
    }

    /// Later saves go to a new file, named as in [`Self::copy_aside`].
    pub(super) fn divert(&mut self, label: &str) -> io::Result<()> {
        self.settle();
        self.path = (1..1000)
            .map(|number| self.beside(label, number))
            .find(|path| {
                path.symlink_metadata()
                    .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
            })
            .ok_or(io::ErrorKind::AlreadyExists)?;
        self.saved = None;
        Ok(())
    }

    /// Copies the loaded bytes to a new file beside this one, `NAME.LABEL.EXT`,
    /// numbered if that name is taken. An equal copy is used again.
    pub(super) fn copy_aside(&self, label: &str) -> io::Result<PathBuf> {
        let (_lock, parent) = self.lock()?;
        let bytes = self.contents().ok_or(io::ErrorKind::NotFound)?;
        if read(&self.path, self.limit)?.as_deref() != Some(bytes) {
            return Err(io::Error::other("the file changed since loading"));
        }
        let mut next = tempfile::NamedTempFile::new_in(parent)?;
        next.write_all(bytes)?;
        Disk::now().sync(next.as_file())?;
        for number in 1..1000 {
            let path = self.beside(label, number);
            match publish_new(next, &path) {
                Ok(_) => return Ok(path),
                Err(e) if e.error.kind() == io::ErrorKind::AlreadyExists => next = e.file,
                Err(e) => return Err(e.error),
            }
            if read(&path, self.limit).is_ok_and(|old| old.as_deref() == Some(bytes)) {
                return Ok(path);
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    /// What the file holds, or will hold once a running save is done.
    pub fn contents(&self) -> Option<&[u8]> {
        self.saved.as_deref()
    }

    fn lock(&self) -> io::Result<(WriteLock, &Path)> {
        let parent = self.path.parent().expect("absolute path with filename");
        fs::create_dir_all(parent)?;

        // Lock a stable sibling. The data file's inode changes on every save.
        // Leave the sibling in place so waiters always lock the same inode.
        let mut name = OsString::from(".");
        name.push(self.path.file_name().unwrap());
        name.push(".lock");
        let lock = regular(&parent.join(name), true)?;
        claim(&lock)?;
        Ok((WriteLock(lock), parent))
    }

    pub fn remove(&mut self) -> io::Result<()> {
        self.settle();
        if self.saved.is_none() {
            return Ok(());
        }
        let (_lock, _) = self.lock()?;
        if read(&self.path, self.limit)? != self.saved {
            return Err(io::Error::other(
                "profile file changed since loading, refusing to remove it",
            ));
        }
        fs::remove_file(&self.path)?;
        self.saved = None;
        Ok(())
    }

    /// Writes atomically under a lock. Does nothing when the bytes are equal.
    /// Fails if the file changed since loading.
    pub fn save(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.save_after(bytes, |_| Ok(()))
    }

    // A dependent file update must share the parent's freshness check and lock.
    pub(super) fn save_after(&mut self, bytes: &[u8], update: impl FnOnce(&Self) -> io::Result<()>) -> io::Result<()> {
        check_size(bytes.len() as u64, self.limit)?;
        self.settle();
        if self.contents() != Some(bytes) {
            self.next(bytes, None)?.publish(self.contents(), || update(self))?;
            self.saved = Some(bytes.to_vec());
        }
        // These newer bytes make up for a save that failed.
        if matches!(self.done, Some(Err(_))) {
            self.done = Some(Ok(None));
        }
        Ok(())
    }

    /// Writes the new bytes beside the file. Only waiting for the disk is left.
    fn next(&self, bytes: &[u8], parent: Option<WriteLock>) -> io::Result<Next> {
        let (lock, folder) = self.lock()?;
        let mut file = tempfile::NamedTempFile::new_in(folder)?;
        file.write_all(bytes)?;
        Ok(Next {
            file,
            path: self.path.clone(),
            limit: self.limit,
            disk: Disk::now(),
            _locks: (lock, parent),
        })
    }

    /// Like [`Self::save`], but another thread waits for the disk. A file that
    /// is busy or changed is an error at once. Call [`Self::poll`] until it says
    /// how the save ended. `before` runs on that thread with the bytes that are
    /// about to be replaced, and an error of it leaves the file as it is.
    pub(super) fn save_later(
        &mut self,
        bytes: &[u8],
        before: impl FnOnce(Option<&[u8]>) -> Done + Send + 'static,
    ) -> io::Result<()> {
        self.start(bytes, None, before)
    }

    /// Like [`Self::save_later`] for a file that follows the policy in `main`,
    /// which stays locked meanwhile.
    pub(super) fn save_with(&mut self, main: &Self, bytes: &[u8]) -> io::Result<()> {
        let (lock, _) = main.lock()?;
        if read(&main.path, main.limit)? != main.saved {
            return Err(io::Error::other("history policy changed since loading"));
        }
        self.start(bytes, Some(lock), |_| Ok(None))
    }

    fn start(
        &mut self,
        bytes: &[u8],
        parent: Option<WriteLock>,
        before: impl FnOnce(Option<&[u8]>) -> Done + Send + 'static,
    ) -> io::Result<()> {
        check_size(bytes.len() as u64, self.limit)?;
        self.settle();
        if self.contents() == Some(bytes) {
            self.done = Some(Ok(None));
            return Ok(());
        }
        let next = self.next(bytes, parent)?;
        if read(&self.path, self.limit)? != self.saved {
            return Err(changed_since());
        }
        let (sender, result) = mpsc::channel();
        let previous = self.saved.clone();
        let counted = Counted::new();
        let work = move || {
            let result = next.publish(previous.as_deref(), || before(previous.as_deref()));
            drop(counted);
            let _ = sender.send(result);
        };
        // A web page has one thread, and its storage does not wait for a disk.
        if cfg!(target_os = "emscripten") {
            work();
        } else {
            std::thread::Builder::new().name("save".into()).spawn(work)?;
        }
        self.done = None;
        self.running = Some(Running {
            result,
            previous: self.saved.replace(bytes.to_vec()),
        });
        Ok(())
    }

    /// Whether [`Self::poll`] still has to tell how a save ended.
    pub(super) fn saving(&self) -> bool {
        self.running.is_some() || self.done.is_some()
    }

    /// How the last [`Self::save_later`] ended, once. It never waits.
    pub(super) fn poll(&mut self) -> Option<Done> {
        if let Some(running) = &self.running {
            match running.result.try_recv() {
                Ok(done) => self.end(done),
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => self.end(Err(stopped())),
            }
        }
        self.done.take()
    }

    /// Waits for a running save. [`Self::poll`] then tells how it ended.
    pub(super) fn settle(&mut self) {
        if let Some(running) = &self.running {
            let done = running.result.recv().unwrap_or_else(|_| Err(stopped()));
            self.end(done);
        }
    }

    fn end(&mut self, done: Done) {
        if let Some(running) = self.running.take() {
            if done.is_err() {
                self.saved = running.previous;
            }
        }
        self.done = Some(done);
    }
}

fn stopped() -> io::Error {
    io::Error::other("the save stopped")
}

impl Drop for Storage {
    fn drop(&mut self) {
        self.settle();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_size_budget_is_separate_from_ordinary_snapshots() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("large.xml");
        let bytes = vec![b'x'; LIMIT + 1];
        Storage::open_xml(&file).unwrap().save(&bytes).unwrap();
        assert!(Storage::open(&file).is_err());
        let mut xml = Storage::open_xml(&file).unwrap();
        assert_eq!(xml.contents(), Some(bytes.as_slice()));
        xml.save(b"replacement").unwrap();
        assert_eq!(fs::read(file).unwrap(), b"replacement");
    }
    #[test]
    fn creates_on_demand_and_reloads_after_multiple_saves() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("profile/actions.json");
        let mut store = Storage::open(&path).unwrap();
        assert!(store.contents().is_none());
        assert!(!path.parent().unwrap().exists());
        store.save(b"one").unwrap();
        store.save(b"two").unwrap();
        assert_eq!(Storage::open(&path).unwrap().contents().unwrap(), b"two");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
    }

    #[test]
    fn stale_sessions_never_overwrite_changes_or_deletions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("actions.json");
        let mut first = Storage::open(&path).unwrap();
        let mut other = Storage::open(&path).unwrap();
        first.save(b"one").unwrap();
        assert!(other.save(b"two").is_err());
        let mut other = Storage::open(&path).unwrap();
        other.save(b"three").unwrap();
        first.save(b"one").unwrap(); // unchanged, no write
        assert!(first.save(b"four").is_err());
        assert!(first.remove().is_err());
        assert_eq!(fs::read(&path).unwrap(), b"three");
        fs::remove_file(&path).unwrap();
        assert!(other.save(b"five").is_err());
        assert!(!path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn releasing_a_write_lock_does_not_wait_for_duplicate_descriptors() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        let mut store = Storage::open(&path).unwrap();
        let (guard, _) = store.lock().unwrap();
        let duplicate = guard.0.try_clone().unwrap();
        assert!(store.save(b"busy").is_err());
        drop(guard);
        store.save(b"ready").unwrap();
        assert_eq!(fs::read(path).unwrap(), b"ready");
        drop(duplicate);
    }

    fn held(tries: u32) {
        DISK.set(Disk {
            held: tries,
            ..Disk::default()
        });
    }

    #[test]
    fn a_save_tries_three_times_while_another_program_holds_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        let mut store = Storage::open(&path).unwrap();
        store.save(b"one").unwrap();
        held(2);
        store.save(b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        store.save_later(b"three", |_| Ok(None)).unwrap();
        store.settle();
        assert!(matches!(store.poll(), Some(Ok(None))));
        assert_eq!(fs::read(&path).unwrap(), b"three");
        // Held for longer: the save fails, and the old file stays as it is.
        held(3);
        assert_eq!(store.save(b"four").unwrap_err().raw_os_error(), Some(5));
        assert_eq!(fs::read(&path).unwrap(), b"three");
        assert_eq!(store.contents(), Some(b"three".as_slice()));
        held(0);
        store.save(b"four").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"four");
        // No temporary files are left: only the history and its lock.
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn a_file_changed_between_two_tries_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        let mut store = Storage::open(&path).unwrap();
        store.save(b"one").unwrap();
        held(1);
        // `save_after` looks at the file first, so this lands before the retry.
        let error = store.save_after(b"two", |_| fs::write(&path, b"other")).unwrap_err();
        assert_eq!(error.to_string(), changed_since().to_string());
        assert_eq!(fs::read(&path).unwrap(), b"other");
    }

    #[cfg(windows)]
    #[test]
    fn a_file_that_windows_reports_as_open_is_saved_once_it_is_closed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        let mut store = Storage::open(&path).unwrap();
        store.save(b"one").unwrap();
        let other = File::open(&path).unwrap();
        assert!(in_use(&store.save(b"two").unwrap_err()));
        let closes = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            drop(other);
        });
        store.save(b"two").unwrap();
        closes.join().unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
    }

    #[test]
    fn competing_writer_is_rejected_until_the_lock_is_released() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("actions.json");
        let mut store = Storage::open(&path).unwrap();
        let lock = regular(&dir.path().join(".actions.json.lock"), true).unwrap();
        lock.try_lock().unwrap();
        let lock = WriteLock(lock);
        assert!(store.save(b"busy").is_err());
        assert!(!path.exists());
        drop(lock);
        store.save(b"ready").unwrap();
        assert_eq!(fs::read(path).unwrap(), b"ready");
    }

    #[test]
    fn rejects_oversized_files_and_directories() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Storage::open(dir.path()).is_err());
        let path = dir.path().join("actions.json");
        let mut store = Storage::open(&path).unwrap();
        assert!(store.save(&vec![0; LIMIT + 1]).is_err());
        assert!(!path.exists());
        File::create(&path).unwrap().set_len(LIMIT as u64 + 1).unwrap();
        assert!(Storage::open(&path).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn links_are_rejected_for_data_and_lock() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("actions.json");
        let target = dir.path().join("elsewhere");
        let mut store = Storage::open(&path).unwrap();
        symlink(&target, &path).unwrap();
        assert!(Storage::open(&path).is_err());
        assert!(store.save(b"data").is_err());
        fs::remove_file(&path).unwrap();
        let lock = dir.path().join(".actions.json.lock");
        fs::remove_file(&lock).unwrap();
        symlink(&target, lock).unwrap();
        assert!(store.save(b"data").is_err());
        assert!(!target.exists());
    }
}
