//! Keeps the profile's map across launches without a script calling `saveMap()`.
//!
//! Mudlet saves an unsaved map every two minutes and writes a timestamped
//! file on close. The desktop app may stop this process without notice, so
//! changes are written soon after they happen, always to the same file.

use mud_core::map::{file, Map};
use std::time::{Duration, Instant};

pub use file::AUTOSAVE as FILE;

/// How long changes collect before they are written.
const DELAY: Duration = Duration::from_secs(10);
/// A slow save waits this many times its own length before the next one,
/// so that a huge map takes at most about 2% of the session.
const REST: u32 = 50;
const RETRY: Duration = Duration::from_secs(120);

#[derive(Default)]
pub(crate) struct Autosave {
    due: Option<Instant>,
    delay: Option<Duration>,
    failed: bool,
    told: bool,
}

impl Autosave {
    /// Time until the next save, once the map has changed. The time starts
    /// here too: on a quiet connection the next `run` may be a minute away.
    pub(crate) fn wait(&mut self, map: &Map, now: Instant) -> Option<Duration> {
        Some(self.due(map, now)?.saturating_duration_since(now))
    }

    fn due(&mut self, map: &Map, now: Instant) -> Option<Instant> {
        // An emptied map must replace an older autosave, but a profile
        // without a map needs no file.
        let needed = map.rooms.unsaved
            && map
                .profile_dir
                .as_ref()
                .is_some_and(|dir| map.rooms.room_count() > 0 || dir.join("map").join(FILE).exists());
        if !needed {
            self.due = None;
            return None;
        }
        Some(*self.due.get_or_insert(now + self.delay.unwrap_or(DELAY)))
    }

    /// Saves a changed map when it is due, or at once with `force`.
    /// Returns a message for the player on the first failure in a row, and
    /// when another session of the profile has saved its map.
    pub(crate) fn run(&mut self, map: &mut Map, now: Instant, force: bool) -> Option<String> {
        let message = self.save(map, now, force);
        // A script may have saved the map.
        let aside = map.autosave.aside().filter(|_| message.is_none() && !self.told);
        let Some(aside) = aside else { return message };
        self.told = true;
        Some(format!(
            "Another window or program also saves the map of this profile. To keep both, this one now saves to {}. The next launch opens {FILE}.",
            aside.display()
        ))
    }

    fn save(&mut self, map: &mut Map, now: Instant, force: bool) -> Option<String> {
        let due = self.due(map, now)?;
        if !force && now < due {
            return None;
        }
        self.due = None;
        let start = Instant::now();
        let result = file::save_to(map, &format!("map/{FILE}"), "", 0);
        match result {
            Ok(_) => {
                self.failed = false;
                self.delay = Some(DELAY.max(start.elapsed() * REST));
                None
            }
            Err(error) => {
                self.delay = Some(RETRY);
                (!std::mem::replace(&mut self.failed, true))
                    .then(|| format!("Could not save the map, so changes to it may be lost when Mist closes: {error}"))
            }
        }
    }
}
