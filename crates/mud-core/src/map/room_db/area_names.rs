//! The names of all areas, with an index of the names in use. A map file can
//! repeat a name, or leave it out, for any number of areas; without the index
//! each of them would be compared with all the others.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Deref;

/// Reads like the map of id to name that it holds.
#[derive(Debug, Clone, Default)]
pub(super) struct AreaNames {
    names: BTreeMap<i32, String>,
    /// How many areas have each name.
    used: HashMap<String, usize>,
    suffixes: HashMap<String, Suffixes>,
}

/// The numbers after one name.
#[derive(Debug, Clone, Default)]
struct Suffixes {
    /// All up to this one were in use at some time ...
    seen: u32,
    /// ... and these of them have been given up since.
    freed: BTreeSet<u32>,
}

impl Deref for AreaNames {
    type Target = BTreeMap<i32, String>;

    fn deref(&self) -> &Self::Target {
        &self.names
    }
}

impl AreaNames {
    pub fn is_used(&self, name: &str) -> bool {
        self.used.contains_key(name)
    }

    pub fn insert(&mut self, id: i32, name: String) {
        *self.used.entry(name.clone()).or_default() += 1;
        if let Some(old) = self.names.insert(id, name) {
            self.release(&old);
        }
    }

    pub fn remove(&mut self, id: &i32) -> Option<String> {
        let name = self.names.remove(id)?;
        self.release(&name);
        Some(name)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// `name` with the first of _001, _002, ... that no area has yet.
    pub fn with_free_suffix(&mut self, name: &str) -> String {
        let suffixes = self.suffixes.entry(name.to_owned()).or_default();
        while let Some(&suffix) = suffixes.freed.first() {
            let candidate = format!("{name}_{suffix:03}");
            if !self.used.contains_key(&candidate) {
                return candidate;
            }
            suffixes.freed.pop_first();
        }
        loop {
            let candidate = format!("{name}_{:03}", suffixes.seen + 1);
            if !self.used.contains_key(&candidate) {
                return candidate;
            }
            suffixes.seen += 1;
        }
    }

    fn release(&mut self, name: &str) {
        if let Some(count) = self.used.get_mut(name) {
            *count -= 1;
            if *count == 0 {
                self.used.remove(name);
                if let Some((base, digits)) = name.rsplit_once('_') {
                    if let (Some(suffixes), Ok(suffix)) = (self.suffixes.get_mut(base), digits.parse()) {
                        if (1..=suffixes.seen).contains(&suffix) && format!("{suffix:03}") == digits {
                            suffixes.freed.insert(suffix);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::RoomDB;
    use super::*;

    #[test]
    fn a_freed_suffix_is_used_again() {
        let mut names = AreaNames::default();
        for id in 1..=3 {
            let name = names.with_free_suffix("Cave");
            names.insert(id, name);
        }
        assert_eq!(names[&3], "Cave_003");
        assert_eq!(names.remove(&2).as_deref(), Some("Cave_002"));
        assert_eq!(names.with_free_suffix("Cave"), "Cave_002");
        // Replacing a name frees the old one; a name two areas have stays used.
        names.insert(1, "Cave_003".into());
        assert_eq!(names.with_free_suffix("Cave"), "Cave_001");
        names.remove(&1);
        assert!(names.is_used("Cave_003"));
        names.remove(&3);
        assert!(!names.is_used("Cave_003"));
    }

    // Took hours before: every area tried every suffix against every name.
    #[test]
    fn a_map_full_of_areas_without_a_name_loads_at_once() {
        const AREAS: i32 = 50_000;
        let start = std::time::Instant::now();
        let mut db = RoomDB::new();
        db.restore_area_names((1..=AREAS).map(|id| (id, String::new())).collect());
        assert_eq!(db.area_names()[&1], "Unnamed Area");
        assert_eq!(db.area_names()[&AREAS], format!("Unnamed Area_{}", AREAS - 1));
        for id in AREAS + 1..=AREAS * 2 {
            db.restore_file_area(id, super::super::Area::new());
        }
        assert_eq!(db.area_names()[&(AREAS * 2)], format!("Unnamed Area_{}", AREAS * 2 - 1));
        // The same area again and again gives up its name each time.
        for _ in 0..AREAS {
            let name = db.unused_unnamed_area_name();
            db.restore_area(2, super::super::Area::new(), &name);
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(20),
            "{:?}",
            start.elapsed()
        );
    }
}
