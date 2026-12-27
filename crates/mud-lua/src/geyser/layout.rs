//! Profile-local window geometry. Never persist console or command-line text.
use super::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::Path,
};

#[derive(Serialize, Deserialize, Clone)]
pub(super) struct Placement {
    position: (i32, i32),
    size: (i32, i32),
    dock: String,
}
type Layout = BTreeMap<String, Placement>;
const LIMIT: usize = 1024 * 1024;

impl Placement {
    fn apply(&self, item: &mut Widget) {
        item.position = self.position;
        item.size = self.size;
        item.dock = dock_area(&self.dock, item.dock).unwrap_or(item.dock);
    }
}

pub(super) fn contents(path: &Path) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take((LIMIT + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= LIMIT).then_some(bytes)
}

fn read(path: &Path) -> Option<Layout> {
    let data: Layout = serde_json::from_slice(&contents(path)?).ok()?;
    data.values()
        .all(|p| p.size.0 > 0 && p.size.1 > 0 && !p.dock.is_empty() && dock_area(&p.dock, "right").is_some())
        .then_some(data)
}

/// Write beside the old file first, so a failure leaves that one intact.
pub(super) fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = fs::File::create_new(&temp)?;
    let result = file
        .write_all(bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

fn save(w: &mut Windows) -> std::io::Result<()> {
    let path = w.widgets.layout_path.as_ref().ok_or(std::io::ErrorKind::NotFound)?;
    let data: Layout = w
        .widgets
        .items
        .iter()
        .filter(|(_, item)| item.kind == "userwindow" && item.size.0 > 0 && item.size.1 > 0)
        .map(|(name, item)| {
            (
                name.clone(),
                Placement {
                    position: item.position,
                    // A window outside the page keeps its size in the page.
                    size: w.widgets.own.homes.get(name).copied().unwrap_or(item.size),
                    dock: item.dock.into(),
                },
            )
        })
        .collect();
    let bytes = serde_json::to_vec(&data)?;
    if bytes.len() > LIMIT {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    replace(path, &bytes)?;
    w.widgets.saved_layout = Some(data);
    Ok(())
}

pub(super) fn restore(w: &mut Windows, name: &str) {
    let widgets = &mut w.widgets;
    let layout = widgets
        .saved_layout
        .get_or_insert_with(|| widgets.layout_path.as_deref().and_then(read).unwrap_or_default());
    if let (Some(saved), Some(item)) = (layout.get(name), widgets.items.get_mut(name)) {
        saved.apply(item);
        w.user_window_sizes.insert(name.into(), item.size);
    }
}

fn load(lua: &Lua, shared: &SharedWindows, _: &Args) -> Ret {
    let resized = {
        let mut w = shared
            .try_borrow_mut()
            .map_err(|_| mlua::Error::runtime("windows are busy"))?;
        if w.widgets.loading {
            return ret(lua, false);
        }
        let Some(layout) = w.widgets.layout_path.as_deref().and_then(read) else {
            return ret(lua, false);
        };
        let mut resized = Vec::new();
        for (name, saved) in &layout {
            let Some(item) = w.widgets.items.get_mut(name).filter(|item| item.kind == "userwindow") else {
                continue;
            };
            saved.apply(item);
            let changed = item.take_resize().is_some();
            w.user_window_sizes.insert(name.clone(), saved.size);
            if changed {
                resized.push((name.clone(), saved.size));
            }
        }
        w.widgets.saved_layout = Some(layout);
        w.widgets.loading = true;
        resized
    };
    let result = resized.into_iter().try_for_each(|(name, size)| {
        if shared.borrow().user_window_sizes.get(&name) == Some(&size) {
            notify_size(lua, &name, size)?;
        }
        Ok::<(), mlua::Error>(())
    });
    shared.borrow_mut().widgets.loading = false;
    result?;
    ret(lua, true)
}

pub(super) fn query(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = a.string(1, "window name")?;
    if a.func() == "closeUserWindow" && !matches!(element_kind(w, &name), Some("miniconsole" | "userwindow")) {
        return unavailable_window(lua, w, &name);
    }
    if a.func() == "windowVisible" && (name == "main" || name.is_empty()) {
        return ret(lua, true);
    }
    if let "getUserWindowTitle" | "getUserWindowStyleSheet" = a.func() {
        if let Some(refusal) = super::user_window_refusal(w, &name, a.func() == "getUserWindowStyleSheet") {
            return warn(lua, refusal);
        }
    }
    let Some(item) = w.widgets.items.get(&name) else {
        return warn(lua, format!("window \"{name}\" not found"));
    };
    match a.func() {
        "getUserWindowTitle" => ret(lua, item.title.as_str()),
        "getUserWindowStyleSheet" => ret(lua, item.style.as_str()),
        "closeUserWindow" if matches!(item.kind, "miniconsole" | "userwindow") => {
            w.widgets.items.get_mut(&name).unwrap().visible = false;
            w.widgets.reset_command_parent(&name);
            ret(lua, true)
        }
        "windowVisible" => ret(lua, w.widgets.is_visible(item)),
        _ => warn(lua, format!("window \"{name}\" not found")),
    }
}

pub(super) fn register(r: &Registrar<'_>, windows: &SharedWindows) -> mlua::Result<()> {
    for name in ["windowVisible", "getUserWindowTitle", "getUserWindowStyleSheet"] {
        r.add(name, windows, query)?;
    }
    add_resizing(r, "clearUserWindow", windows, borrowing(crate::console::clear_window))?;
    r.add("echoUserWindow", windows, |lua, w, a| {
        let name = a.string(1, "window name")?;
        if name.is_empty() || name == "main" {
            return warn(lua, format!("window \"{name}\" not found"));
        }
        a.string(2, "text")?;
        if w.console(&name).is_none() && !w.labels.contains_key(&name) {
            return warn(lua, format!("window \"{name}\" not found"));
        }
        crate::console::echo(lua, w, a)
    })?;
    r.add("saveWindowLayout", windows, |lua, w, _| {
        if w.widgets.loading {
            return warn(lua, "cannot save the window layout while it is being loaded");
        }
        ret(lua, save(w).is_ok())
    })?;
    add_resizing(r, "loadWindowLayout", windows, load)
}
