//! The strip only gets opaque IDs and display names. No game URL crosses its IPC boundary.
use super::{
    pulse, tab_menu,
    tab_model::Model,
    tab_process::{self, Event, Handle},
    tab_views as views, Launcher, Result,
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    process::Command,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};

/// All tabs of the launcher. `count` is the number of client processes, including those still starting.
#[derive(Default)]
pub struct Tabs {
    inner: Mutex<Desk>,
    pub count: AtomicUsize,
}

#[derive(Default)]
struct Desk {
    model: Model,
    failed: HashSet<String>,
    processes: HashMap<String, Handle>,
    confirming: HashSet<String>,
    preferred: Option<String>,
    /// What the strip of each window was told last.
    told: HashMap<String, Value>,
    /// Windows the player keeps above other programs.
    on_top: HashSet<String>,
}

impl Tabs {
    /// For reading and changing. The look around that this rings for waits for the lock, so it sees the change.
    fn change(&self) -> MutexGuard<'_, Desk> {
        let desk = self.inner.lock().unwrap();
        pulse::ring();
        desk
    }

    /// How many games have texts that are not saved.
    pub(super) fn unsaved(&self) -> usize {
        self.inner.lock().unwrap().model.unsaved_count()
    }

    /// The windows whose strip shows something else than it should.
    pub(super) fn stale(&self, app: &AppHandle) -> Vec<String> {
        let desk = self.inner.lock().unwrap();
        let mut groups = desk.model.groups();
        groups.retain(|g| desk.view(app, g).is_ok_and(|now| desk.told.get(g) != Some(&now)));
        groups
    }
}

fn unique() -> Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes.iter().map(|v| format!("{v:02x}")).collect())
}

fn launcher(app: &AppHandle) {
    show_launcher(app, true);
}

/// `asked` is false when the games ended by themselves: the player can be in another program by then.
fn show_launcher(app: &AppHandle, asked: bool) {
    if let Some(w) = app.get_webview_window("launcher") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = if asked {
            w.set_focus()
        } else {
            crate::raise(&w.as_ref().window())
        };
    }
}

fn create(app: &AppHandle, group: &str) -> Result<()> {
    let handle = app.clone();
    let name = group.to_owned();
    views::create(app, group, move || {
        let tabs = handle.state::<Tabs>();
        let mut desk = tabs.change();
        let ids = desk.model.ids(&name);
        if ids.len() > 1 || ids.iter().any(|id| desk.model.unsaved(id)) {
            desk.confirming.insert(name.clone());
            desk.ask(&handle, &name, true);
            // The question is answered with the keyboard too.
            let _ = views::focus_strip(&handle, &name);
        } else if let Some(id) = ids.first() {
            desk.close(&handle, id);
        }
    })
}

// Never wait on the layout lock on Tauri's main thread. Window operations
// can synchronously call back to that thread, including during reparenting.
pub fn start(app: AppHandle, cmd: Command, name: String, asks: bool) -> Result<()> {
    let id = unique()?;
    let key = id.clone();
    let tabs = app.state::<Tabs>();
    let mut desk = tabs.change();
    let handle = app.clone();
    let profile = name.clone();
    let child = tab_process::start(cmd, name, asks, move |event| {
        let tabs = handle.state::<Tabs>();
        let mut desk = tabs.change();
        match event {
            Event::Exit(ok) => {
                let open = desk.processes.contains_key(&key);
                let failed = desk.failed.remove(&key);
                desk.close(&handle, &key);
                drop(desk);
                handle
                    .state::<Launcher>()
                    .session(profile.clone(), Some(!failed && (ok || !open)));
                if tabs.count.fetch_sub(1, Ordering::SeqCst) == 1 {
                    show_launcher(&handle, false);
                }
            }
            Event::Ready(url) => {
                if desk.open(&handle, &key, &profile, url).is_err() {
                    crate::debug("Could not create profile tab");
                    // Keep a failure marker until Exit so launch errors are reported.
                    desk.failed.insert(key.clone());
                    desk.close(&handle, &key);
                }
            }
            Event::Status(flags) => desk.model.status(&key, flags),
            Event::Unsaved(unsaved) => desk.model.set_unsaved(&key, unsaved),
            Event::Focus => {
                // The player chose a notice of this game, so the window comes forward.
                if desk.select(&handle, &key).is_ok() {
                    if let Some(g) = desk.model.group(&key) {
                        views::force(&handle, &g);
                    }
                }
            }
            Event::Resize(delta) => {
                if let Some(g) = desk.model.group(&key) {
                    // A script sizes its own window. With other games in it,
                    // the size is the player's.
                    if desk.model.shown(&g) == [key.as_str()] {
                        let _ = views::resize(&handle, &g, delta);
                    }
                }
            }
        }
    })?;
    tabs.count.fetch_add(1, Ordering::SeqCst);
    desk.processes.insert(id, child);
    Ok(())
}

/// Closes every tab as its own close button does, so that scripts end and profiles are saved.
/// Waits until the clients are gone. False if one is still there after `limit`.
pub(super) fn close_all(app: &AppHandle, limit: Duration) -> bool {
    let tabs = app.state::<Tabs>();
    let end = Instant::now() + limit;
    loop {
        {
            let mut desk = tabs.change();
            for id in desk.processes.keys().cloned().collect::<Vec<_>>() {
                desk.close(app, &id);
            }
        }
        if tabs.count.load(Ordering::SeqCst) == 0 {
            return true;
        }
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A console page is ready to hear about its window.
pub(super) fn loaded(app: &AppHandle, id: &str) {
    let tabs = app.state::<Tabs>();
    let desk = tabs.change();
    if let Some(group) = desk.model.group(id) {
        desk.tell(app, &group);
    }
}

/// The window came to a display with another scale, so its strip has another height.
pub(super) fn rescaled(app: &AppHandle, group: &str) {
    let tabs = app.state::<Tabs>();
    let desk = tabs.change();
    desk.tell(app, group);
}

/// Handles a request from inside a console: a tab key, a click on a game next to the active
/// one, or the window menu. All but the click are obeyed from the active tab only.
pub(super) fn shortcut(app: &AppHandle, id: &str, key: &str) {
    let tabs = app.state::<Tabs>();
    let mut desk = tabs.change();
    let Some(group) = desk.model.group(id) else { return };
    if key == "mist-Pane" {
        // The click already gave it the keyboard. A late one must not bring back
        // a tab that has left the screen.
        if desk.model.shown(&group).iter().any(|entry| entry == id) && desk.model.select(id).is_ok() {
            desk.tell(app, &group);
        }
        return;
    }
    if desk.model.active(&group).as_deref() != Some(id) || desk.confirming.contains(&group) && key != "mist-F6" {
        return;
    }
    let forward = match key {
        "mist-F6" => {
            if views::strip_shown(app, &group) {
                let _ = views::focus_strip(app, &group);
            }
            return;
        }
        "mist-Connections" => {
            desk.preferred = Some(group);
            launcher(app);
            return;
        }
        "mist-MoveTab" => {
            let entries = tab_menu::windows(&desk.model, &group);
            let strip = app.get_webview(&format!("strip-{group}"));
            drop(desk);
            if let Some(strip) = strip.filter(|_| !entries.is_empty()) {
                // The choice goes through the strip, which must know the tab by then.
                views::refresh_strip(app, &group);
                if tab_menu::show(&strip, &group, id, &entries, None).is_err() {
                    crate::debug("Could not show the window menu");
                }
            }
            return;
        }
        "mist-OnTop" | "mist-NotOnTop" => {
            let on = key == "mist-OnTop";
            if views::keep_on_top(app, &group, on).is_ok() {
                if on {
                    desk.on_top.insert(group.clone());
                } else {
                    desk.on_top.remove(&group);
                }
            }
            desk.tell(app, &group);
            return;
        }
        "mist-PageDown" => true,
        "mist-PageUp" => false,
        _ => return,
    };
    let ids = desk.model.ids(&group);
    if ids.len() < 2 {
        return;
    }
    if let Some(index) = ids.iter().position(|entry| entry == id) {
        let next = if forward { index + 1 } else { index + ids.len() - 1 };
        let _ = desk.select(app, &ids[next % ids.len()]);
    }
}

impl Desk {
    fn open(&mut self, app: &AppHandle, id: &str, name: &str, url: tauri::Url) -> Result<()> {
        let state = app.state::<Launcher>();
        let data = crate::webview_directory(state.portable.then_some(state.directory.as_path()), "game")
            .map_err(|e| e.to_string())?;
        let existing = self
            .preferred
            .clone()
            .filter(|g| self.model.active(g).is_some())
            .or_else(|| self.model.groups().into_iter().next());
        let first = existing.is_none();
        let group = match existing {
            Some(g) => g,
            None => {
                let g = unique()?;
                create(app, &g)?;
                g
            }
        };
        views::count(app, &group, self.model.ids(&group).len() + 1);
        if let Err(e) =
            views::attach(app, &group, id, url, data).and_then(|_| views::activate(app, &group, id, &[id.into()]))
        {
            let _ = views::remove(app, id);
            self.refresh(app, &group);
            return Err(e);
        }
        self.model.add(&group, id, name)?;
        if first {
            self.tell_all(app);
        } else {
            self.tell(app, &group);
            views::refresh_strip(app, &group);
        }
        self.preferred = Some(group);
        Ok(())
    }

    fn tell(&self, app: &AppHandle, g: &str) {
        if let Some(active) = self.model.active(g) {
            let others = self.model.groups().len() > 1;
            views::tell(app, &active, &self.model.shown(g), self.on_top.contains(g), others);
        }
    }

    /// After a window came or went: the others offer to move a tab there, or no longer.
    fn tell_all(&self, app: &AppHandle) {
        for g in self.model.groups() {
            self.tell(app, &g);
        }
    }

    /// Shows or hides the strip of window `g`, and has its page make room or take it back.
    fn settle(&self, app: &AppHandle, g: &str) {
        if let Some(active) = self.model.active(g) {
            views::settle(app, g, &active);
            self.tell(app, g);
        }
    }

    /// The strip has a question or an error, which also shows with one tab, or no longer.
    fn ask(&self, app: &AppHandle, g: &str, on: bool) {
        views::asking(app, g, on);
        self.settle(app, g);
    }

    /// Puts the active tab and those next to it on screen.
    fn activate(&self, app: &AppHandle, g: &str) -> Result<()> {
        let active = self.model.active(g).ok_or("Missing active tab")?;
        let changed = views::count(app, g, self.model.ids(g).len());
        views::activate(app, g, &active, &self.model.shown(g))?;
        self.tell(app, g);
        if changed {
            views::refresh_strip(app, g);
        }
        Ok(())
    }

    /// Switches to a changed layout of window `g`, or keeps the old one if it cannot be shown.
    fn show(&mut self, app: &AppHandle, g: &str, next: Model) -> Result<()> {
        let old = std::mem::replace(&mut self.model, next);
        if let Err(e) = self.activate(app, g) {
            self.model = old;
            let _ = self.activate(app, g);
            return Err(e);
        }
        self.preferred = Some(g.into());
        Ok(())
    }

    fn refresh(&mut self, app: &AppHandle, g: &str) {
        if self.model.active(g).is_some() {
            let _ = self.activate(app, g);
        } else {
            self.confirming.remove(g);
            self.on_top.remove(g);
            self.told.remove(g);
            // Before Windows picks another program to get the keyboard of the last window.
            if self.model.groups().is_empty() && views::in_front_of(app, g) {
                launcher(app);
            }
            let _ = views::destroy(app, g);
            self.tell_all(app);
        }
    }

    fn close(&mut self, app: &AppHandle, id: &str) {
        if let Some(g) = self.model.group(id) {
            let shown = self.model.shown(&g).iter().any(|entry| entry == id);
            let _ = self.model.remove(id);
            let _ = views::remove(app, id);
            if shown {
                self.refresh(app, &g);
            } else if views::count(app, &g, self.model.ids(&g).len()) {
                self.settle(app, &g);
            }
        }
        self.processes.remove(id);
    }

    fn select(&mut self, app: &AppHandle, id: &str) -> Result<()> {
        let g = self.model.group(id).ok_or("Missing tab")?;
        let mut next = self.model.clone();
        next.select(id)?;
        self.show(app, &g, next)
    }

    fn relocate(&mut self, app: &AppHandle, id: &str, to: &str, before: &str) -> Result<()> {
        let from = self.model.group(id).ok_or("Missing source")?;
        let mut next = self.model.clone();
        next.move_to(id, to, before)?;
        if from != to {
            let new = self.model.active(to).is_none();
            if new {
                create(app, to)?;
            }
            if let Err(e) = views::transfer(app, id, &from, to) {
                if new {
                    let _ = views::destroy(app, to);
                }
                return Err(e);
            }
            self.model = next;
            self.refresh(app, &from);
            self.preferred = Some(to.to_string());
            self.activate(app, to)?;
            if new {
                self.tell_all(app);
            }
            return Ok(());
        }
        self.model = next;
        Ok(())
    }

    fn action(&mut self, app: &AppHandle, g: &str, action: &str, id: &str, target: &str) -> Result<Value> {
        if self.model.active(g).is_none() {
            return Err("Window closed".into());
        }
        let local = self.model.group(id).as_deref() == Some(g);
        match action {
            "list" => {}
            "launcher" => {
                self.preferred = Some(g.into());
                launcher(app);
            }
            "select" if local => self.select(app, id)?,
            "focusGame" if !self.confirming.contains(g) => {
                self.activate(app, g)?;
            }
            "beside" | "alone" if local => {
                let mut next = self.model.clone();
                if action == "beside" {
                    next.beside(id, target)?;
                } else {
                    next.alone(id)?;
                }
                self.show(app, g, next)?;
            }
            // While the player drags a divider. `keepSizes` follows when it is let go.
            "size" => {
                let at = match target {
                    "even" => None,
                    at => Some(at.parse().map_err(|_| "Invalid size")?),
                };
                views::divide(app, g, id, at)?;
            }
            "keepSizes" => views::keep_sizes(app, g),
            "close" if local => self.close(app, id),
            "detach" if local && self.model.ids(g).len() > 1 => self.relocate(app, id, &unique()?, "")?,
            "move" if local && self.model.active(target).is_some() => self.relocate(app, id, target, "")?,
            "reorder" if local => self.relocate(app, id, g, target)?,
            "receive" => self.relocate(app, id, g, target)?,
            "cancelClose" => {
                self.confirming.remove(g);
                self.ask(app, g, false);
                self.activate(app, g)?;
            }
            "asking" | "answered" => self.ask(app, g, action == "asking"),
            "closeWindow" if self.model.ids(g).join(",") == target => {
                for key in self.model.ids(g) {
                    self.close(app, &key);
                }
            }
            _ => return Err("Invalid tab action".into()),
        }
        let state = self.view(app, g)?;
        self.told.insert(g.into(), state.clone());
        Ok(state)
    }

    /// What the strip of window `g` shows.
    fn view(&self, app: &AppHandle, g: &str) -> Result<Value> {
        let mut state = self.model.view(g);
        state["confirmClose"] = self.confirming.contains(g).into();
        state["dividers"] = serde_json::to_value(views::dividers(app, g)).map_err(|e| e.to_string())?;
        Ok(state)
    }
}

/// The only command open to a tab strip. The window comes from the caller's label, so one strip cannot act
/// for another.
#[tauri::command]
pub async fn profile_tabs(
    app: AppHandle,
    webview: tauri::Webview,
    action: String,
    id: String,
    target: String,
) -> Result<Value> {
    let group = webview
        .label()
        .strip_prefix("strip-")
        .ok_or("Not a tab strip")?
        .to_owned();
    tauri::async_runtime::spawn_blocking(move || {
        let tabs = app.state::<Tabs>();
        let mut desk = tabs.change();
        if action != "menu" {
            return desk.action(&app, &group, &action, &id, &target);
        }
        if desk.model.group(&id).as_deref() != Some(&group) {
            return Err("Invalid tab action".into());
        }
        let entries = tab_menu::entries(&desk.model, &id)?;
        let state = desk.action(&app, &group, "list", "", "");
        drop(desk);
        // The strip must not wait: the choice comes back to it as an event.
        std::thread::spawn(move || {
            if tab_menu::show(&webview, &group, &id, &entries, Some(&target)).is_err() {
                crate::debug("Could not show the tab menu");
            }
        });
        state
    })
    .await
    .map_err(|e| e.to_string())?
}
