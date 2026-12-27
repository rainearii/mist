//! Compare the exact bytes reviewed by the launcher with those restored by
//! the client. A revision detects edits, it does not authenticate Lua code.
use sha2::{Digest, Sha256};

pub const CATEGORIES: [&str; 8] = [
    "settings",
    "scripts",
    "triggers",
    "aliases",
    "timers",
    "keys",
    "buttons",
    "stopwatches",
];

#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Scope(pub Vec<String>);

impl Default for Scope {
    fn default() -> Self {
        Self(CATEGORIES.map(str::to_owned).to_vec())
    }
}

impl Scope {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.0.is_empty()
            || self
                .0
                .iter()
                .enumerate()
                .any(|(i, k)| !CATEGORIES.contains(&k.as_str()) || self.0[..i].contains(k))
        {
            return Err("Choose one or more distinct snapshot categories.");
        }
        Ok(())
    }

    pub fn includes(&self, category: &str) -> bool {
        self.0.iter().any(|v| v == category)
    }

    pub fn replaces_all_rules(&self) -> bool {
        CATEGORIES[1..].iter().all(|key| self.includes(key))
    }
}

pub const REVISION_ENV: &str = "MUD_SNAPSHOT_REVISION";

pub fn revision(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Only session-local presentation values, never text, callbacks or external assets.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsoleSettings {
    pub family: String,
    pub points: i32,
    pub borders: [i32; 4],
    pub border_color: Option<[u8; 3]>,
    pub wrap: i32,
    pub indent: i32,
    pub hanging_indent: i32,
}

impl ConsoleSettings {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.family.trim().is_empty()
            || self.family.len() > 256
            || self.family.chars().any(char::is_control)
            || !(1..=1000).contains(&self.points)
            || self.borders.iter().any(|v| !(-1_000_000..=1_000_000).contains(v))
            || self.wrap < 1
            || !(0..=4096).contains(&self.indent)
            || !(0..=4096).contains(&self.hanging_indent)
        {
            return Err("Invalid main console settings in profile snapshot.");
        }
        Ok(())
    }
}
