//! Which script windows and map views the player moved to desktop windows of
//! their own. Only the player's own action changes this; no Lua call reads or
//! writes it. It has its own file so older layout files keep their format.
use super::{layout, Windows};
use serde::{Deserialize, Serialize};
use std::{
    cell::OnceCell,
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// Desktop x and y, then the inner width and height in CSS pixels. The desktop app gives x and
/// y in physical pixels, a browser in its own. Whoever opens the window keeps it on screen.
pub type Place = [i32; 4];
/// How many are remembered. The page opens far fewer at a time.
const MOST: usize = 64;

pub enum Pane {
    Window(String),
    View(i32),
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Places {
    windows: BTreeMap<String, Place>,
    views: BTreeMap<i32, Place>,
    /// Width of the left and right docks and height of the top and bottom
    /// ones, for the edges the player resized.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    docks: DockSizes,
}

pub type DockSizes = BTreeMap<String, i32>;

#[derive(Default)]
pub(crate) struct OwnWindows {
    pub(crate) path: Option<PathBuf>,
    places: OnceCell<Places>,
    /// The size each window had in the page, while its own window sets it.
    pub(crate) homes: BTreeMap<String, (i32, i32)>,
}

/// What the player did, or what the page found.
pub enum Change {
    /// In its own window, at this place.
    Out(Place),
    /// Back in the page, but remembered, since the page itself went away.
    Parked,
    /// Brought back by the player.
    Back,
}

/// A size of at least 1 and a position a desktop could have. The page and the
/// desktop shell still fit it to the monitors that exist now.
pub fn valid_place(place: &Place) -> bool {
    let [x, y, width, height] = place;
    [x, y].iter().all(|n| (-65535..=65535).contains(*n)) && [width, height].iter().all(|n| (1..=65535).contains(*n))
}

pub fn valid_dock(side: &str, size: i32) -> bool {
    matches!(side, "left" | "right" | "top" | "bottom") && (1..=65535).contains(&size)
}

fn read(path: &Path) -> Option<Places> {
    let mut places: Places = serde_json::from_slice(&layout::contents(path)?).ok()?;
    places
        .windows
        .retain(|name, place| !name.is_empty() && name.len() <= 512 && valid_place(place));
    places.views.retain(|id, place| *id > 0 && valid_place(place));
    places.docks.retain(|side, size| valid_dock(side, *size));
    while places.windows.len() > MOST {
        places.windows.pop_last();
    }
    while places.views.len() > MOST {
        places.views.pop_last();
    }
    Some(places)
}

impl OwnWindows {
    fn places(&self) -> &Places {
        self.places
            .get_or_init(|| self.path.as_deref().and_then(read).unwrap_or_default())
    }

    fn save(&self) -> std::io::Result<()> {
        let bytes = serde_json::to_vec(self.places())?;
        let path = self.path.as_deref().ok_or(std::io::ErrorKind::NotFound)?;
        layout::replace(path, &bytes)
    }
}

impl Windows {
    pub fn own_windows(&self) -> &Places {
        self.widgets.own.places()
    }

    /// Remember a pane's own window or forget it. A window that returns gets
    /// the size it had in the page, given here so its scripts can be told.
    pub fn set_own_window(&mut self, pane: Pane, change: Change) -> std::io::Result<Option<(i32, i32)>> {
        if matches!(&change, Change::Out(place) if !valid_place(place)) {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let widgets = &mut self.widgets;
        let own = &mut widgets.own;
        let mut home = None;
        if let Pane::Window(name) = &pane {
            let item = super::dockable(&mut widgets.items, &mut widgets.mapper, name);
            match (&change, item) {
                (Change::Out(_), None) => return Ok(None),
                (Change::Out(_), Some(item)) => {
                    own.homes.entry(name.clone()).or_insert(item.size);
                }
                (_, item) => {
                    home = own.homes.remove(name);
                    if let (Some(size), Some(item)) = (home, item) {
                        item.size = size;
                        if item.kind == "userwindow" {
                            self.user_window_sizes.insert(name.clone(), size);
                        }
                    }
                }
            }
        }
        let place = match change {
            Change::Out(place) => Some(place),
            Change::Back => None,
            Change::Parked => return Ok(home),
        };
        own.places();
        let Some(places) = own.places.get_mut() else {
            return Ok(home);
        };
        let changed = match pane {
            Pane::Window(name) => remember(&mut places.windows, name, place),
            Pane::View(id) => remember(&mut places.views, id, place),
        };
        if changed {
            own.save()?;
        }
        Ok(home)
    }

    /// Remember the docks the player resized. An edge left out sizes itself.
    pub fn set_dock_sizes(&mut self, sizes: DockSizes) -> std::io::Result<()> {
        if !sizes.iter().all(|(side, size)| valid_dock(side, *size)) {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let own = &mut self.widgets.own;
        own.places();
        match own.places.get_mut() {
            Some(places) if places.docks != sizes => places.docks = sizes,
            _ => return Ok(()),
        }
        own.save()
    }
}

fn remember<K: Ord>(places: &mut BTreeMap<K, Place>, key: K, place: Option<Place>) -> bool {
    match place {
        None => places.remove(&key).is_some(),
        Some(place) => {
            let room = places.len() < MOST || places.contains_key(&key);
            room && places.insert(key, place) != Some(place)
        }
    }
}
