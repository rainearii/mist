//! The window of the built-in chat panel. The lines come from `mud_client::chat`.
use crate::{storage::Storage, Session};
use mlua::{Function, RegistryKey};
use mud_client::chat::{self, WINDOW};
use mud_lua::automation::Outgoing;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{cell::RefCell, path::Path};

/// Narrower than this, a panel at the side leaves too little for the game.
const NARROW: i32 = 600;

/// Where the player left the panel. Dock widths are kept with those of the other windows.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
struct Place {
    closed: bool,
    dock: Option<String>,
    position: (i32, i32),
    size: (i32, i32),
}

impl Place {
    fn valid(&self) -> bool {
        let known = ["floating", "left", "right", "top", "bottom"];
        let near = |n: i32| (-32768..=32767).contains(&n);
        self.dock.as_ref().is_none_or(|dock| known.contains(&dock.as_str()))
            && [self.position.0, self.position.1, self.size.0, self.size.1]
                .into_iter()
                .all(near)
    }
}

struct Panel {
    place: Place,
    file: Option<Storage>,
    /// `openUserWindow` as it was before scripts could replace it.
    open: RegistryKey,
    /// The panel was on the screen when it had to step aside.
    aside: bool,
    /// Where it was last seen.
    dock: &'static str,
}

pub fn register(session: &Session, home: &Path) -> crate::Result<()> {
    chat::register(session)?;
    let read = |bytes: &[u8]| {
        let place: Place = serde_json::from_slice(bytes)?;
        if place.valid() {
            Ok(place)
        } else {
            Err("a value is not allowed".into())
        }
    };
    let saved = crate::damaged::settings(session, &home.join("chat-panel.json"), "chat panel's place", read);
    let (file, place) = saved.map_or((None, None), |(file, place)| (Some(file), place));
    let open: Function = session.lua.globals().get("openUserWindow")?;
    session.lua.set_app_data(RefCell::new(Panel {
        place: place.unwrap_or_default(),
        file,
        open: session.lua.create_registry_value(open)?,
        aside: false,
        dock: "",
    }));
    Ok(())
}

/// Opens the panel with its first line, and takes it away while a script or the
/// player's settings do without it.
pub fn update(session: &Session) {
    let Some(panel) = session.lua.app_data_ref::<RefCell<Panel>>() else {
        return;
    };
    if session.remote_echo {
        return;
    }
    let gmcp = {
        let state = session.profile.automation.borrow();
        state.connected && state.gmcp_enabled
    };
    if gmcp && chat::ask(session) {
        let mut state = session.profile.automation.borrow_mut();
        state.outbox.push(Outgoing::Gmcp(chat::SUPPORTS.to_vec()));
    }
    let wanted = chat::wanted(session);
    let visible = {
        let windows = session.profile.windows.borrow();
        windows.widgets.items.get(WINDOW).map(|item| item.visible)
    };
    match visible {
        Some(true) if !wanted => {
            show(session, false);
            panel.borrow_mut().aside = true;
        }
        Some(false) if wanted && panel.borrow().aside => {
            panel.borrow_mut().aside = false;
            show(session, true);
        }
        None if wanted && chat::with(&session.lua, |chat| !chat.lines().is_empty()) == Some(true) => {
            if let Err(error) = open(session, &panel) {
                eprintln!("Chat panel: {}", error.to_string().escape_default());
            }
        }
        _ => (),
    }
}

fn show(session: &Session, visible: bool) {
    let mut windows = session.profile.windows.borrow_mut();
    if let Some(item) = windows.widgets.items.get_mut(WINDOW) {
        item.visible = visible;
    }
}

fn open(session: &Session, panel: &RefCell<Panel>) -> mlua::Result<()> {
    let (open, place) = {
        let panel = panel.borrow();
        (
            session.lua.registry_value::<Function>(&panel.open)?,
            panel.place.clone(),
        )
    };
    let width = session.profile.windows.borrow().main_window_size.map(|size| size.0);
    let usual = if width.is_some_and(|width| width < NARROW) {
        "top"
    } else {
        "right"
    };
    let dock = place.dock.as_deref().unwrap_or(usual);
    open.call::<()>((WINDOW, false, true, dock))?;
    let mut windows = session.profile.windows.borrow_mut();
    let Some(item) = windows.widgets.items.get_mut(WINDOW) else {
        return Ok(());
    };
    if item.title == WINDOW {
        item.title = "Chat".into();
    }
    item.visible = !place.closed;
    if dock == "floating" && place.size.0 > 0 && place.size.1 > 0 {
        item.position = place.position;
        item.size = place.size;
    }
    let dock = item.dock;
    if dock == "floating" {
        let size = item.size;
        windows.user_window_sizes.insert(WINDOW.into(), size);
    }
    drop(windows);
    panel.borrow_mut().dock = dock;
    Ok(())
}

/// Call after the player moved, closed or reopened a window.
pub fn moved(session: &Session, name: &str) {
    if name != WINDOW {
        return;
    }
    let Some(panel) = session.lua.app_data_ref::<RefCell<Panel>>() else {
        return;
    };
    let mut panel = panel.borrow_mut();
    let mut place = panel.place.clone();
    {
        let windows = session.profile.windows.borrow();
        let Some(item) = windows.widgets.items.get(WINDOW) else {
            return;
        };
        place.closed = !item.visible;
        // The page also reports a docked window whenever its own size changes.
        if item.visible && (item.dock != panel.dock || item.dock == "floating") {
            place.dock = Some(item.dock.into());
            panel.dock = item.dock;
            if item.dock == "floating" {
                (place.position, place.size) = (item.position, item.size);
            }
        }
    }
    if place == panel.place {
        return;
    }
    panel.place = place;
    let bytes = serde_json::to_vec(&panel.place).unwrap_or_default();
    if let Some(Err(error)) = panel.file.as_mut().map(|file| file.save(&bytes)) {
        eprintln!("Chat panel: {error}");
    }
}

/// Whether the window stays out of the list of closed windows.
pub fn unlisted(session: &Session, name: &str) -> bool {
    name == WINDOW && !chat::wanted(session)
}

pub fn snapshot(session: &Session) -> Value {
    chat::with(&session.lua, |chat| json!(chat.lines())).unwrap_or(Value::Null)
}
