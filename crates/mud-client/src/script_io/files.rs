//! Poll in a worker so network-mounted profile directories cannot stall
//! the game loop. Keep watching the path across editor rename operations.
use super::*;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};
use tokio::sync::watch;

#[derive(Clone, PartialEq)]
struct Stamp {
    modified: Option<SystemTime>,
    size: u64,
    directory: bool,
    #[cfg(unix)]
    inode: u64,
}

fn stamp(path: &Path) -> Option<Stamp> {
    let m = fs::metadata(path).ok()?;
    Some(Stamp {
        modified: m.modified().ok(),
        size: m.len(),
        directory: m.is_dir(),
        #[cfg(unix)]
        inode: std::os::unix::fs::MetadataExt::ino(&m),
    })
}

#[derive(Clone)]
struct Entry {
    id: u64,
    path: PathBuf,
    initial: Stamp,
}

type List = BTreeMap<String, Entry>;
pub(crate) type Watches = Rc<RefCell<Registry>>;
/// Watched paths, at most 128.
pub(crate) struct Registry {
    entries: watch::Sender<List>,
    next: u64,
}
impl Registry {
    pub(crate) fn watching(&self, name: &str) -> bool {
        self.entries.borrow().contains_key(name)
    }
    pub(crate) fn remove(&self, name: &str) -> bool {
        self.entries.send_if_modified(|paths| paths.remove(name).is_some())
    }
    pub(crate) fn watch(&mut self, name: String, path: PathBuf) -> Result<(), &'static str> {
        if !self.watching(&name) && self.entries.borrow().len() >= 128 {
            return Err("maximum of 128 paths already watched");
        }
        let initial = stamp(&path).ok_or("path does not exist")?;
        self.next += 1;
        self.entries.send_modify(|paths| {
            paths.insert(
                name,
                Entry {
                    id: self.next,
                    path,
                    initial,
                },
            );
        });
        Ok(())
    }
    /// False for an event from an earlier watch of the same name.
    pub(super) fn contains(&self, name: &str, id: u64) -> bool {
        self.entries.borrow().get(name).is_some_and(|e| e.id == id)
    }
}

pub(super) fn register(r: &Registrar, tx: mpsc::Sender<Completion>) -> mlua::Result<Watches> {
    let watches = registry(tx, false);
    r.add("addFileWatch", &watches, |lua, s, a| {
        let name = a.string(1, "path")?;
        if s.watching(&name) {
            return ret(lua, false);
        }
        let Ok(path) = std::path::absolute(&name) else {
            return warn(lua, "invalid path");
        };
        match s.watch(name, path) {
            Ok(()) => ret(lua, true),
            Err(reason) => warn(lua, reason),
        }
    })?;
    r.add("removeFileWatch", &watches, |lua, s, a| {
        let name = a.string(1, "path")?;
        let removed = s.remove(&name);
        ret(lua, removed)
    })?;

    Ok(watches)
}

pub(super) fn registry(tx: mpsc::Sender<Completion>, modules: bool) -> Watches {
    let (entries, rx) = watch::channel(List::new());
    tokio::spawn(poll(rx, tx, modules));
    Rc::new(RefCell::new(Registry { entries, next: 0 }))
}

async fn poll(mut rx: watch::Receiver<List>, tx: mpsc::Sender<Completion>, modules: bool) {
    let mut seen = BTreeMap::new();
    loop {
        if rx.borrow().is_empty() {
            seen.clear();
            if rx.changed().await.is_err() {
                break;
            }
        } else {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        if rx.has_changed().is_err() {
            break;
        }
        let paths = rx.borrow_and_update().clone();
        let Ok((next, events)) = crate::blocking(move || {
            let mut next = BTreeMap::new();
            let mut events = Vec::new();
            for (name, entry) in paths {
                let before = seen.remove(&entry.id).unwrap_or(Some(entry.initial));
                let after = stamp(&entry.path);
                if before != after {
                    events.push(if modules {
                        Completion::ModuleChanged(name, entry.id)
                    } else {
                        Completion::Changed(name, entry.id)
                    });
                }
                next.insert(entry.id, after);
            }
            (next, events)
        })
        .await
        else {
            break;
        };
        seen = next;
        for event in events {
            if tx.send(event).await.is_err() {
                return;
            }
        }
    }
}
