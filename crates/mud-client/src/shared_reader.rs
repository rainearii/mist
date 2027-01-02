//! Whether games are in screen reader mode: one choice for the connection manager and all its games.
//! The connection manager compiles this file too.
use std::{fs, io, path::Path};

/// Names the shared file to a game.
pub const FILE: &str = "MIST_SCREEN_READER_FILE";

/// None until the player has chosen.
pub fn read(path: &Path) -> Option<bool> {
    match fs::read_to_string(path).ok()?.trim_end() {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

pub fn write(path: &Path, on: bool) -> io::Result<()> {
    replace(path, if on { "on\n" } else { "off\n" })
}

/// A game that starts meanwhile must not read half a file.
pub fn replace(path: &Path, text: &str) -> io::Result<()> {
    let mut new = path.as_os_str().to_owned();
    new.push(format!(".{}", std::process::id()));
    fs::write(&new, text)
        .and_then(|()| fs::rename(&new, path))
        .inspect_err(|_| {
            let _ = fs::remove_file(&new);
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_is_read_back_and_nothing_else_is_believed() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("screen-reader");
        assert_eq!(read(&path), None);
        for on in [true, false] {
            write(&path, on).unwrap();
            assert_eq!(read(&path), Some(on));
        }
        fs::write(&path, "maybe\n").unwrap();
        assert_eq!(read(&path), None);
        assert!(write(tmp.path(), true).is_err());
        assert!(write(&path, true).is_ok());
        assert_eq!(fs::read_dir(&tmp).unwrap().count(), 1);
    }
}
