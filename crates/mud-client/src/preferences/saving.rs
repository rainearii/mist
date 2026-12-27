//! Saves command history while the session goes on. Lines entered meanwhile
//! share the next save.
use super::{Preferences, Shared};
use crate::Session;
use std::{collections::BTreeSet, io};

/// Which history: the main one, or a command line's key.
type Which = Option<String>;

#[derive(Default)]
pub(super) struct Saves {
    waiting: BTreeSet<Which>,
    /// One at a time, because every history needs the main file's lock.
    running: Option<Which>,
}

impl Preferences {
    pub(super) fn save(&mut self, which: Which) {
        self.saves.waiting.insert(which);
        self.advance(false);
    }

    /// Ends and starts saves. With `all` it returns when nothing is left to save.
    pub(super) fn advance(&mut self, all: bool) {
        loop {
            if let Some(which) = self.saves.running.take() {
                let file = match &which {
                    None => self.history.as_mut().map(|(file, _)| file),
                    Some(key) => self.named.get_mut(key).map(|(file, _)| file),
                };
                if let Some(file) = file {
                    if all {
                        file.settle();
                    }
                    match file.poll() {
                        Some(Ok(_)) => {}
                        Some(Err(error)) => self.failed(&which, &error),
                        None => {
                            self.saves.running = Some(which);
                            return;
                        }
                    }
                }
            }
            let Some(which) = self.saves.waiting.pop_first() else {
                return;
            };
            match self.start(&which) {
                Ok(()) => self.saves.running = Some(which),
                Err(error) => self.failed(&which, &error),
            }
        }
    }

    fn start(&mut self, which: &Which) -> io::Result<()> {
        let Some((main, history)) = &mut self.history else {
            return Ok(());
        };
        match which {
            None => main.save_later(&serde_json::to_vec(history)?, |_| Ok(None)),
            Some(key) => match self.named.get_mut(key) {
                Some((file, lines)) => file.save_with(main, &serde_json::to_vec(lines)?),
                None => Ok(()),
            },
        }
    }

    fn failed(&mut self, which: &Which, error: &io::Error) {
        if let Some(key) = which {
            eprintln!("Command line history could not be saved: {error}");
            // Read again when it is next needed, so that only saved lines show.
            self.named.remove(key);
        } else {
            eprintln!("Command history saving stopped: {error}");
            self.history = None;
            self.named.clear();
            self.saves = Saves::default();
        }
    }
}

/// Looks after the saves. True while one runs.
pub fn tick(session: &Session) -> bool {
    advance(session, false)
}

/// Returns when every line is on the disk.
pub fn flush(session: &Session) {
    advance(session, true);
}

fn advance(session: &Session, all: bool) -> bool {
    let Some(shared) = session.lua.app_data_ref::<Shared>() else {
        return false;
    };
    let mut p = shared.borrow_mut();
    p.advance(all);
    p.saves.running.is_some()
}
