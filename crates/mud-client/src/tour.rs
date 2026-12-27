//! Offers the guided tour once, in the first saved game a new player opens.
use std::path::Path;

/// True once per installation, and never for a player who already has several games.
pub fn offer(home: &Path) -> bool {
    // web/worker.js keeps the browser version's saved games in "games".
    let folder = if cfg!(target_os = "emscripten") {
        "games"
    } else {
        "profiles"
    };
    let Some(base) = home.parent().filter(|base| base.ends_with(folder)) else {
        return false;
    };
    let folders = base
        .read_dir()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .count();
    folders == 1
        && base.parent().is_some_and(|root| {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(root.join("tour-offered"))
                .is_ok()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_saved_game_offers_the_tour_and_only_once() {
        let temp = tempfile::tempdir().unwrap();
        assert!(!offer(temp.path()), "a plain folder is not a saved game");
        let first = temp.path().join("profiles/First");
        std::fs::create_dir_all(&first).unwrap();
        assert!(offer(&first));
        assert!(!offer(&first));

        std::fs::remove_file(temp.path().join("tour-offered")).unwrap();
        std::fs::create_dir(temp.path().join("profiles/Second")).unwrap();
        assert!(!offer(&first), "several games mean the player is not new");
        assert!(!temp.path().join("tour-offered").exists());
    }
}
