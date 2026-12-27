//! Supplement recursive Windows notifications on filesystems that report only
//! direct children. Never follow junctions or read file contents.
use std::{
    collections::{BTreeMap, HashSet},
    fs, io,
    path::Path,
    time::SystemTime,
};

type Snapshot = BTreeMap<String, (u64, SystemTime)>;
const LIMIT: usize = 50_000;

fn snapshot(root: &Path) -> io::Result<Snapshot> {
    let mut snapshot = Snapshot::new();
    let mut pending = vec![root.to_owned()];
    let mut count = 0;
    while let Some(folder) = pending.pop() {
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound && folder != root => continue,
            Err(e) => return Err(e),
        };
        for entry in entries {
            count += 1;
            if count > LIMIT {
                return Err(io::Error::other("more than 50,000 entries"));
            }
            let entry = entry?;
            let meta = match entry.metadata() {
                Ok(meta) => meta,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
                if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    continue;
                }
            }
            let path = entry.path();
            if meta.is_dir() {
                pending.push(path);
            } else if meta.is_file() {
                let key = path.strip_prefix(root).unwrap().to_string_lossy().into_owned();
                snapshot.insert(key, (meta.len(), meta.modified()?));
            }
        }
    }
    Ok(snapshot)
}

fn compare(before: &Snapshot, after: &Snapshot, seen: &HashSet<String>, mut report: impl FnMut(&str)) {
    for (path, stamp) in after {
        let action = match before.get(path) {
            Some(old) if old == stamp => continue,
            Some(_) => "modified",
            None => "added",
        };
        if !seen.contains(path) {
            report(&format!("{action} {path}"));
        }
    }
    for path in before.keys() {
        if !after.contains_key(path) && !seen.contains(path) {
            report(&format!("removed {path}"));
        }
    }
}

/// Reports file changes from both the Windows notifications and a check every second. Never returns.
#[cfg(windows)]
pub fn run(root: std::path::PathBuf, report: impl Fn(&str) + Send + Sync + 'static) {
    use std::{
        sync::{Arc, Mutex},
        thread,
        time::Duration,
    };
    let report = Arc::new(report);
    let seen = Arc::new(Mutex::new(HashSet::new()));
    let events = seen.clone();
    let send = report.clone();
    let folder = root.clone();
    thread::spawn(move || {
        if let Err(e) = crate::watch::watch(&folder, |message| {
            if let Some((_, name)) = message.split_once(' ') {
                let mut events = events.lock().unwrap();
                if events.len() < LIMIT {
                    events.insert(name.to_owned());
                }
            }
            send(message);
        }) {
            send(&format!("Native watch unavailable: {e}. Using metadata checks."));
        }
    });

    let mut previous = None;
    let mut warned = false;
    loop {
        match snapshot(&root) {
            Ok(current) => {
                let events = std::mem::take(&mut *seen.lock().unwrap());
                if let Some(old) = previous.as_ref() {
                    compare(old, &current, &events, |msg| report(&format!("rescan {msg}")));
                }
                previous = Some(current);
                warned = false;
            }
            Err(e) => {
                if !warned {
                    report(&format!("Metadata check unavailable: {e}"));
                    warned = true;
                }
            }
        }
        thread::sleep(Duration::from_millis(if warned { 15000 } else { 1000 }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_nested_edits_without_duplicating_notifications() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let folder = root.join("nested");
        fs::create_dir(&folder).unwrap();
        let file = folder.join("航海.txt");
        fs::write(&file, "first").unwrap();
        let initial = snapshot(root).unwrap();
        fs::write(&file, "longer").unwrap();
        fs::write(root.join("known"), "notified").unwrap();
        let changed = snapshot(root).unwrap();
        let mut messages = vec![];
        compare(&initial, &changed, &HashSet::from(["known".into()]), |msg| {
            messages.push(msg.to_owned())
        });
        assert_eq!(messages.len(), 1);
        assert!(messages[0].starts_with("modified nested"));
        fs::remove_file(file).unwrap();
        compare(&changed, &snapshot(root).unwrap(), &HashSet::new(), |msg| {
            messages.push(msg.to_owned())
        });
        assert_eq!(messages.len(), 2);
        assert!(messages[1].starts_with("removed nested"));
    }
}
