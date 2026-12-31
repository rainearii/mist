//! The games whose owners asked to be listed, from the games folder of this repository.
use super::Result;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// Folder name, game.json and badge.png. desktop/build.rs collects them.
type File = (&'static str, &'static str, Option<&'static [u8]>);
const FILES: &[File] = include!(concat!(env!("OUT_DIR"), "/listings.rs"));
const HOW_TO: &str = "https://github.com/rainearii/mist/blob/main/games/README.md";

/// games/README.md describes the fields, and tools/check_games.py checks them.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Game {
    name: String,
    host: String,
    port: u16,
    tls: bool,
    website: String,
    about: String,
    language: String,
    /// Where the owner lets M*st ask for the game's public status. Nothing asks yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    mssp: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub(super) struct Listing {
    id: &'static str,
    badge: bool,
    #[serde(flatten)]
    game: Game,
}

fn all() -> &'static [Listing] {
    static LISTINGS: OnceLock<Vec<Listing>> = OnceLock::new();
    LISTINGS.get_or_init(|| {
        let read = |(id, game, badge): &File| {
            let game = serde_json::from_str(game).ok()?;
            Some(Listing {
                id,
                badge: badge.is_some(),
                game,
            })
        };
        FILES.iter().filter_map(read).collect()
    })
}

/// The page names a game and never an address, so it can open no other site.
fn site(id: Option<&str>) -> Option<tauri::Url> {
    let address = match id {
        None => HOW_TO,
        Some(id) => &all().iter().find(|listing| listing.id == id)?.game.website,
    };
    let url = tauri::Url::parse(address).ok()?;
    matches!(url.scheme(), "https" | "http").then_some(url)
}

#[tauri::command]
pub(super) fn listed_games() -> &'static [Listing] {
    all()
}

#[tauri::command]
pub(super) fn listed_badge(id: String) -> tauri::ipc::Response {
    let badge = FILES.iter().find(|file| file.0 == id).and_then(|file| file.2);
    tauri::ipc::Response::new(badge.unwrap_or_default().to_vec())
}

/// Opens the website of a listed game, or without one the page on how to list a game.
#[tauri::command]
pub(super) fn open_listing_site(id: Option<String>) -> Result<()> {
    crate::font_links::browse(&site(id.as_deref()).ok_or("This game has no website here.")?);
    Ok(())
}

/// The pages of MUIndex that the "Find games" tab links to, and the licence of its data.
fn index_page(page: &str) -> Option<String> {
    match page {
        "" => Some("https://mu-index.com/".into()),
        "licence" => Some("https://creativecommons.org/licenses/by/4.0/".into()),
        _ => {
            let game = page.strip_prefix("g/")?;
            let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
            (!game.is_empty() && game.bytes().all(plain)).then(|| format!("https://mu-index.com/g/{game}"))
        }
    }
}

#[tauri::command]
pub(super) fn open_muindex(page: String) -> Result<()> {
    let address = index_page(&page).ok_or("MUIndex has no such page.")?;
    crate::font_links::browse(&tauri::Url::parse(&address).map_err(|error| error.to_string())?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listing_is_in_the_program() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../games");
        let mut folders: Vec<_> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap())
            .filter(|entry| entry.path().is_dir())
            .map(|entry| {
                (
                    entry.file_name().into_string().unwrap(),
                    entry.path().join("badge.png").exists(),
                )
            })
            .collect();
        folders.sort();
        let listed: Vec<_> = all()
            .iter()
            .map(|listing| (listing.id.to_owned(), listing.badge))
            .collect();
        assert_eq!(listed, folders);
        assert!(!listed.is_empty());
    }

    #[test]
    fn a_listing_may_allow_mssp() {
        let mut game = serde_json::to_value(&all()[0].game).unwrap();
        game["mssp"] = "game.example:4000".into();
        let game: Game = serde_json::from_value(game).unwrap();
        assert_eq!(game.mssp.as_deref(), Some("game.example:4000"));
    }

    #[test]
    fn only_pages_of_muindex_and_its_licence_open() {
        assert_eq!(index_page("").unwrap(), "https://mu-index.com/");
        assert_eq!(
            index_page("licence").unwrap(),
            "https://creativecommons.org/licenses/by/4.0/"
        );
        assert_eq!(
            index_page("g/aardwolf-mud").unwrap(),
            "https://mu-index.com/g/aardwolf-mud"
        );
        for page in ["g/", "g/../account", "g/a?b", "g/A", "account", "https://example.com"] {
            assert!(index_page(page).is_none(), "{page}");
        }
    }

    #[test]
    fn only_sites_of_listed_games_open() {
        for listing in all() {
            assert!(site(Some(listing.id)).is_some(), "{}", listing.id);
        }
        assert_eq!(site(None).unwrap().as_str(), HOW_TO);
        for id in ["", "unknown", "https://example.com"] {
            assert!(site(Some(id)).is_none(), "{id}");
        }
    }
}
