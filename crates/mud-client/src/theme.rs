//! The one theme choice that the connection manager and all its games share.
//! The connection manager compiles this file too.
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;

/// Names the shared file to a game that the connection manager starts.
pub const FILE: &str = "MIST_UI_THEME_FILE";

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Auto,
    Light,
    Dark,
}

impl Theme {
    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

pub fn read(path: &Path) -> io::Result<Theme> {
    let mut text = String::new();
    fs::File::open(path)?.take(16).read_to_string(&mut text)?;
    [Theme::Auto, Theme::Light, Theme::Dark]
        .into_iter()
        .find(|theme| theme.name() == text.trim_end())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "unknown theme"))
}

/// Every choice has the same length and replaces the last one in place. Others read this
/// file all the time: they never find it missing or half written, and never block the write.
pub fn write(path: &Path, theme: Theme) -> io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    file.write_all(format!("{:<5}\n", theme.name()).as_bytes())?;
    file.set_len(6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_replaces_any_earlier_one() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("theme");
        assert_eq!(read(&path).unwrap_err().kind(), io::ErrorKind::NotFound);
        for theme in [Theme::Light, Theme::Dark, Theme::Auto] {
            write(&path, theme).unwrap();
            assert_eq!(read(&path).unwrap(), theme);
            assert_eq!(fs::metadata(&path).unwrap().len(), 6);
        }
        for damaged in ["", "blue", "lightish and more text"] {
            fs::write(&path, damaged).unwrap();
            assert_eq!(read(&path).unwrap_err().kind(), io::ErrorKind::InvalidData, "{damaged}");
        }
        write(&path, Theme::Dark).unwrap();
        assert_eq!(read(&path).unwrap(), Theme::Dark);
    }
}
