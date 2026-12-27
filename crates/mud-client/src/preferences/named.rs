//! Saved command lines share the host's policy, never their recall lists.
//! The main file stores the opt-ins, not package-supplied file names.
use super::{History, Preferences, Shared};
use crate::{storage::Storage, Session};
use std::{collections::BTreeMap, io};

pub(super) type Files = BTreeMap<String, (Storage, History)>;
// Bound disk fan-out and cached rows even if a script keeps replacing widgets.
const MAX_NAMED: usize = 256;

pub(super) fn valid(history: &History) -> bool {
    if history.identity.command_line.is_some() {
        return history.named.is_empty() && !history.main_disabled;
    }
    history.named.len() <= MAX_NAMED
        && history
            .named
            .keys()
            .all(|k| k.len() == 64 && k.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()))
}

fn open(main: &Storage, history: &History, key: &str) -> io::Result<(Storage, History)> {
    // The key is a SHA-256 digest, including when read back from the policy.
    let mut path = main.path().as_os_str().to_owned();
    path.push(".line-");
    path.push(key);
    let file = Storage::open(path.as_ref())?;
    // Include space for JSON's six-byte control escapes and profile metadata.
    if file.contents().is_some_and(|bytes| bytes.len() > 8 * super::MAX_BYTES) {
        return Err(io::Error::other("oversized command line history"));
    }
    let mut identity = history.identity.clone();
    identity.command_line = Some(key.to_owned());
    let saved = History::load(&file, identity)?;
    Ok((file, saved))
}

pub(super) fn prune(file: &Storage, history: &History, n: usize) -> io::Result<()> {
    if n >= history.limit || history.named.is_empty() {
        return Ok(());
    }
    for key in history.named.keys() {
        let (mut saved, mut rows) = open(file, history, key)?;
        if rows.lines.len() > n {
            rows.lines.drain(..rows.lines.len() - n);
            saved.save(&serde_json::to_vec(&rows)?)?;
        }
    }
    Ok(())
}

impl Preferences {
    pub(super) fn history_setting(&mut self, key: Option<&str>, value: Option<bool>) -> io::Result<bool> {
        if value.is_some() {
            self.advance(true);
        }
        let (file, history) = self
            .history
            .as_mut()
            .ok_or_else(|| io::Error::other("no history file"))?;
        let enabled = key.map_or(!history.main_disabled, |k| history.named.get(k) == Some(&true));
        let Some(wanted) = value.filter(|&v| v != enabled) else {
            return Ok(enabled);
        };
        let mut next = history.clone();
        if let Some(key) = key {
            if !history.named.contains_key(key) && history.named.len() >= MAX_NAMED {
                return Err(io::Error::other("too many saved command lines"));
            }
            if wanted {
                open(file, history, key)?;
            }
            next.named.insert(key.to_owned(), wanted);
        } else {
            next.main_disabled = !wanted;
        }
        file.save(&serde_json::to_vec(&next)?)?;
        *history = next;
        if let Some(key) = key {
            self.named.remove(key);
        }
        self.revision += 1;
        Ok(wanted)
    }

    /// The history of this command line and how many lines it may hold.
    fn rows(&mut self, key: &str, requested: usize) -> io::Result<Option<(&mut History, usize)>> {
        let Some((file, history)) = &self.history else {
            return Ok(None);
        };
        let limit = requested.min(history.limit);
        if limit == 0 || history.named.is_empty() {
            return Ok(None);
        }
        if history.named.get(key) != Some(&true) {
            return Ok(None);
        }
        let (_, rows) = match self.named.entry(key.to_owned()) {
            std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::btree_map::Entry::Vacant(e) => {
                let pair = open(file, history, e.key())?;
                e.insert(pair)
            }
        };
        Ok(Some((rows, limit)))
    }

    fn named_lines(&mut self, name: &str, requested: usize, input: Option<&str>) -> io::Result<Option<&[String]>> {
        let key = crate::assets::digest(name.as_bytes());
        if let Some(text) = input {
            let added = self
                .rows(&key, requested)?
                .is_some_and(|(rows, limit)| rows.add(text, limit));
            if added {
                self.save(Some(key.clone()));
            }
        }
        Ok(self
            .rows(&key, requested)?
            .map(|(rows, limit)| &rows.lines[rows.lines.len().saturating_sub(limit)..]))
    }
}

pub fn record(session: &Session, name: &str, text: &str) {
    if session.remote_echo
        || !session.profile.automation.borrow().connected
        || text.starts_with(' ')
        || text.trim().is_empty()
        || mud_client::auth::credential_command(text)
    {
        return;
    }
    let Some(shared) = session.lua.app_data_ref::<Shared>() else {
        return;
    };
    let size = session.profile.config.borrow().command_history_size;
    let mut p = shared.borrow_mut();
    if let Err(e) = p.named_lines(name, size, Some(text)) {
        eprintln!("Command line history could not be saved: {e}");
    }
}

pub fn snapshot(session: &Session, name: &str, remaining: &mut usize) -> Option<Vec<String>> {
    if session.remote_echo || !session.profile.automation.borrow().connected {
        return None;
    }
    let size = session.profile.config.borrow().command_history_size;
    let shared = session.lua.app_data_ref::<Shared>()?;
    let mut p = shared.borrow_mut();
    let lines = p.named_lines(name, size, None).ok()??;
    let mut start = lines.len();
    for line in lines.iter().rev() {
        let cost = line.len() + 8;
        if cost > *remaining {
            break;
        }
        *remaining -= cost;
        start -= 1;
    }
    Some(lines[start..].to_vec())
}
