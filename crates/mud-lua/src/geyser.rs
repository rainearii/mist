// Ported from Mudlet src/TLuaInterpreterUI.cpp, src/Host.cpp,
// src/TMainConsole.cpp (createMiniConsole, setUserWindowTitle),
// src/TNullConsoleFrontend.cpp at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2026 by Stephen Lyons,
// 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris Leacy,
// 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2025 by Lecker Kebap,
// 2018 by Huadong Qi, 2026 by Vadim Peretokin. GPL-2.0-or-later upstream;
// this port GPL-3.0-or-later.

//! Headless layout using Mudlet's Geyser scripts and the widget operations
//! they call in TLuaInterpreterUI. The host reads the final pixel geometry.
mod ancestry;
mod editors;
mod frames;
mod layout;
pub mod movies;
pub mod own_windows;
#[cfg(test)]
mod pane_tests;
pub(crate) mod qss;
use crate::console::{SharedWindows, Windows};
use crate::{ret, warn, Args, Registrar, Ret};
pub use editors::TextEdit;
use mlua::{Function, Lua, MultiValue, Table, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};

struct RetiredDock {
    name: String,
    floating: bool,
    sheet: String,
}

#[derive(Default)]
pub struct Widgets {
    label_sheets: qss::LabelSheets,
    frame_edges: [i32; 4],
    frames: Vec<mud_core::mxp::frames::Frame>,
    pub(crate) layout_path: Option<std::path::PathBuf>,
    saved_layout: Option<std::collections::BTreeMap<String, layout::Placement>>,
    loading: bool,
    pub(crate) own: own_windows::OwnWindows,
    // Only a top-level call can finish without checking sibling panes.
    resize_depth: usize,
    local_handled: bool,
    scrolled_panes: bool,
    pub items: HashMap<String, Widget>,
    // Mudlet keeps scroll boxes, command lines and text edits in a name space
    // each. `items` holds the one a by-name lookup answers with; the rest wait here.
    shadowed: HashMap<String, Vec<Widget>>,
    // Parents of what deleted user windows held, destroyed on the next turn.
    doomed: HashMap<String, RetiredDock>,
    pub main_command_geometry: Option<CommandGeometry>,
    pub command_lines: HashMap<String, CommandLine>,
    // One map view per profile, independent of the Lua object's name.
    pub mapper: Option<Widget>,
    default_map_title: String,
    stack_serial: i64,
    pub diagnostics: Vec<String>,
    /// Hosts with a live debug console can stream messages instead of buffering them.
    pub diagnostic_sink: Option<fn(&str)>,
    /// Optional synchronous host layout for windows without a renderer.
    pub layout_docks: Option<fn(&mut Windows)>,
}

#[derive(Default)]
pub struct Widget {
    pub(crate) frame: bool,
    frame_resized: bool,
    frame_moved: bool,
    pub kind: &'static str,
    pub parent: String,
    /// Higher values draw in front of siblings.
    pub stack_order: i64,
    pub title: String,
    pub dock: &'static str,
    pub auto_dock: bool,
    pub restore_layout: bool,
    console_id: u64,
    reported_size: Option<(i32, i32)>,
    pane: PaneReport,
    pub position: (i32, i32),
    pub size: (i32, i32),
    pub visible: bool,
    pub text: String,
    pub(crate) text_assigned: bool,
    pub style: String,
    /// The request that the next size or family setter compares against.
    pub(crate) requested_font: Option<(String, i32)>,
    /// The console font beneath the text pane's temporary sheet.
    pub(crate) font_before_sheet: Option<(String, i32)>,
    pub tooltip: String,
    pub fill: [u8; 4],
    pub clickthrough: bool,
    pub scroll_bar: bool,
    pub horizontal_scroll_bar: bool,
    pub command_line: bool,
    callbacks: HashMap<&'static str, Function>,
    pub text_edit: Option<TextEdit>,
    pub live_region: String,
    pub accessible_name: String,
    pub accessible_role: String,
    pub accessible_value: Option<(f64, f64, f64)>,
}

/// What a console pane last told `sysConsoleSizeChanged` listeners.
#[derive(Default)]
struct PaneReport {
    /// What makes Qt resize the pane; a font change alone does not.
    laid_out: Option<PaneLayout>,
    /// A resize that a hidden pane is sent only as it shows.
    owed: bool,
    sent: Option<(i32, i32, i32)>,
}

#[derive(Default, PartialEq)]
struct PaneLayout {
    size: (i32, i32),
    command_line: bool,
    split: bool,
    timestamps: bool,
}

/// TNullConsoleFrontend::reportConsoleSize: raises `sysConsoleSizeChanged`
/// for each visible miniconsole or user window whose grid changed. Call it
/// with no borrow of `shared` held, because the handlers use the windows.
pub(crate) fn sync_console_sizes(lua: &Lua, shared: &SharedWindows) {
    let mut scrolled = false;
    let mut changed = Vec::new();
    {
        let Ok(mut w) = shared.try_borrow_mut() else { return };
        // This registry includes MXP frames and excludes ordinary labels.
        for name in w.consoles.keys() {
            let Some((layout, is_scrolled)) = pane_change(&w, name) else {
                continue;
            };
            scrolled |= is_scrolled;
            changed.extend(layout.map(|layout| (name.clone(), layout)));
        }
        w.widgets.scrolled_panes = scrolled;
        // A handler can delete a sibling. Preserve the original widget-map
        // order for batches, without scanning every label for a single resize.
        if changed.len() > 1 {
            let mut pending: HashMap<_, _> = changed.into_iter().collect();
            changed = w
                .widgets
                .items
                .keys()
                .filter_map(|name| pending.remove_entry(name))
                .collect();
        }
    }
    report_panes(lua, shared, changed);
}

/// [`sync_console_sizes`] after a call that changed the console `name` only.
/// Looks at the other panes just when something else can have changed them.
pub(crate) fn sync_console_size(lua: &Lua, shared: &SharedWindows, name: &str) {
    // A pane without a name shows the main console.
    let name = if name == "main" { "" } else { name };
    let changed = {
        let Ok(mut w) = shared.try_borrow_mut() else { return };
        if !w.widgets.only_named_pane_changes(0) {
            drop(w);
            return sync_console_sizes(lua, shared);
        }
        let Some((layout, scrolled)) = pane_change(&w, name) else {
            return;
        };
        w.widgets.scrolled_panes = scrolled;
        layout.map(|layout| (name.to_owned(), layout))
    };
    report_panes(lua, shared, changed.into_iter().collect());
}

/// The new layout of a console pane that has a size to report, and whether
/// the pane is scrolled back. `None` for anything but a console pane.
fn pane_change(w: &Windows, name: &str) -> Option<(Option<PaneLayout>, bool)> {
    let console = w.consoles.get(name)?;
    let item = w.widgets.items.get(name)?;
    #[cfg(test)]
    pane_tests::VISITS.set(pane_tests::VISITS.get() + 1);
    // sysConsoleSizeChanged "main" speaks of the main console only.
    if name == "main" || !matches!(item.kind, "miniconsole" | "userwindow") {
        return None;
    }
    let console = if name.is_empty() { &w.main } else { console };
    let layout = PaneLayout {
        size: w.user_window_sizes.get(name).copied().unwrap_or(item.size),
        command_line: item.command_line,
        split: crate::console::is_split(console),
        timestamps: console.show_timestamps,
    };
    let moved = item.pane.laid_out.as_ref() != Some(&layout);
    let due = moved || (item.pane.owed && w.widgets.is_visible(item));
    Some((due.then_some(layout), console.scroll_row.is_some()))
}

fn report_panes(lua: &Lua, shared: &SharedWindows, mut changed: Vec<(String, PaneLayout)>) {
    if changed.is_empty() {
        return;
    }
    {
        let mut w = shared.borrow_mut();
        for (name, layout) in &mut changed {
            let item = w.widgets.items.get_mut(name).unwrap();
            item.pane.laid_out = Some(std::mem::take(layout));
            item.pane.owed = true;
        }
        w.widgets.resize_depth += 1;
    }
    // Handlers can resize, hide or delete any of these, so look again.
    for (name, _) in changed {
        report_pane(lua, shared, &name);
    }
    shared.borrow_mut().widgets.resize_depth -= 1;
}

fn report_pane(lua: &Lua, shared: &SharedWindows, name: &str) {
    let report = {
        let Ok(mut w) = shared.try_borrow_mut() else { return };
        let Some(item) = w.widgets.items.get(name) else {
            return;
        };
        if !item.pane.owed || !w.widgets.is_visible(item) {
            return;
        }
        let Some((columns, rows)) = crate::console::grid_size(&w, name) else {
            return;
        };
        let stamps = w.console(name).is_some_and(|console| console.show_timestamps);
        w.widgets
            .items
            .get_mut(name)
            .unwrap()
            .pane
            .take_grid((columns, rows), stamps)
    };
    if let Some(grid) = report {
        notify_grid(lua, shared, name, grid);
    }
}

impl PaneReport {
    fn take_grid(&mut self, (columns, rows): (i32, i32), stamps: bool) -> Option<(i32, i32, i32)> {
        const TIMESTAMP_COLUMNS: i32 = 13; // "13:37:42.123 "
        let grid = (columns, rows, if stamps { TIMESTAMP_COLUMNS } else { 0 });
        self.owed = false;
        if columns == 0 || self.sent == Some(grid) {
            return None;
        }
        self.sent = Some(grid);
        Some(grid)
    }
}

fn notify_grid(lua: &Lua, shared: &SharedWindows, name: &str, report: (i32, i32, i32)) {
    const EVENT: &str = "sysConsoleSizeChanged";
    let result = lua
        .globals()
        .get::<Option<Function>>("raiseEvent")
        .and_then(|raise| match raise {
            Some(raise) => raise.call::<()>((EVENT, name, report.0, report.1, report.2)),
            None => Ok(()),
        });
    crate::console::report_event_error(shared, EVENT, result);
}

/// Registers a function that can change the size of a console pane.
fn add_resizing(
    r: &Registrar<'_>,
    name: &'static str,
    windows: &SharedWindows,
    f: impl Fn(&Lua, &SharedWindows, &Args) -> Ret + 'static,
) -> mlua::Result<()> {
    let shared = windows.clone();
    r.define(name, move |lua, a| {
        // A nested handler may observe a partially delivered batch. Always
        // finish pending panes there, and when frames, dock layout or output
        // into a scrolled buffer can have changed other panes.
        let previous = if let Ok(mut w) = shared.try_borrow_mut() {
            w.widgets.resize_depth += 1;
            std::mem::take(&mut w.widgets.local_handled)
        } else {
            return f(lua, &shared, a);
        };
        let result = f(lua, &shared, a);
        let skip = {
            let mut w = shared.borrow_mut();
            std::mem::replace(&mut w.widgets.local_handled, previous) && w.widgets.local_resize() && result.is_ok()
        };
        if !skip {
            sync_console_sizes(lua, &shared);
        }
        shared.borrow_mut().widgets.resize_depth -= 1;
        result
    })
}

/// Lets a function that takes the windows themselves go to [`add_resizing`].
fn borrowing(f: fn(&Lua, &mut Windows, &Args) -> Ret) -> impl Fn(&Lua, &SharedWindows, &Args) -> Ret {
    move |lua, shared, a| {
        let mut w = shared
            .try_borrow_mut()
            .map_err(|_| mlua::Error::runtime(format!("{}: called while its state is in use", a.func())))?;
        f(lua, &mut w, a)
    }
}

impl Widgets {
    fn local_resize(&self) -> bool {
        self.only_named_pane_changes(1)
    }

    /// Whether a call at this resize depth can change no pane but its own.
    fn only_named_pane_changes(&self, depth: usize) -> bool {
        self.resize_depth == depth && self.frames.is_empty() && self.layout_docks.is_none() && !self.scrolled_panes
    }
}

impl Widget {
    // Hidden docks accumulate geometry changes until their next show.
    // Mark the size before dispatch because handlers can resize again.
    fn take_resize(&mut self) -> Option<(i32, i32)> {
        if self.kind != "userwindow" || !self.visible || self.reported_size == Some(self.size) {
            return None;
        }
        self.reported_size = Some(self.size);
        Some(self.size)
    }

    pub fn has_callback(&self, setter: &str) -> bool {
        self.callbacks.contains_key(setter)
    }
    pub fn has_click_callback(&self) -> bool {
        self.callbacks.contains_key("setLabelClickCallback")
    }
}

/// Mudlet keeps geometry within Qt's own bounds, half of QWIDGETSIZE's range.
const LIMIT: i32 = 1 << 29;

fn bounded(value: f64) -> i32 {
    value.clamp(f64::from(-LIMIT), f64::from(LIMIT)) as i32
}

fn bounded_pair((x, y): (i32, i32)) -> (i32, i32) {
    (x.clamp(-LIMIT, LIMIT), y.clamp(-LIMIT, LIMIT))
}

/// Whether a window can hold elements. As a parent, "main" (or "") is always
/// the main window, never an element of that name.
fn is_container(w: &Windows, parent: &str) -> bool {
    matches!(parent, "" | "main") || matches!(element_kind(w, parent), Some("userwindow" | "scrollbox"))
}

/// What windowType answers: the main console wins its two names.
fn kind(w: &Windows, name: &str) -> Option<&'static str> {
    if name == "main" || name.is_empty() {
        Some("main")
    } else {
        element_kind(w, name)
    }
}

/// What is registered under a name. An element may be called "main"; it lives
/// beside the main console, which is in none of these maps.
fn element_kind(w: &Windows, name: &str) -> Option<&'static str> {
    if w.user_window_sizes.contains_key(name) {
        Some("userwindow")
    } else if w.labels.contains_key(name) {
        Some("label")
    } else if let Some(c) = w.consoles.get(name) {
        Some(if c.is_buffer { "buffer" } else { "miniconsole" })
    } else {
        w.widgets.items.get(name).map(|item| item.kind)
    }
}

fn new_console_id() -> u64 {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

fn create(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let new_kind = match a.func() {
        "createLabel" => "label",
        "createTextEdit" => "textedit",
        "createCommandLine" => "commandline",
        "createMiniConsole" => "miniconsole",
        _ => "scrollbox",
    };
    let named = if matches!(new_kind, "commandline" | "textedit") {
        a.len() > 5
    } else {
        a.raw_string(2).is_some()
    };
    let parent = if named {
        a.string(1, "window name")?
    } else {
        "main".to_owned()
    };
    let parent = if parent.eq_ignore_ascii_case("main") {
        "main".to_owned()
    } else {
        parent
    };
    let i = if named { 2 } else { 1 };
    let name = a.string(i, "name")?;
    let (position, size) = if new_kind == "label" {
        let position = (a.int(i + 1, "label x-coordinate")?, a.int(i + 2, "label y-coordinate")?);
        let size = (a.int(i + 3, "label width")?, a.int(i + 4, "label height")?);
        for (pos, field) in [(i + 5, "label fillBackground"), (i + 6, "label clickthrough")] {
            if a.len() >= pos && !matches!(a.get(pos), Some(Value::Boolean(_))) && a.to_number(pos).is_none() {
                return Err(a.type_error(pos, field, "boolean/number (0/1)", false));
            }
        }
        (position, size)
    } else {
        (
            (a.int(i + 1, "x")?, a.int(i + 2, "y")?),
            (a.int(i + 3, "width")?, a.int(i + 4, "height")?),
        )
    };
    let (position, size) = (bounded_pair(position), bounded_pair(size));
    if name.is_empty() {
        let noun = match new_kind {
            "commandline" => "commandLine",
            "textedit" => "text edit",
            other => other,
        };
        return ret(
            lua,
            (false, format!("a {noun} cannot have an empty string as its name")),
        );
    }
    if !is_container(w, &parent) || (parent == name && name != "main") {
        return ret(lua, (false, format!("window '{parent}' not found")));
    }
    if new_kind == "scrollbox" && nested_under(&w.widgets, &parent, &name) {
        return warn(
            lua,
            format!("element '{name}' cannot be moved into itself or into one of its own children"),
        );
    }
    // Mudlet allows a command line named "main" too, but here its input state
    // would be the main command line's, so it stays refused.
    if new_kind == "commandline" && name == "main" {
        return warn(lua, "name 'main' is taken by the main window");
    }
    // A name can be a scroll box, a command line and a text edit at once.
    let sharing = element_kind(w, &name).is_some_and(|held| held != new_kind && plain_rank(held).is_some())
        && plain_rank(new_kind).is_some();
    let mut set_aside = None;
    if sharing {
        let waiting = w.widgets.shadowed.get(&name);
        if waiting.is_some_and(|list| list.iter().any(|item| item.kind == new_kind)) {
            let noun = if new_kind == "commandline" {
                "commandLine"
            } else {
                "text edit"
            };
            return ret(lua, (false, format!("couldn't create {noun}")));
        }
        set_aside = w.widgets.items.remove(&name);
    }
    // Mudlet keeps labels apart from every other kind of element, and makes
    // a second miniconsole or scroll box of one name move the first.
    let mut moved = None;
    let refusal = match (element_kind(w, &name), new_kind) {
        (None, _) => None,
        (Some("label"), "label") => Some(format!("label '{name}' already exists")),
        (Some("label"), _) => Some(format!("label with the name '{name}' already exists")),
        (Some("miniconsole" | "userwindow" | "buffer"), "label") => Some(format!(
            "a miniconsole/userwindow with the name '{name}' already exists"
        )),
        (Some("scrollbox" | "commandline" | "textedit"), "label") => Some(format!(
            "a scroll box, command line or text edit with the name '{name}' already exists"
        )),
        (Some("commandline"), "commandline") => Some("couldn't create commandLine".to_owned()),
        (Some("textedit"), "textedit") => Some("couldn't create text edit".to_owned()),
        (Some(held), _) if held == new_kind => {
            let noun = if held == "scrollbox" { "scrollBox" } else { held };
            moved = Some(format!("{noun} '{name}' already exists, moving/resizing '{name}'"));
            None
        }
        (Some(held), _) => return warn(lua, format!("name '{name}' is taken by a {held}")),
    };
    if let Some(refusal) = refusal {
        return ret(lua, (false, refusal));
    }
    if new_kind == "commandline" {
        let born = w.widgets.born_command_line();
        w.widgets.command_lines.entry(name.clone()).or_insert(born);
    }
    if new_kind == "label" {
        w.labels.entry(name.clone()).or_default();
    }
    if new_kind == "miniconsole" {
        let wide = w.main.buffer.wide_ambiguous;
        let console = w.consoles.entry(name.clone()).or_insert_with(|| {
            // Only the main console and user windows start with a scroll bar.
            let mut console = mud_core::Console::new();
            console.scroll_bar = false;
            // TMainConsole::createMiniConsole: setFontSize(12).
            console.font_size = 12;
            console.buffer.wrap_at = mud_core::buffer::NO_WRAP;
            console
        });
        console.buffer.wide_ambiguous = wide;
    }
    let item = w.widgets.items.entry(name.clone()).or_default();
    // Host::createScrollBox resizes an existing box in its current parent.
    if new_kind == "scrollbox" && moved.is_some() {
        item.position = position;
        item.size = size;
        return ret(lua, (false, moved.unwrap_or_default()));
    }
    let changed_parent = item.parent != parent;
    if item.stack_order == 0 || changed_parent {
        w.widgets.stack_serial += 1;
        item.stack_order = w.widgets.stack_serial;
    }
    if new_kind == "textedit" {
        item.text_edit.get_or_insert_with(TextEdit::new);
    }
    if new_kind == "label" && item.kind.is_empty() {
        // TLabel starts on this grey whether or not it fills its background, and
        // keeps it in its own sheet, so an application sheet does not repaint it.
        item.fill = [32, 32, 32, 255];
        item.style = qss::with_background_color("", item.fill);
    }
    if new_kind == "miniconsole" && moved.is_none() {
        item.console_id = new_console_id();
    }
    item.kind = new_kind;
    item.position = position;
    item.size = size;
    item.parent = parent;
    item.visible = true;
    if let Some(mut other) = set_aside {
        // Host::windowType: the scroll box answers first, then the command line.
        if plain_rank(other.kind) < plain_rank(new_kind) {
            std::mem::swap(item, &mut other);
        }
        w.widgets.shadowed.entry(name.clone()).or_default().push(other);
    }
    if new_kind == "scrollbox" {
        restyle_minis(w, Some(&name));
    } else if new_kind == "label" {
        restyle_label(w, &name);
    } else if new_kind == "miniconsole" {
        if moved.is_some() {
            apply_sheet_font(w, &name);
        } else {
            // Creating a mini console explicitly sets its size to 12.
            let family = w.consoles[&name].font_family.clone();
            set_console_font(w, &name, (family, 12), false);
        }
    }
    match moved {
        Some(message) => ret(lua, (false, message)),
        None => ret(lua, true),
    }
}

// TConsole::setFont tells scripts of a new mini console's size before the call
// returns. Moving one tells them nothing.
fn create_mini_console(lua: &Lua, shared: &SharedWindows, a: &Args) -> Ret {
    let result = borrowing(create)(lua, shared, a)?;
    if !matches!(result.front(), Some(Value::Boolean(true))) {
        return Ok(result);
    }
    let name = a.string(if a.raw_string(2).is_some() { 2 } else { 1 }, "name")?;
    let (id, family, size) = {
        let w = shared.borrow();
        let console = &w.consoles[&name];
        (
            w.widgets.items[&name].console_id,
            console.font_family.clone(),
            console.font_size,
        )
    };
    // TNullConsoleFrontend::addMiniConsole sends the event before applying
    // the pane rule. A handler may delete the console or replace it.
    let event = lua.globals().get::<Option<Function>>("raiseEvent").and_then(|raise| {
        if let Some(raise) = raise {
            raise.call::<()>(("sysFontChangeEvent", name.as_str(), family, size))?;
        }
        Ok(())
    });
    crate::console::report_event_error(shared, "sysFontChangeEvent", event);
    let mut w = shared.borrow_mut();
    if w.widgets.items.get(&name).is_some_and(|item| item.console_id == id) {
        apply_sheet_font(&mut w, &name);
    }
    Ok(result)
}

fn deleted_while_opening(lua: &Lua, name: &str) -> Ret {
    warn(
        lua,
        format!("userwindow '{name}' was deleted while it was being opened"),
    )
}

/// A console's own style is sampled only when setting a font. Its text
/// pane is restyled independently whenever the containing sheet changes.
pub(crate) fn console_rule(w: &Windows, name: &str) -> (Option<String>, Option<i32>) {
    let Some(sheet) = window_sheet(w, name).filter(|sheet| !sheet.is_empty()) else {
        return (None, None);
    };
    qss::window_font(&sheet, &w.widgets.console_chain(name, false))
}

pub(crate) fn set_console_font(w: &mut Windows, name: &str, font: (String, i32), apply_pane: bool) {
    let (family, size) = console_rule(w, name);
    let console = w.consoles.get_mut(name).expect("existing console");
    console.font_family = family.unwrap_or_else(|| font.0.clone());
    console.font_size = size.unwrap_or(font.1);
    if let Some(item) = w.widgets.items.get_mut(name) {
        item.requested_font = Some(font);
        item.font_before_sheet = None;
    }
    if apply_pane {
        apply_sheet_font(w, name);
    }
}

/// TNullConsoleFrontend::applyUserWindowSheetFont. A sheet's font covers the
/// script's one, which comes back when the sheet no longer names a font.
pub(crate) fn apply_sheet_font(w: &mut Windows, name: &str) {
    #[cfg(test)]
    pane_tests::FONTS.set(pane_tests::FONTS.get() + 1);
    let Some(sheet) = window_sheet(w, name) else {
        return;
    };
    let (family, size) = qss::window_font(&sheet, &w.widgets.console_chain(name, true));
    let (Some(item), Some(console)) = (w.widgets.items.get_mut(name), w.consoles.get_mut(name)) else {
        return;
    };
    let covered = item.font_before_sheet.take();
    if covered.is_none() && family.is_none() && size.is_none() {
        return;
    }
    let own = covered.unwrap_or_else(|| (console.font_family.clone(), console.font_size));
    console.font_family = family.clone().unwrap_or_else(|| own.0.clone());
    console.font_size = size.unwrap_or(own.1);
    if family.is_some() || size.is_some() {
        item.font_before_sheet = Some(own);
    }
}

/// The sheet over a console's text: a user window's own, and for a mini
/// console that of the user window it is in, else the profile's.
fn window_sheet(w: &Windows, name: &str) -> Option<String> {
    let item = w.widgets.items.get(name)?;
    match item.kind {
        "userwindow" => return Some(item.style.clone()),
        "miniconsole" => {}
        _ => return None,
    }
    Some(container_sheet(w, item).to_owned())
}

fn sheet_owner<'a>(widgets: &'a Widgets, item: &'a Widget) -> &'a str {
    let mut parent = item.parent.as_str();
    while let Some(holder) = widgets
        .items
        .get(parent)
        .filter(|v| parent != "main" && v.kind == "scrollbox")
    {
        parent = &holder.parent;
    }
    parent
}

fn container_sheet<'a>(w: &'a Windows, item: &Widget) -> &'a str {
    let parent = sheet_owner(&w.widgets, item);
    if let Some(dock) = w
        .widgets
        .items
        .get(parent)
        .filter(|v| parent != "main" && v.kind == "userwindow")
    {
        return &dock.style;
    }
    // A deleted user window's sheet stays over what it still holds.
    if let Some(dock) = w.widgets.doomed.get(parent) {
        return &dock.sheet;
    }
    &w.profile_style_sheet
}

/// TNullConsoleFrontend::restyleLabel. A local declaration wins even when a
/// more specific selector matched in the containing window's sheet.
pub(crate) fn restyle_label(w: &mut Windows, name: &str) {
    let Some(item) = w.widgets.items.get(name).filter(|item| item.kind == "label") else {
        return;
    };
    let inherited = container_sheet(w, item);
    let chain = if item.style.is_empty() && inherited.is_empty() {
        Vec::new()
    } else {
        w.widgets.label_chain(name, item)
    };
    let qss::LabelStyle {
        font: (family, size),
        minimum: (width, height),
        text,
    } = w.widgets.label_sheets.read(&item.style, &chain);
    let qss::LabelStyle {
        font: (base_family, base_size),
        minimum: (base_width, base_height),
        text: base_text,
    } = w.widgets.label_sheets.read(inherited, &chain);
    let Some(label) = w.labels.get_mut(name) else {
        return;
    };
    label.sheet_chain = chain;
    label.sheet_family = family.or(base_family);
    label.sheet_size = size.or(base_size);
    let minimum = (width.or(base_width).unwrap_or(0), height.or(base_height).unwrap_or(0));
    label.sheet_minimum = minimum;
    let item = w.widgets.items.get_mut(name).unwrap();
    item.size = (item.size.0.max(minimum.0), item.size.1.max(minimum.1));
    // A qproperty writes through QLabel::setText. Removing it leaves the
    // current content alone, as does setting text the label already has.
    if let Some(text) = text.or(base_text).filter(|s| *s != item.text) {
        label.drop_content();
        item.text = text;
        item.text_assigned = true;
    }
}

/// Reapplying a window's sheet repolishes its contents. Avoid replaying
/// qproperty-text on unrelated labels that scripts have since changed.
pub(crate) fn restyle_contents(w: &mut Windows, container: Option<&str>) {
    restyle_nested(w, container, None);
}
fn label_sheets_moved(w: &Windows, name: &str, old: &str) -> bool {
    let item = &w.widgets.items[name];
    old != container_sheet(w, item)
        || w.labels.get(name).is_some_and(|label| {
            !label.sheet_chain.is_empty() && label.sheet_chain != w.widgets.label_chain(name, item)
        })
}
fn restyle_nested(w: &mut Windows, container: Option<&str>, old: Option<&str>) {
    let names: Vec<_> = w
        .labels
        .keys()
        .filter(|name| {
            let Some(item) = w.widgets.items.get(*name) else {
                return false;
            };
            match container {
                Some(parent) => nested_under(&w.widgets, &item.parent, parent),
                None => {
                    let owner = sheet_owner(&w.widgets, item);
                    !w.widgets.doomed.contains_key(owner)
                }
            }
        })
        .cloned()
        .collect();
    for name in names {
        if old.is_none_or(|sheet| label_sheets_moved(w, &name, sheet)) {
            restyle_label(w, &name);
        }
    }
    if let Some(parent) = container {
        let lines: Vec<_> = w
            .widgets
            .items
            .iter()
            .filter(|(_, item)| item.kind == "commandline" && nested_under(&w.widgets, &item.parent, parent))
            .map(|(name, _)| name.clone())
            .collect();
        for name in lines {
            restyle_command(w, &name);
        }
    }
}

/// A profile sheet reaches every mini console. Moving a scroll box or
/// replacing a dock's sheet affects only its descendants.
pub(crate) fn apply_mini_sheet_fonts(w: &mut Windows) {
    restyle_minis(w, None);
}

fn restyle_minis(w: &mut Windows, container: Option<&str>) {
    let minis: Vec<String> = w
        .consoles
        .keys()
        .filter(|name| {
            w.widgets.items.get(*name).is_some_and(|item| {
                item.kind == "miniconsole"
                    && container.is_none_or(|parent| nested_under(&w.widgets, &item.parent, parent))
            })
        })
        .cloned()
        .collect();
    for name in minis {
        apply_sheet_font(w, &name);
    }
}

// Host::openWindow and TNullConsoleFrontend::openUserWindow. The host may
// pre-seed dimensions, otherwise a dock begins at the main window size.
fn open_user_window(lua: &Lua, shared: &SharedWindows, a: &Args) -> Ret {
    let mut w = shared.try_borrow_mut().map_err(mlua::Error::external)?;
    let name = a
        .raw_string(1)
        .ok_or_else(|| a.type_error(1, "name", "string", false))?;
    let restore = a.len() < 2 || a.boolean_optional(2, "loadLayout")?;
    let auto = a.len() < 3 || a.boolean_optional(3, "autoDock")?;
    let area = if a.len() > 3 {
        a.raw_string(4)
            .ok_or_else(|| a.type_error(4, "area", "string", false))?
            .to_lowercase()
    } else {
        String::new()
    };
    if name.is_empty() {
        return warn(lua, "an userwindow cannot have an empty string as its name");
    }
    match element_kind(&w, &name) {
        Some("label") => return warn(lua, format!("label with the name '{name}' already exists")),
        Some("userwindow") | None => (),
        _ => return warn(lua, format!("userwindow '{name}' already exists")),
    }
    let existing = w.widgets.items.get(&name);
    let Some(dock) = dock_area(&area, existing.map_or("right", |item| item.dock)) else {
        return bad_dock(lua, &area);
    };
    let make = existing.is_none();
    let initial = w.main_window_size.unwrap_or_default();
    let size = *w.user_window_sizes.entry(name.clone()).or_insert(initial);
    if make {
        let id = new_console_id();
        let mut console = mud_core::Console::new();
        console.font_size = 10;
        console.buffer.wrap_at = mud_core::buffer::NO_WRAP;
        console.buffer.wide_ambiguous = w.main.buffer.wide_ambiguous;
        let family = console.font_family.clone();
        w.consoles.insert(name.clone(), console);
        // A dock is born with the profile's sheet, which can name its title.
        let style = w.profile_style_sheet.clone();
        let profile = w.widgets.profile_name().to_owned();
        w.widgets.items.insert(
            name.clone(),
            Widget {
                kind: "userwindow",
                title: qss::dock_title(&style, &profile, &name, dock == "floating").unwrap_or_else(|| name.clone()),
                style,
                dock: "right",
                console_id: id,
                size,
                ..Default::default()
            },
        );
        // Size the console under the profile sheet, then overlay the pane.
        set_console_font(&mut w, &name, (family, 10), false);
        let console = &w.consoles[&name];
        let (family, size) = (console.font_family.clone(), console.font_size);
        apply_sheet_font(&mut w, &name);
        // The console exists before it is shown. A font handler may replace
        // it with a different window of the same name.
        drop(w);
        lua.globals()
            .get::<Function>("raiseEvent")?
            .call::<()>(("sysFontChangeEvent", name.as_str(), family, size))?;
        w = shared.try_borrow_mut().map_err(mlua::Error::external)?;
        if w.widgets.items.get(&name).is_none_or(|item| item.console_id != id) {
            return deleted_while_opening(lua, &name);
        }
    }
    let item = w.widgets.items.get_mut(&name).unwrap();
    if restore && !item.restore_layout {
        item.restore_layout = true;
        if area.is_empty() {
            layout::restore(&mut w, &name);
        }
    }
    let item = w.widgets.items.get_mut(&name).unwrap();
    if !area.is_empty() {
        item.dock = dock;
    }
    item.auto_dock = auto;
    item.visible = true;
    let id = item.console_id;
    if w.widgets.layout_docks.is_some() {
        drop(w);
        relayout_docks(lua, shared)?;
        if shared
            .borrow()
            .widgets
            .items
            .get(&name)
            .is_none_or(|item| item.console_id != id)
        {
            return deleted_while_opening(lua, &name);
        }
    } else if let Some(size) = w.widgets.items.get_mut(&name).unwrap().take_resize() {
        drop(w);
        notify_size(lua, &name, size)?;
        if shared
            .borrow()
            .widgets
            .items
            .get(&name)
            .is_none_or(|item| item.console_id != id)
        {
            return deleted_while_opening(lua, &name);
        }
    }
    ret(lua, true)
}

/// Lay out the entire virtual dock group before any script observes the change.
/// The live renderer supplies its own geometry.
pub fn relayout_docks(lua: &Lua, shared: &SharedWindows) -> mlua::Result<()> {
    let mut w = shared.try_borrow_mut().map_err(mlua::Error::external)?;
    let Some(layout) = w.widgets.layout_docks else {
        return Ok(());
    };
    layout(&mut w);
    let mut pending: Vec<_> = w
        .widgets
        .items
        .iter()
        .filter(|(_, item)| item.kind == "userwindow" && item.visible && item.reported_size != Some(item.size))
        .map(|(key, item)| (key.clone(), item.console_id, item.size))
        .collect();
    pending.sort_unstable();
    drop(w);
    sync_console_sizes(lua, shared);
    for (key, console_id, size) in pending {
        if shared
            .borrow()
            .widgets
            .items
            .get(&key)
            .is_some_and(|item| item.console_id == console_id)
        {
            notify_current_size(lua, shared, &key, size)?;
        }
    }
    Ok(())
}

/// Lays the user windows out again although their size is the same, because the
/// width of a character changed.
pub fn refit_docks(lua: &Lua, shared: &SharedWindows) -> mlua::Result<()> {
    let mut names: Vec<_> = {
        let w = shared.borrow();
        let docks = w.widgets.items.iter();
        docks
            .filter(|(_, item)| item.kind == "userwindow" && item.reported_size.is_some())
            .map(|(name, _)| name.clone())
            .collect()
    };
    names.sort_unstable();
    for name in names {
        // An earlier handler may have closed it.
        let size = shared.borrow().widgets.items.get(&name).map(|item| item.size);
        if let Some(size) = size {
            notify_size(lua, &name, size)?;
        }
    }
    Ok(())
}

fn dock_area(area: &str, current: &'static str) -> Option<&'static str> {
    Some(match area {
        "f" | "floating" => "floating",
        "l" | "left" => "left",
        "r" | "right" => "right",
        "b" | "bottom" => "bottom",
        "t" | "top" => "top",
        "" => current,
        _ => return None,
    })
}

fn bad_dock(lua: &Lua, area: &str) -> Ret {
    warn(
        lua,
        format!(
            r#"docking option "{area}" not available. available docking options are "t" top, "b" bottom, "r" right, "l" left and "f" floating"#
        ),
    )
}

/// Mudlet words the title functions "user window" and the style sheet ones
/// "userwindow"; only the title pair tells a miniconsole from a missing name.
pub(super) fn user_window_refusal(w: &Windows, name: &str, style: bool) -> Option<String> {
    let noun = if style { "userwindow" } else { "user window" };
    if name.is_empty() {
        return Some(format!("a {noun} cannot have an empty string as its name"));
    }
    match element_kind(w, name) {
        Some("userwindow") => None,
        Some("miniconsole") if !style => Some(format!("\"{name}\" is not a user window")),
        _ => Some(format!("{noun} name '{name}' not found")),
    }
}

fn user_property(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let style = a.func() == "setUserWindowStyleSheet";
    let name = a.string(1, if style { "userwindow name" } else { "name" })?;
    let value = if style {
        a.string(2, "StyleSheet")?
    } else if a.len() > 1 {
        a.string_optional(2, "title")?
    } else {
        String::new()
    };
    if let Some(refusal) = user_window_refusal(w, &name, style) {
        return warn(lua, refusal);
    }
    let profile = w.widgets.profile_name().to_owned();
    let Some(item) = w.widgets.items.get_mut(&name) else {
        return warn(lua, format!("window \"{name}\" not found"));
    };
    if style {
        if let Some(title) = qss::dock_title(&value, &profile, &name, item.dock == "floating") {
            item.title = title;
        }
        item.style = value;
        apply_sheet_font(w, &name);
        restyle_minis(w, Some(&name));
        restyle_contents(w, Some(&name));
    } else if value.is_empty() {
        // TMainConsole::setUserWindowTitle: an empty title brings back the generated one.
        item.title = format!("User window - {profile} - {name}");
    } else {
        item.title = value;
    }
    ret(lua, true)
}

fn notify_size(lua: &Lua, name: &str, size: (i32, i32)) -> mlua::Result<()> {
    lua.globals()
        .get::<Function>("raiseEvent")?
        .call::<()>(("sysUserWindowResizeEvent", size.0, size.1, name))
}

/// Reports a dock's resize once its pane has heard of it. A handler of the
/// pane's event may have resized, hidden or deleted the window by then.
fn notify_current_size(lua: &Lua, shared: &SharedWindows, name: &str, size: (i32, i32)) -> mlua::Result<()> {
    let current = shared
        .borrow_mut()
        .widgets
        .items
        .get_mut(name)
        .filter(|item| item.size == size)
        .and_then(Widget::take_resize)
        .is_some();
    if current {
        notify_size(lua, name, size)?;
    }
    Ok(())
}

/// The name the map window has among the user windows. A script's own window
/// of that name comes first, and the map window then stays undrawn.
pub const MAP_WINDOW: &str = "Map window";

// Takes the two fields apart so callers can keep using the others.
fn dockable<'a>(
    items: &'a mut HashMap<String, Widget>,
    mapper: &'a mut Option<Widget>,
    name: &str,
) -> Option<&'a mut Widget> {
    match items.get_mut(name) {
        Some(item) => Some(item).filter(|w| w.kind == "userwindow"),
        None => mapper.as_mut().filter(|m| name == MAP_WINDOW && m.dock != "embedded"),
    }
}

impl Widgets {
    /// A window the player can dock, close and move: a script's or the map's.
    pub fn dockable_mut(&mut self, name: &str) -> Option<&mut Widget> {
        dockable(&mut self.items, &mut self.mapper, name)
    }

    /// The map window from `openMapWidget`, also while it is closed.
    pub fn map_window(&self) -> Option<&Widget> {
        self.mapper
            .as_ref()
            .filter(|m| m.dock != "embedded" && !self.items.contains_key(MAP_WINDOW))
    }
}

/// Only existing visible user windows and the map window accept geometry from
/// the renderer.
pub fn adjust_user_window(
    lua: &Lua,
    shared: &SharedWindows,
    name: &str,
    dock: &str,
    position: (i32, i32),
    size: (i32, i32),
) -> mlua::Result<()> {
    {
        let mut w = shared.borrow_mut();
        let Some(item) = w.widgets.dockable_mut(name).filter(|v| v.visible) else {
            return Ok(());
        };
        let is_map = item.kind == "mapper";
        if dock == "close" {
            item.visible = false;
            if is_map {
                return Ok(());
            }
            let placed = w.widgets.main_command_geometry.is_some();
            w.widgets.reset_command_parent(name);
            if placed && w.widgets.main_command_geometry.is_none() {
                drop(w);
                notify_footer(lua)?;
            }
            return Ok(());
        }
        let Some(side) = dock_area(dock, item.dock) else {
            return Ok(());
        };
        if size.0 <= 0 || size.1 <= 0 {
            return Ok(());
        }
        item.size = size;
        item.position = position;
        item.dock = side;
        // Mudlet has no resize event for the map window.
        if is_map {
            return Ok(());
        }
        w.user_window_sizes.insert(name.into(), size);
    }
    sync_console_sizes(lua, shared);
    notify_current_size(lua, shared, name, size)
}

fn plain_rank(kind: &str) -> Option<u8> {
    match kind {
        "scrollbox" => Some(0),
        "commandline" => Some(1),
        "textedit" => Some(2),
        _ => None,
    }
}

/// TLuaInterpreterUI.cpp backgroundColorRefusal: these take their background
/// from a style sheet, and every kind the name belongs to is named.
pub(crate) fn unfilled_kinds(widgets: &Widgets, name: &str) -> Option<(String, String)> {
    let held = |kind: &&str| {
        let waiting = widgets.shadowed.get(name);
        widgets.items.get(name).is_some_and(|item| item.kind == *kind)
            || waiting.is_some_and(|list| list.iter().any(|item| item.kind == *kind))
    };
    let found: Vec<_> = [
        ("scrollbox", "a scroll box", "setProfileStyleSheet()"),
        ("textedit", "a text edit", "setTextEditStyleSheet()"),
        ("commandline", "a command line", "setCmdLineStyleSheet()"),
    ]
    .into_iter()
    .filter(|(kind, ..)| held(kind))
    .collect();
    if found.is_empty() {
        return None;
    }
    let kinds: Vec<_> = found.iter().map(|f| f.1).collect();
    let setters: Vec<_> = found.iter().map(|f| f.2).collect();
    Some((kinds.join(" and "), setters.join(" or ")))
}

pub(crate) fn unavailable_window(lua: &Lua, w: &Windows, name: &str) -> Ret {
    match kind(w, name) {
        Some(kind) => warn(
            lua,
            format!("window \"{name}\" is of type \"{kind}\", which this function cannot use"),
        ),
        None => warn(lua, format!("window \"{name}\" not found")),
    }
}

// Custom command lines read their own sheet. Moving out of a matching
// container lifts the minimum, but the current size lasts until resized.
fn command_minimum(w: &Windows, name: &str) -> Option<(i32, i32)> {
    let item = w.widgets.items.get(name).filter(|item| item.kind == "commandline")?;
    let sheet = &w.widgets.command_lines.get(name)?.style;
    let chain = w.widgets.command_chain(name, item);
    let (x, y) = qss::minimum(sheet, &chain, &["enabled", "editable"]);
    Some((x.unwrap_or_default(), y.unwrap_or_default()))
}

fn restyle_command(w: &mut Windows, name: &str) {
    if let Some((x, y)) = command_minimum(w, name) {
        let item = w.widgets.items.get_mut(name).unwrap();
        item.size = (x.max(item.size.0), y.max(item.size.1));
    }
}

fn resize_window(lua: &Lua, shared: &SharedWindows, a: &Args) -> Ret {
    let name = a.string(1, "windowName")?;
    let mut size = (bounded(a.number(2, "width")?), bounded(a.number(3, "height")?));
    {
        let mut w = shared
            .try_borrow_mut()
            .map_err(|_| mlua::Error::runtime("resizeWindow: called while its state is in use"))?;
        if let Some(least) = w
            .labels
            .get(&name)
            .map(|label| label.sheet_minimum)
            .or_else(|| command_minimum(&w, &name))
        {
            size = (size.0.max(least.0), size.1.max(least.1));
        }
        let local = w.widgets.local_resize();
        let Windows { widgets, consoles, .. } = &mut *w;
        let Some(item) = widgets.items.get_mut(&name) else {
            return unavailable_window(lua, &w, &name);
        };
        item.size = size;
        if local && item.kind == "label" {
            widgets.local_handled = true;
            return ret(lua, true);
        }
        // A plain mini console has no children or dock resize notification.
        // Nested panes still need the visibility check up their parent chain.
        if local
            && item.kind == "miniconsole"
            && !matches!(name.as_str(), "" | "main")
            && matches!(item.parent.as_str(), "" | "main")
        {
            if let (Some(layout), Some(console)) = (&mut item.pane.laid_out, consoles.get(&name)) {
                #[cfg(test)]
                pane_tests::VISITS.set(pane_tests::VISITS.get() + 1);
                widgets.local_handled = true;
                item.pane.owed |= layout.size != size;
                layout.size = size;
                if item.pane.owed && item.visible {
                    let grid = crate::console::pane_grid(
                        size,
                        console.font_size,
                        item.command_line,
                        crate::console::is_split(console),
                    );
                    let report = item.pane.take_grid(grid, console.show_timestamps);
                    drop(w);
                    if let Some(report) = report {
                        notify_grid(lua, shared, &name, report);
                    }
                }
                return ret(lua, true);
            }
        }
        let frame = item.frame;
        item.frame_resized = frame;
        if item.kind == "userwindow" {
            w.user_window_sizes.insert(name.clone(), size);
        }
        if frame {
            w.layout_frames();
        }
    }
    // The pane hears of it before the dock. Handlers can resize children or
    // delete the window immediately.
    sync_console_sizes(lua, shared);
    notify_current_size(lua, shared, &name, size)?;
    ret(lua, true)
}

// TNullConsoleFrontend::restack and reparentWindow. Using a signed serial
// makes every new bottom smaller and every new top larger than its siblings.
fn place_window(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let reparent = a.func() == "setWindow";
    let target = if reparent { 2 } else { 1 };
    let name = a
        .raw_string(target)
        .ok_or_else(|| a.type_error(target, "element name", "string", false))?;
    let placement = if reparent {
        let mut parent = a.string(1, "window name")?;
        if parent.eq_ignore_ascii_case("main") {
            parent = "main".into();
        }
        let (pos, show) = if a.len() > 2 {
            (
                bounded_pair((a.int(3, "x-coordinate")?, a.int(4, "y-coordinate")?)),
                a.boolean(5, "show element")?,
            )
        } else {
            ((0, 0), true)
        };
        // The map in its own dock can neither leave it nor take anything in.
        if w.widgets.mapper.as_ref().is_some_and(|m| m.dock != "embedded") {
            if name == "mapper" {
                return warn(
                    lua,
                    "element 'mapper' is the map in a floating/dockable window and may not be moved",
                );
            }
            if parent == "mapper" {
                return warn(
                    lua,
                    "window 'mapper' is the map in a floating/dockable window and may not receive other elements",
                );
            }
        }
        if w.user_window_sizes.contains_key(&name) {
            return warn(
                lua,
                format!("element '{name}' is the base of a floating/dockable user window and may not be moved"),
            );
        }
        if parent.is_empty() || !is_container(w, &parent) {
            return warn(lua, format!("window '{parent}' not found"));
        }
        if element_kind(w, &name) == Some("scrollbox") && nested_under(&w.widgets, &parent, &name) {
            return warn(
                lua,
                format!("element '{name}' cannot be moved into itself or into one of its own children"),
            );
        }
        Some((parent, pos, show))
    } else {
        None
    };
    let old = w
        .widgets
        .items
        .get(&name)
        .filter(|item| reparent && matches!(item.kind, "label" | "scrollbox"))
        .map(|item| container_sheet(w, item).to_owned())
        .unwrap_or_default();
    let widgets = &mut w.widgets;
    let item = widgets.items.get_mut(&name).or_else(|| {
        widgets
            .mapper
            .as_mut()
            .filter(|m| name.eq_ignore_ascii_case("mapper") && m.dock == "embedded")
    });
    let Some(item) = item else {
        return if reparent {
            warn(lua, format!("element '{name}' not found"))
        } else {
            ret(lua, false)
        };
    };
    if let Some((parent, pos, show)) = placement {
        if item.kind == "label" {
            widgets.local_handled = true;
        }
        let moved = item.parent != parent;
        item.position = pos;
        item.visible = show || (!moved && item.visible);
        if !moved {
            return ret(lua, true);
        }
        item.parent = parent;
    }
    widgets.stack_serial += 1;
    item.stack_order = if a.func() == "lowerWindow" {
        -widgets.stack_serial
    } else {
        widgets.stack_serial
    };
    if reparent {
        let kind = item.kind;
        match kind {
            "miniconsole" => apply_sheet_font(w, &name),
            "label" if label_sheets_moved(w, &name, &old) => restyle_label(w, &name),
            "commandline" => restyle_command(w, &name),
            "scrollbox" => {
                restyle_minis(w, Some(&name));
                if !w.profile_style_sheet.is_empty()
                    || !old.is_empty()
                    || !container_sheet(w, &w.widgets.items[&name]).is_empty()
                {
                    restyle_nested(w, Some(&name), Some(&old))
                }
            }
            _ => {}
        }
    }
    ret(lua, true)
}

fn nested_under<'a>(widgets: &'a Widgets, mut parent: &'a str, ancestor: &str) -> bool {
    // As a parent, "main" is the main window, not a widget of that name.
    while let Some(item) = widgets
        .items
        .get(parent)
        .filter(|v| parent != "main" && matches!(v.kind, "scrollbox" | "userwindow"))
    {
        if parent == ancestor {
            return true;
        }
        parent = &item.parent;
    }
    false
}

// Release all native children with their host. Build the index only for
// containers, and walk it iteratively so deeply nested boxes need no recursion.
fn delete_widget(lua: &Lua, shared: &SharedWindows, a: &Args) -> Ret {
    let (kind, label, event) = match a.func() {
        "deleteLabel" => ("label", "label", "sysLabelDeleted"),
        "deleteMiniConsole" => ("miniconsole", "miniconsole", "sysMiniConsoleDeleted"),
        "deleteScrollBox" => ("scrollbox", "scrollbox", "sysScrollBoxDeleted"),
        "deleteCommandLine" => ("commandline", "command line", "sysCommandLineDeleted"),
        "deleteTextEdit" => ("textedit", "text edit", "sysTextEditDeleted"),
        _ => unreachable!(),
    };
    let name = a.string(1, &format!("{label} name"))?;
    if kind == "commandline" && (name.is_empty() || name == "main") {
        return ret(lua, (false, "the main command line cannot be deleted"));
    }
    if name.is_empty() {
        return ret(
            lua,
            (false, format!("a {label} cannot have an empty string as its name")),
        );
    }
    let released;
    let relayout;
    {
        let mut w = shared.try_borrow_mut().map_err(mlua::Error::external)?;
        // Hidden buffers also belong to Mudlet's subconsole registry.
        let actual = w.widgets.items.get(&name).map(|item| item.kind);
        let mut waiting = w.widgets.shadowed.remove(&name).unwrap_or_default();
        if let Some(at) = waiting.iter().position(|item| item.kind == kind) {
            // Not the one lookups answer with, so nothing else changes.
            waiting.remove(at);
            if kind == "commandline" {
                w.widgets.command_lines.remove(&name);
            }
            if !waiting.is_empty() {
                w.widgets.shadowed.insert(name.clone(), waiting);
            }
            drop(w);
            lua.globals().get::<Function>("raiseEvent")?.call::<()>((event, name))?;
            return ret(lua, true);
        }
        let line = if waiting.iter().any(|item| item.kind == "commandline") {
            w.widgets.command_lines.remove(&name)
        } else {
            None
        };
        if actual != Some(kind) && !(kind == "miniconsole" && w.consoles.contains_key(&name)) {
            if !waiting.is_empty() {
                w.widgets.shadowed.insert(name.clone(), waiting);
            }
            if let Some(line) = line {
                w.widgets.command_lines.insert(name.clone(), line);
            }
            return ret(lua, (false, format!("{label} name '{name}' not found")));
        }
        let placed = w.widgets.main_command_geometry.is_some();
        w.widgets.reset_command_parent(&name);
        released = placed && w.widgets.main_command_geometry.is_none();
        relayout = w.widgets.layout_docks.is_some()
            && actual == Some("userwindow")
            && w.widgets.items[&name].visible
            && w.widgets.items[&name].dock != "floating";
        if actual == Some("userwindow") {
            // As in Mudlet, the name is free at once but what the window
            // held stays usable until control returns to the event loop.
            let grave = format!("\0{}", w.widgets.items[&name].console_id);
            let sheet = w.widgets.items[&name].style.clone();
            let widgets = &mut w.widgets;
            for item in widgets.items.values_mut().chain(widgets.mapper.as_mut()) {
                // What the main window holds is not inside a window named "main".
                if item.parent == name && name != "main" {
                    item.parent = grave.clone();
                }
            }
            let floating = w.widgets.items[&name].dock == "floating";
            w.widgets.doomed.insert(
                grave,
                RetiredDock {
                    name: name.clone(),
                    floating,
                    sheet,
                },
            );
        }
        release(&mut w, vec![name.clone()]);
        // The next kind of the name takes over: republishPlainWindow in Mudlet.
        if let Some(at) = (0..waiting.len()).min_by_key(|&i| plain_rank(waiting[i].kind)) {
            let next = waiting.remove(at);
            w.widgets.items.insert(name.clone(), next);
        }
        if !waiting.is_empty() {
            w.widgets.shadowed.insert(name.clone(), waiting);
        }
        if let Some(line) = line {
            w.widgets.command_lines.insert(name.clone(), line);
        }
    }
    if relayout {
        relayout_docks(lua, shared)?;
    }
    // Mudlet raises the explicit deletion event after deregistration. A
    // handler can inspect the registry, recreate the name or delete a sibling.
    let notify = lua.globals().get::<Function>("raiseEvent")?;
    if released {
        notify.call::<()>(("sysMainCommandLineMoved", "footer"))?;
    }
    notify.call::<()>((event, name))?;
    ret(lua, true)
}

fn release(w: &mut Windows, mut pending: Vec<String>) {
    let mut children = HashMap::<String, Vec<String>>::new();
    for (child, item) in &w.widgets.items {
        if !item.parent.is_empty() && item.parent != "main" {
            children.entry(item.parent.clone()).or_default().push(child.clone());
        }
    }
    while let Some(key) = pending.pop() {
        if let Some(nested) = children.remove(&key) {
            pending.extend(nested);
        }
        // The main window's own map and command line outlive a widget named "main".
        if key != "main" {
            if w.widgets.mapper.as_ref().is_some_and(|map| map.parent == key) {
                w.widgets.mapper = None;
            }
            w.widgets.command_lines.remove(&key);
        }
        w.user_window_sizes.remove(&key);
        w.widgets.items.remove(&key);
        w.widgets.shadowed.remove(&key);
        w.labels.remove(&key);
        w.consoles.remove(&key);
    }
}

impl Windows {
    /// Destroy what deleted user windows still held. The host calls this
    /// when control is back in its event loop.
    pub fn destroy_doomed(&mut self) {
        if !self.widgets.doomed.is_empty() {
            let doomed = std::mem::take(&mut self.widgets.doomed);
            release(self, doomed.into_keys().collect());
        }
    }
}

fn widget_action(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    if a.func() == "setBackgroundColor" {
        // Mudlet: a leading number is the red value and the target is main.
        let first = match a.type_name(1) {
            "string" => 2,
            "number" => 1,
            other => Err(a.raise(format!(
                "bad argument #1 type (window name as string, or red value 0-255 as number expected, got {other}!)"
            )))?,
        };
        let name = if first == 2 {
            a.string(1, "window name")?
        } else {
            String::new()
        };
        let mut rgba = [255; 4];
        for (i, key) in ["red", "green", "blue", "alpha"].iter().enumerate() {
            if i == 3 && a.len() < first + i {
                break;
            }
            let value = a.int(first + i, &format!("{key} value 0-255"))?;
            let Ok(value) = u8::try_from(value) else {
                return warn(lua, format!("{key} value {value} needs to be between 0-255"));
            };
            rgba[i] = value;
        }
        if name == "main" || name.is_empty() {
            let [r, g, b, a] = rgba;
            crate::config::set_main_background(&mut w.main, mud_core::Color { r, g, b, a });
        } else if let Some((kinds, setters)) = unfilled_kinds(&w.widgets, &name) {
            return warn(lua, format!("'{name}' is {kinds}, use {setters} to set its background"));
        } else if let Some(item) = w.widgets.items.get_mut(&name) {
            item.fill = rgba;
            // A label carries its colour in its style sheet, which is what Qt paints from.
            if item.kind == "label" {
                item.style = qss::with_background_color(&item.style, rgba);
                restyle_label(w, &name);
            }
            // Mudlet: a console's own colour, alpha included, is what resetFormat() returns to.
            if let Some(console) = w.consoles.get_mut(&name) {
                let [r, g, b, a] = rgba;
                console.bg = mud_core::Color { r, g, b, a };
                console.buffer.palette.bg = console.bg;
            }
        } else {
            return warn(lua, format!("window/label '{name}' not found"));
        }
        return ret(lua, true);
    }
    let name = a.string(1, "window name")?;
    if matches!(a.func(), "enableCommandLine" | "disableCommandLine") && (name.is_empty() || name == "main") {
        return warn(lua, "this function is not permitted on the main command line");
    }
    let Some(item) = w.widgets.items.get_mut(&name) else {
        if a.func() == "showWindow" {
            return ret(lua, false);
        }
        if matches!(a.func(), "hideWindow" | "moveWindow") {
            return unavailable_window(lua, w, &name);
        }
        if matches!(a.func(), "enableClickthrough" | "disableClickthrough") {
            return warn(lua, format!("label name '{name}' not found"));
        }
        if a.func() == "setLabelStyleSheet" {
            if name.is_empty() {
                return warn(lua, "label name cannot have an empty string");
            }
            return warn(lua, format!("label name '{name}' not found"));
        }
        if matches!(a.func(), "enableCommandLine" | "disableCommandLine") {
            return warn(lua, format!("command line \"{name}\" not found"));
        }
        return warn(lua, format!("window \"{name}\" not found"));
    };
    match a.func() {
        "moveWindow" => {
            item.frame_moved = item.frame;
            item.position = (bounded(a.number(2, "x")?), bounded(a.number(3, "y")?));
            if item.kind == "userwindow" {
                item.dock = "floating";
            }
        }
        "showWindow" | "hideWindow" => {
            w.widgets.local_handled = item.kind == "label";
            item.visible = a.func() == "showWindow";
            if !item.visible {
                w.widgets.reset_command_parent(&name);
            }
        }
        "enableClickthrough" | "disableClickthrough" => item.clickthrough = a.func() == "enableClickthrough",
        "enableHorizontalScrollBar" | "disableHorizontalScrollBar" => {
            if !matches!(item.kind, "miniconsole" | "userwindow") {
                return warn(lua, format!("window \"{name}\" not found"));
            }
            item.horizontal_scroll_bar = a.func() == "enableHorizontalScrollBar";
            // As the vertical pair, these answer nothing for a console.
            return ret(lua, ());
        }
        "enableCommandLine" | "disableCommandLine" => {
            // An additional command line is shown or hidden as a whole.
            if item.kind == "commandline" {
                item.visible = a.func() == "enableCommandLine";
                return ret(lua, true);
            }
            if !matches!(item.kind, "miniconsole" | "userwindow") {
                return warn(lua, format!("command line \"{name}\" not found"));
            }
            item.command_line = a.func() == "enableCommandLine";
            if item.command_line {
                let born = w.widgets.born_command_line();
                w.widgets.command_lines.entry(name).or_insert(born);
            }
        }
        "setLabelStyleSheet" => {
            item.style = a.string(2, "style sheet")?;
            restyle_label(w, &name);
        }
        _ => unreachable!(),
    }
    ret(lua, true)
}

/// Dispatch by the Lua setter name, with the host-provided mouse event.
/// Clone first so the handler can replace itself or delete its own widget.
pub fn dispatch_label(lua_windows: &SharedWindows, name: &str, setter: &str, event: Table) -> mlua::Result<bool> {
    let callback = {
        let windows = lua_windows.borrow();
        let widgets = &windows.widgets;
        widgets
            .items
            .get(name)
            .filter(|w| !w.clickthrough && widgets.is_visible(w))
            .and_then(|w| w.callbacks.get(setter))
            .cloned()
    };
    let Some(callback) = callback else { return Ok(false) };
    if setter == "setLabelOnLeave" {
        callback.call::<()>(())?;
    } else {
        callback.call::<()>(event)?;
    }
    Ok(true)
}

fn set_callback(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = a.string(1, "label name")?;
    if name.is_empty() {
        return warn(lua, "label name cannot be an empty string");
    }
    let Some(item) = w.widgets.items.get_mut(&name).filter(|v| v.kind == "label") else {
        return warn(lua, format!("label name '{name}' not found"));
    };
    match a.get(2) {
        Some(Value::Function(f)) => {
            item.callbacks.insert(a.func(), f.clone());
        }
        Some(Value::Nil) => {
            item.callbacks.remove(a.func());
        }
        _ => {
            return Err(a.raise(format!(
                "bad argument #2 type (function or nil expected, got {}!)",
                a.type_name(2)
            )))
        }
    }
    ret(lua, true)
}

fn set_wrap(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let (name, pos) = if a.len() > 1 {
        (a.string(1, "window name")?, 2)
    } else {
        ("main".to_owned(), 1)
    };
    let width = a.int(pos, "wrapAt")?;
    let Some(console) = w.console_mut(&name) else {
        return warn(lua, format!("window \"{name}\" not found"));
    };
    if width < 1 {
        return warn(lua, format!("wrapAt must be greater than zero, got {width}"));
    }
    console.buffer.wrap_at = width;
    if crate::console::is_main(&name) {
        w.wrap_fixed = true;
    }
    ret(lua, true)
}

// Only the Geyser chunks can see this subset of debug.getinfo. The utility
// library locates unnamed widgets and ScrollBox detects recursive measurement.
fn stack_info(lua: &Lua, level: usize) -> mlua::Result<Option<Table>> {
    lua.inspect_stack(level, |frame| {
        let info = lua.create_table()?;
        let source = frame.source();
        info.set("source", source.source.as_deref())?;
        info.set("short_src", source.short_src.as_deref())?;
        info.set("what", source.what)?;
        info.set("currentline", frame.current_line())?;
        info.set("func", frame.function())?;
        Ok(info)
    })
    .transpose()
}

pub fn register(lua: &Lua, windows: &SharedWindows) -> mlua::Result<()> {
    let r = Registrar::new(lua)?;
    layout::register(&r, windows)?;
    for name in [
        "setMovie",
        "setMovieFrame",
        "setMovieSpeed",
        "startMovie",
        "pauseMovie",
        "scaleMovie",
    ] {
        r.add(name, windows, movies::control)?;
    }
    let profile = lua
        .globals()
        .get::<Option<Function>>("getProfileName")?
        .map(|f| f.call::<String>(()))
        .transpose()?
        .unwrap_or_default();
    for name in ["createMapper", "openMapWidget"] {
        r.add_shared(name, windows, open_mapper)?;
    }
    windows.borrow_mut().widgets.default_map_title = format!("Map - {profile}");
    for name in [
        "closeMapWidget",
        "getMapWidgetGeometry",
        "getMapWindowTitle",
        "setMapWindowTitle",
    ] {
        r.add(name, windows, map_widget)?;
    }
    for name in [
        "getMainCommandLineGeometry",
        "setMainCommandLineGeometry",
        "resetMainCommandLineGeometry",
    ] {
        r.add(name, windows, command_geometry)?;
    }
    // Signal changes after the native call releases its mutable window
    // borrow. Geyser uses the synchronous event to relinquish ownership.
    lua.load(
        r#"
        local get, notify = getMainCommandLineGeometry, raiseEvent
        local function watch(change)
            return function(...)
                local x,y,w,h,parent,limit = get()
                local ok,err = change(...)
                if not ok then return ok,err end
                local nx,ny,nw,nh,np,nl = get()
                if nx~=x or ny~=y or nw~=w or nh~=h or np~=parent or nl~=limit then
                    notify("sysMainCommandLineMoved", nx == nil and "footer" or "placed")
                end
                return ok
            end
        end
        setMainCommandLineGeometry = watch(setMainCommandLineGeometry)
        resetMainCommandLineGeometry = watch(resetMainCommandLineGeometry)
    "#,
    )
    .set_name("=command-line-placement")
    .exec()?;
    for name in [
        "addCommandLineMenuEvent",
        "removeCommandLineMenuEvent",
        "setCommandForegroundColor",
        "setCommandBackgroundColor",
        "addCmdLineSuggestion",
        "removeCmdLineSuggestion",
        "clearCmdLineSuggestions",
        "addCmdLineBlacklist",
        "removeCmdLineBlacklist",
        "clearCmdLineBlacklist",
        "sendCmdLine",
        "printCmdLine",
        "clearCmdLine",
        "appendCmdLine",
        "selectCmdLineText",
        "getCmdLine",
        "setCmdLineStyleSheet",
        "getCmdLineStyleSheet",
        "setCmdLinePlaceholder",
        "resetCmdLinePlaceholder",
        "getCmdLinePlaceholder",
        "resetCmdLineAction",
    ] {
        r.add(name, windows, command_line)?;
    }
    for name in ["createCommandLine", "createLabel", "createTextEdit"] {
        add_resizing(&r, name, windows, borrowing(create))?;
    }
    add_resizing(&r, "createMiniConsole", windows, create_mini_console)?;
    r.add_shared("moveWindow", windows, change_container)?;
    for name in [
        "enableClickthrough",
        "disableClickthrough",
        "enableHorizontalScrollBar",
        "disableHorizontalScrollBar",
        "setLabelStyleSheet",
        "setBackgroundColor",
    ] {
        r.add(name, windows, widget_action)?;
    }
    for name in ["enableCommandLine", "disableCommandLine"] {
        add_resizing(&r, name, windows, borrowing(widget_action))?;
    }
    for name in [
        "deleteTextEdit",
        "deleteCommandLine",
        "deleteLabel",
        "deleteMiniConsole",
        "deleteScrollBox",
    ] {
        r.add_shared(name, windows, delete_widget)?;
    }
    for name in [
        "getLabelAccessibleName",
        "setLabelAccessibleName",
        "getLabelAccessibleRole",
        "setLabelAccessibleRole",
        "setLabelAccessibleValue",
        "getLabelAccessibleValue",
        "clearLabelAccessibleValue",
        "getLabelText",
        "getLabelToolTip",
        "setLabelToolTip",
        "resetLabelToolTip",
        "getLabelLiveRegion",
        "setLabelLiveRegion",
    ] {
        r.add(name, windows, editors::label)?;
    }
    for name in [
        "getTextEditText",
        "setTextEditText",
        "clearTextEdit",
        "setTextEditReadOnly",
        "setTextEditTabMovesFocus",
        "setTextEditPlaceholder",
        "setTextEditStyleSheet",
        "setTextEditFont",
        "setTextEditFontSize",
    ] {
        r.add(name, windows, editors::edit)?;
    }
    r.add("getLabelStyleSheet", windows, |lua, w, a| {
        let name = a.string(1, "label")?;
        match w.widgets.items.get(&name).filter(|v| v.kind == "label") {
            Some(label) => ret(lua, label.style.as_str()),
            None => warn(lua, format!("label '{name}' does not exist")),
        }
    })?;
    for name in ["setWindow", "hideWindow", "closeUserWindow", "createScrollBox"] {
        add_resizing(&r, name, windows, change_container)?;
    }
    for name in ["raiseWindow", "lowerWindow"] {
        r.add(name, windows, place_window)?;
    }
    add_resizing(&r, "openUserWindow", windows, open_user_window)?;
    add_resizing(&r, "showWindow", windows, |lua, shared, a| {
        let name = a.string(1, "window name")?;
        let mut w = shared.try_borrow_mut().map_err(mlua::Error::external)?;
        let relayout = w.widgets.layout_docks.is_some()
            && w.widgets
                .items
                .get(&name)
                .is_some_and(|item| item.kind == "userwindow" && !item.visible);
        let result = widget_action(lua, &mut w, a)?;
        if relayout {
            drop(w);
            relayout_docks(lua, shared)?;
        } else if let Some(size) = w.widgets.items.get_mut(&name).and_then(Widget::take_resize) {
            drop(w);
            notify_size(lua, &name, size)?;
        }
        Ok(result)
    })?;
    r.add("setUserWindowTitle", windows, user_property)?;
    r.add("setUserWindowStyleSheet", windows, user_property)?;
    add_resizing(&r, "resizeWindow", windows, resize_window)?;
    r.add("setWindowWrap", windows, set_wrap)?;
    r.add("windowType", windows, |lua, w, a| {
        let name = a.string(1, "window name")?;
        match kind(w, &name).filter(|_| !name.is_empty()) {
            Some(kind) => ret(lua, kind),
            None => warn(
                lua,
                format!("'{name}' is not a known label, any type of console, command line, text edit, nor scroll box"),
            ),
        }
    })?;
    r.add("debugc", windows, |_, w, a| {
        let message = a.string(1, "message")?;
        if let Some(send) = w.widgets.diagnostic_sink {
            send(&message);
        } else {
            w.widgets.diagnostics.push(message);
        }
        Ok(MultiValue::new())
    })?;
    lua.load("mudlet = mudlet or {}").exec()?;
    const GUI: &str = include_str!("../vendor/mudlet-lua/lua/GUIUtils.lua");
    for name in [
        "setCmdLineAction",
        "setLabelClickCallback",
        "setLabelDoubleClickCallback",
        "setLabelReleaseCallback",
        "setLabelMoveCallback",
        "setLabelWheelCallback",
        "setLabelOnEnter",
        "setLabelOnLeave",
    ] {
        r.add(
            name,
            windows,
            if name == "setCmdLineAction" {
                command_line
            } else {
                set_callback
            },
        )?;
    }
    // GUIUtils captures the native callbacks at load time. Its colour
    // conversions expect the host to provide the current ANSI palette.
    let colors = lua.create_table()?;
    for index in 0..=255u8 {
        let c = windows.borrow().main.buffer.palette.indexed(index);
        if index < 16 {
            crate::config::publish_ansi(lua, &colors, usize::from(index), c)?;
        } else {
            colors.set(format!("ansi_{index:03}"), lua.create_sequence_from([c.r, c.g, c.b])?)?;
        }
    }
    lua.globals().set("color_table", colors)?;
    lua.load(GUI).set_name("@GUIUtils.lua").exec()?;
    let info = lua.create_function(stack_info)?;
    macro_rules! load {
        ($($file:literal),*)=>{$({
            let script=concat!("local debug = {getinfo=...}\n",include_str!(concat!("../vendor/mudlet-lua/lua/geyser/Geyser",$file,".lua")));
            lua.load(script).set_name(concat!("@geyser/Geyser",$file,".lua")).call::<()>(info.clone())?;
        })*}
    }
    load!(
        "Geyser",
        "Util",
        "Color",
        "SetConstraints",
        "StyleSheet",
        "Container",
        "Window",
        "Label",
        "Gauge",
        "MiniConsole",
        "Reposition",
        "ScrollBox",
        "HBox",
        "VBox",
        "UserWindow",
        "Mapper",
        "AdjustableContainer",
        "CommandLine",
        "TextEdit",
        "MainCommandLine",
        "Button",
        "List",
        "ListItem"
    );
    // Bare profiles have no package-provided LuaFileSystem module.
    let ensure_tab_dir = lua.create_function(|_, path: String| {
        Ok(match std::fs::create_dir_all(path) {
            Ok(()) => (Some(true), None),
            Err(error) => (None, Some(error.to_string())),
        })
    })?;
    lua.load(include_str!("geyser/compat.lua"))
        .set_name("@geyser/compat.lua")
        .call::<()>(ensure_tab_dir)?;
    Ok(())
}

pub struct CommandGeometry {
    pub parent: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub max_height: Option<i32>,
}

fn notify_footer(lua: &Lua) -> mlua::Result<()> {
    lua.globals()
        .get::<Function>("raiseEvent")?
        .call::<()>(("sysMainCommandLineMoved", "footer"))
}

// A reparent can hide the whole chain without explicitly hiding the
// command line's immediate parent. Let Geyser relinquish the placement
// before the next resize, with no outstanding borrow during callbacks.
fn change_container(lua: &Lua, shared: &SharedWindows, a: &Args) -> Ret {
    let mut w = shared.try_borrow_mut().map_err(mlua::Error::external)?;
    let placed = a.func() != "moveWindow" && w.widgets.main_command_geometry.is_some();
    let relayout = w.widgets.layout_docks.is_some()
        && matches!(a.func(), "hideWindow" | "closeUserWindow" | "moveWindow")
        && a.raw_string(1)
            .and_then(|name| w.widgets.items.get(&name))
            .is_some_and(|item| item.kind == "userwindow" && item.visible && item.dock != "floating");
    let result = match a.func() {
        "setWindow" => place_window(lua, &mut w, a),
        "createScrollBox" => create(lua, &mut w, a),
        "closeUserWindow" => layout::query(lua, &mut w, a),
        _ => widget_action(lua, &mut w, a),
    }?;
    let footer = placed
        && w.widgets.main_command_geometry.as_ref().is_none_or(|g| {
            g.parent != "main"
                && !w
                    .widgets
                    .items
                    .get(&g.parent)
                    .is_some_and(|item| w.widgets.is_visible(item))
        });
    if footer {
        w.widgets.main_command_geometry = None;
    }
    drop(w);
    if relayout {
        relayout_docks(lua, shared)?;
    }
    if footer {
        notify_footer(lua)?;
    }
    Ok(result)
}

impl Widgets {
    pub(crate) fn profile_name(&self) -> &str {
        self.default_map_title.strip_prefix("Map - ").unwrap_or_default()
    }

    /// TCommandLine styles every command line but the main one at birth
    /// with the profile's command line background.
    fn born_command_line(&self) -> CommandLine {
        let [r, g, b, _] = self
            .command_lines
            .get("main")
            .and_then(|main| main.background)
            .unwrap_or([0, 0, 0, 255]);
        CommandLine {
            style: format!("QPlainTextEdit{{background-color: rgb({r}, {g}, {b});}}"),
            ..Default::default()
        }
    }

    fn is_visible<'a>(&'a self, mut node: &'a Widget) -> bool {
        for _ in 0..=self.items.len() {
            if !node.visible {
                return false;
            }
            if matches!(node.parent.as_str(), "" | "main") {
                return true;
            }
            let Some(parent) = self.items.get(&node.parent) else {
                break;
            };
            node = parent;
        }
        false
    }

    fn reset_command_parent(&mut self, name: &str) {
        if self
            .main_command_geometry
            .as_ref()
            .is_some_and(|g| (g.parent == name && name != "main") || nested_under(self, &g.parent, name))
        {
            self.main_command_geometry = None;
        }
    }
}

fn command_geometry(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    match a.func() {
        "getMainCommandLineGeometry" => {
            let Some(g) = &w.widgets.main_command_geometry else {
                return ret(lua, Value::Nil);
            };
            return ret(lua, (g.x, g.y, g.width, g.height, g.parent.as_str(), g.max_height));
        }
        "resetMainCommandLineGeometry" => w.widgets.main_command_geometry = None,
        "setMainCommandLineGeometry" => {
            let (mut parent, i) = match a.raw_string(1) {
                Some(name) => (name, 2),
                None => ("main".to_owned(), 1),
            };
            let geometry = |index, label: &str| a.int(index, label).map(|n| n.clamp(-(1 << 29), 1 << 29));
            let x = geometry(i, "x-coordinate")?;
            let y = geometry(i + 1, "y-coordinate")?;
            let width = geometry(i + 2, "width")?;
            let height = geometry(i + 3, "height")?;
            let max_height = (!a.is_none_or_nil(i + 4))
                .then(|| geometry(i + 4, "maximum height"))
                .transpose()?;
            if width < 50 {
                return warn(lua, format!("width {width} is too narrow, it must be at least 50"));
            }
            if height < 10 {
                return warn(lua, format!("height {height} is too short, it must be at least 10"));
            }
            if let Some(max) = max_height.filter(|&max| max < height) {
                return warn(lua, format!("maximum height {max} is less than the height {height}"));
            }
            if parent.is_empty() || parent.eq_ignore_ascii_case("main") {
                parent = "main".to_owned();
            } else {
                let mut ancestor = parent.as_str();
                while !ancestor.is_empty() && ancestor != "main" {
                    let Some(item) = w
                        .widgets
                        .items
                        .get(ancestor)
                        .filter(|v| matches!(v.kind, "userwindow" | "scrollbox"))
                    else {
                        return warn(lua, format!("window '{parent}' not found"));
                    };
                    if !item.visible {
                        return warn(lua, format!("window '{parent}' is hidden"));
                    }
                    ancestor = &item.parent;
                }
            }
            w.widgets.main_command_geometry = Some(CommandGeometry {
                parent,
                x,
                y,
                width,
                height,
                max_height,
            });
        }
        _ => unreachable!(),
    }
    ret(lua, true)
}

#[derive(Default)]
pub struct CommandLine {
    /// Zero until the first scripted edit. Independent of local keyboard input.
    pub revision: u64,
    pub foreground: Option<[u8; 4]>,
    pub background: Option<[u8; 4]>,
    /// Label to opaque action ID and Lua event. Replacing a label invalidates stale clicks.
    pub menu: BTreeMap<String, (u64, String)>,
    pub suggestions: BTreeSet<String>,
    pub blacklist: BTreeSet<String>,
    pub text: String,
    pub style: String,
    pub placeholder: String,
    pub selected: bool,
    /// The server asked for hidden input: scripts cannot write the main field.
    pub hidden: bool,
    action: Option<Function>,
}

impl CommandLine {
    fn edited(&mut self, selected: bool) {
        // A script can delete and recreate a field between two UI snapshots.
        static NEXT_REVISION: AtomicU64 = AtomicU64::new(1);
        self.revision = NEXT_REVISION.fetch_add(1, Ordering::Relaxed);
        self.selected = selected;
    }

    pub fn clear_draft(&mut self) {
        self.text.clear();
        self.edited(false);
    }
}

/// Returns false when the host should process the submission normally.
/// Release the borrow before running an action that can delete its own input.
pub fn dispatch_command_line(windows: &SharedWindows, name: &str, text: &str) -> mlua::Result<bool> {
    let action = windows
        .borrow()
        .widgets
        .command_lines
        .get(name)
        .and_then(|line| line.action.clone());
    let Some(action) = action else { return Ok(false) };
    action.call::<()>(text)?;
    Ok(true)
}

fn command_line(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    // Host::sendCmdLine sets and selects the main field without submitting it.
    if a.func() == "sendCmdLine" {
        let command = a.string(1, "command")?;
        let line = w.widgets.command_lines.entry("main".into()).or_default();
        line.text = command;
        line.edited(true);
        return ret(lua, true);
    }
    let takes_text = matches!(
        a.func(),
        "printCmdLine"
            | "appendCmdLine"
            | "setCmdLineStyleSheet"
            | "setCmdLinePlaceholder"
            | "addCmdLineSuggestion"
            | "removeCmdLineSuggestion"
            | "addCmdLineBlacklist"
            | "removeCmdLineBlacklist"
    );
    let action = matches!(a.func(), "setCmdLineAction" | "resetCmdLineAction");
    let colour = matches!(a.func(), "setCommandForegroundColor" | "setCommandBackgroundColor");
    let named = match a.func() {
        "addCommandLineMenuEvent" => a.len() >= 3,
        "removeCommandLineMenuEvent" => a.len() >= 2,
        "setCommandForegroundColor" | "setCommandBackgroundColor" => a.type_name(1) == "string",
        _ => action || (!a.is_none_or_nil(1) && (!takes_text || a.len() > 1)),
    };
    let first = if named { 2 } else { 1 };
    let name = if named {
        a.to_string(1).ok_or_else(|| {
            a.raise(format!(
                "bad argument #1 type (command line name as string expected, got {})!",
                a.type_name(1)
            ))
        })?
    } else {
        "main".to_owned()
    };
    let text = if takes_text {
        a.string(a.len().max(1), "text")?
    } else {
        String::new()
    };
    // Mudlet checks every argument before it looks the command line up.
    match a.func() {
        "addCommandLineMenuEvent" => {
            a.string(first, "menu label")?;
            a.string(first + 1, "event name")?;
        }
        "removeCommandLineMenuEvent" => {
            a.string(first, "menu label")?;
        }
        _ => {}
    }
    if action && name.is_empty() {
        return warn(lua, "command line name cannot be an empty string");
    }
    let line = if name == "main" || name.is_empty() {
        if action {
            return warn(
                lua,
                "the main command line's action cannot be changed, use an alias to act on what is typed there",
            );
        }
        w.widgets.command_lines.entry("main".into()).or_default()
    } else if colour && matches!(kind(w, &name), Some("miniconsole" | "userwindow")) {
        // Mudlet colours a console's own command line whether or not it is shown yet.
        let born = w.widgets.born_command_line();
        w.widgets.command_lines.entry(name.clone()).or_insert(born)
    } else if let Some(line) = w.widgets.command_lines.get_mut(&name) {
        line
    } else {
        if colour {
            return warn(lua, format!("window/label '{name}' not found"));
        }
        if action {
            return warn(lua, format!("command line name '{name}' not found"));
        }
        // Mudlet's placeholder and style getters use the older diagnostic.
        if matches!(
            a.func(),
            "getCmdLineStyleSheet" | "setCmdLinePlaceholder" | "getCmdLinePlaceholder" | "resetCmdLinePlaceholder"
        ) {
            return warn(lua, format!("command-line name '{name}' not found"));
        }
        return warn(lua, format!(r#"command line "{name}" not found"#));
    };
    match a.func() {
        "addCommandLineMenuEvent" => {
            let label = a.string(first, "menu label")?;
            let event = a.string(first + 1, "event name")?;
            if label.is_empty()
                || label.len() > 256
                || label.chars().any(char::is_control)
                || event.is_empty()
                || event.len() > 512
            {
                return warn(lua, "invalid menu label or event name");
            }
            if line.menu.len() >= 64 && !line.menu.contains_key(&label) {
                return warn(lua, "command menu is full");
            }
            static NEXT_ACTION: AtomicU64 = AtomicU64::new(1);
            line.menu
                .insert(label, (NEXT_ACTION.fetch_add(1, Ordering::Relaxed), event));
        }
        "removeCommandLineMenuEvent" => {
            let label = a.string(first, "menu label")?;
            if line.menu.remove(&label).is_none() {
                return warn(lua, format!("cannot remove '{label}', menu item does not exist"));
            }
        }
        "setCommandForegroundColor" | "setCommandBackgroundColor" => {
            let mut rgba = [255; 4];
            for (i, key) in ["red", "green", "blue", "alpha"].iter().enumerate() {
                if i == 3 && a.len() < first + i {
                    break;
                }
                let value = a.int(first + i, &format!("{key} value 0-255"))?;
                let Ok(value) = u8::try_from(value) else {
                    return warn(lua, format!("{key} value {value} needs to be between 0-255"));
                };
                rgba[i] = value;
            }
            if a.func() == "setCommandForegroundColor" {
                line.foreground = Some(rgba);
            } else {
                line.background = Some(rgba);
            }
        }
        "addCmdLineSuggestion"
        | "removeCmdLineSuggestion"
        | "clearCmdLineSuggestions"
        | "addCmdLineBlacklist"
        | "removeCmdLineBlacklist"
        | "clearCmdLineBlacklist" => {
            let words = if a.func().ends_with("Blacklist") {
                &mut line.blacklist
            } else {
                &mut line.suggestions
            };
            if a.func().starts_with("add") {
                words.insert(text);
            } else if a.func().starts_with("remove") {
                words.remove(&text);
            } else {
                words.clear();
            }
            return Ok(MultiValue::new());
        }
        "clearCmdLine" => {
            line.clear_draft();
            return Ok(MultiValue::new());
        }
        // Mudlet writes these into the hidden-input box, which getCmdLine
        // never reads. Nothing a script supplies becomes a password here.
        "printCmdLine" | "appendCmdLine" if line.hidden => return Ok(MultiValue::new()),
        "printCmdLine" | "appendCmdLine" => {
            if a.func() == "appendCmdLine" {
                line.text.push_str(&text)
            } else {
                line.text = text
            }
            line.edited(false);
            return Ok(MultiValue::new());
        }
        "getCmdLine" => return ret(lua, line.text.as_str()),
        "selectCmdLineText" => line.edited(true),
        "setCmdLineStyleSheet" => {
            line.style = text;
            restyle_command(w, &name);
        }
        "getCmdLineStyleSheet" => return ret(lua, line.style.as_str()),
        "setCmdLinePlaceholder" | "resetCmdLinePlaceholder" => line.placeholder = text,
        "getCmdLinePlaceholder" => return ret(lua, line.placeholder.as_str()),
        "resetCmdLineAction" => line.action = None,
        "setCmdLineAction" => {
            let Some(Value::Function(f)) = a.get(2) else {
                return Err(a.type_error(2, "action", "function", false));
            };
            line.action = Some(f.clone());
        }
        _ => unreachable!(),
    }
    ret(lua, true)
}

// Both kinds of mapper announce creation (legacy name first), but
// repeated placement or reopening an existing dock does not create a view.
fn open_mapper(lua: &Lua, shared: &SharedWindows, a: &Args) -> Ret {
    let mut w = shared.try_borrow_mut().map_err(mlua::Error::external)?;
    let embedded = a.func() == "createMapper";
    let creating = w
        .widgets
        .mapper
        .as_ref()
        .is_none_or(|m| (m.dock == "embedded") != embedded);
    let result = map_widget(lua, &mut w, a)?;
    if creating && matches!(result.front(), Some(Value::Boolean(true))) {
        drop(w);
        let notify = lua.globals().get::<Function>("raiseEvent")?;
        notify.call::<()>("mapOpenEvent")?;
        notify.call::<()>("sysMapWindowOpened")?;
    }
    Ok(result)
}

fn map_widget(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let widgets = &mut w.widgets;
    match a.func() {
        "createMapper" => {
            let i = if a.len() > 4 { 2 } else { 1 };
            let mut parent = if i == 2 {
                a.string(1, "parent window name")?
            } else {
                "main".into()
            };
            if parent.is_empty() || parent.eq_ignore_ascii_case("main") {
                parent = "main".into();
            }
            let position = (a.int(i, "x")?, a.int(i + 1, "y")?);
            let size = (a.int(i + 2, "width")?.max(0), a.int(i + 3, "height")?.max(0));
            if parent != "main" && !w.user_window_sizes.contains_key(&parent) {
                return ret(lua, (false, format!("window '{parent}' not found")));
            }
            if widgets
                .mapper
                .as_ref()
                .is_some_and(|m| m.visible && m.dock != "embedded")
            {
                return ret(lua, (false, "cannot create mapper. Do you already use a map window?"));
            }
            let map = widgets.mapper.get_or_insert_with(Widget::default);
            if map.dock != "embedded" {
                widgets.stack_serial += 1;
                *map = Widget {
                    stack_order: widgets.stack_serial,
                    kind: "mapper",
                    parent,
                    dock: "embedded",
                    ..Default::default()
                };
            }
            map.position = position;
            map.size = size;
            map.visible = size.0 > 0 && size.1 > 0;
        }
        "openMapWidget" => {
            let area = match a.len() {
                0 => String::new(),
                1 => a
                    .raw_string(1)
                    .ok_or_else(|| a.type_error(1, "area", "string", false))?
                    .to_lowercase(),
                _ => "f".into(),
            };
            let position = if a.len() > 1 {
                (a.int(1, "x")?, a.int(2, "y")?)
            } else {
                (-1, -1)
            };
            let size = if a.len() > 2 {
                (a.int(3, "width")?, a.int(4, "height")?)
            } else {
                (-1, -1)
            };
            let current = widgets.mapper.as_ref().map_or("right", |m| m.dock);
            let Some(dock) = dock_area(&area, current) else {
                return bad_dock(lua, &area);
            };
            let map = widgets.mapper.get_or_insert_with(|| Widget {
                kind: "mapper",
                dock: "right",
                title: widgets.default_map_title.clone(),
                ..Default::default()
            });
            if map.dock == "embedded" {
                return warn(lua, "cannot create map widget. Do you already use an embedded mapper?");
            }
            map.visible = true;
            map.dock = dock;
            if dock == "floating" {
                if position.0 != -1 && position.1 != -1 {
                    map.position = position;
                }
                if size.0 != -1 && size.1 != -1 {
                    map.size = (size.0.max(0), size.1.max(0));
                }
            } else if !area.is_empty() {
                map.position = (0, 0);
                map.size = w.main_window_size.unwrap_or_default();
            }
        }
        "closeMapWidget" => {
            let Some(map) = widgets.mapper.as_mut().filter(|m| m.dock != "embedded") else {
                return warn(lua, "no map widget found to close");
            };
            if !map.visible {
                return warn(lua, "map widget already closed");
            }
            map.visible = false;
        }
        _ => {
            let Some(map) = widgets.mapper.as_mut().filter(|m| m.visible && m.dock != "embedded") else {
                return warn(lua, "no floating/dockable type map window found");
            };
            match a.func() {
                "getMapWindowTitle" => return ret(lua, map.title.as_str()),
                "getMapWidgetGeometry" => return ret(lua, (map.position.0, map.position.1, map.size.0, map.size.1)),
                "setMapWindowTitle" => {
                    let title = if a.is_empty() {
                        String::new()
                    } else {
                        a.string_optional(1, "title")?
                    };
                    map.title = if title.is_empty() {
                        widgets.default_map_title.clone()
                    } else {
                        title
                    };
                }
                _ => unreachable!(),
            }
        }
    }
    ret(lua, true)
}
