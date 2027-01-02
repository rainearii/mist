// Ported from Mudlet src/TLuaInterpreterUI.cpp at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2022 by Stephen Lyons,
// 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris Leacy,
// 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2023 by Lecker Kebap.
// GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Text functions of consoles (ported from Mudlet's `TLuaInterpreterUI`):
//! cursor, selection, formats, echo and links, over [`mud_core::Console`].
//!
//! Function names, arguments, return values and messages are Mudlet's, so
//! that its scripts run unchanged. The windows themselves are made by the
//! UI layer; this module only looks them up by name.

mod anchors;
pub(crate) mod appearance;
mod format;
pub(crate) use format::families;
mod geometry;
pub use geometry::Device;
mod log;
mod mouse;
pub use mouse::MouseAction;
mod query;
pub(crate) use query::{grid_size, is_split, pane_grid};
mod scroll;
mod silence;
pub use log::{timestamp, LogTemplate};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

use mlua::{Function, Lua, RegistryKey, Value};
use mud_core::console::{Background, NoFormat};
use mud_core::{Attr, Color, Console, Link, TBuffer, TChar};

use crate::{ret, warn, ApiError, ApiFn, Args, Registrar, Ret};

/// Label properties shared with the frontend for background and tint changes.
#[derive(Default)]
pub struct LabelAppearance {
    pub(crate) sheet_chain: Vec<crate::geyser::qss::Node>,
    pub movie: Option<crate::geyser::movies::Movie>,
    /// Text can replace the displayed GIF without unregistering it from profile statistics.
    pub(crate) movie_registered: bool,
    pub font_family: Option<String>,
    pub font_size: Option<i32>,
    // Keep the resolved sheet separate from the script's font so clearing it restores both properties.
    pub(crate) sheet_family: Option<String>,
    pub(crate) sheet_size: Option<i32>,
    pub(crate) sheet_minimum: (i32, i32),
    pub image: Option<String>,
    /// The image's dimensions as it was set; a size hint does not reread the file.
    pub(crate) image_size: Option<(usize, usize)>,
    /// The image is the label's content, as a QPixmap, and not drawn under text.
    pub(crate) pixmap: bool,
    /// Scripts can regenerate an SVG in place and reapply the same path.
    pub image_revision: u32,
    pub svg_tint: Option<Color>,
    pub rotation: f64,
    pub shear: (f64, f64),
    pub cursor: Option<u8>,
    pub link_style: Option<(String, String, bool)>,
    pub visited_links: BTreeSet<String>,
    pub custom_cursor: Option<(String, i32, i32)>,
}

impl LabelAppearance {
    /// QLabel::setText() with new text drops the movie and the pixmap, but
    /// leaves an SVG or a tiled image.
    pub(crate) fn drop_content(&mut self) {
        self.movie = None;
        if std::mem::take(&mut self.pixmap) {
            self.image = None;
        }
    }
}

#[derive(Default, Debug)]
struct LinkFunctions {
    keys: Mutex<HashMap<u32, Arc<RegistryKey>>>,
    expired: AtomicBool,
}

/// The last clipboard or console copy releases all actions together.
/// Never call Lua from Drop (a buffer can be on a worker thread).
#[derive(Debug)]
struct LinkCallbacks {
    functions: Weak<LinkFunctions>,
    handles: Vec<u32>,
}

impl Drop for LinkCallbacks {
    fn drop(&mut self) {
        if let Some(functions) = self.functions.upgrade() {
            let mut keys = functions.keys.lock().unwrap();
            for handle in &self.handles {
                keys.remove(handle);
            }
            functions.expired.store(true, Ordering::Release);
        }
    }
}

/// "hh:mm:ss.zzz " in front of each line.
const TIMESTAMP_COLUMNS: u16 = 13;

/// The consoles of a profile and what they share.
#[derive(Default)]
pub struct Windows {
    shrink_depth: u8,
    overflow_depth: u8,
    pub(crate) shrink_errors: std::rc::Weak<RefCell<crate::automation::Automation>>,
    pub mouse_actions: std::collections::BTreeMap<String, MouseAction>,
    mouse_serial: u64,
    pub log: log::Log,
    pub processing_prompt: bool,
    /// Row at the start of the trigger pass, independent of moveCursor().
    pub(crate) engine_cursor: Option<usize>,
    pub silence_incoming: bool,
    /// The server echoes input itself (password entry). The frontend keeps
    /// it current, so a command sent meanwhile is never printed.
    pub remote_echo: bool,
    pub(crate) active_line: Option<Rc<crate::automation::Layout>>,
    /// Number, urgency, text and what it is: "line", "prompt", "echo", "say" or "chat".
    pub announcements: std::collections::VecDeque<(u64, bool, String, &'static str)>,
    /// Screen reader mode: keep more of a burst, and the lines of the chat panel.
    pub reader: bool,
    announcement_id: u64,
    /// Room for the text of an announcement, used again by the next one.
    speech: (Vec<u16>, String),
    pub main_grid: Option<(i32, i32)>,
    /// A script chose the main console's wrap with setWindowWrap(). Until one
    /// does, the wrap follows the window.
    pub wrap_fixed: bool,
    /// Optional plain-text mirror of main-console echo() for terminal hosts.
    pub terminal_echo: Option<String>,
    pub widgets: crate::geyser::Widgets,
    pub main: Console,
    pub map_background: Option<Color>,
    pub map_exits: Option<Color>,
    /// Call sync_map_view before accepting input from a player-centred map.
    pub map_selection: BTreeSet<i32>,
    /// Pointer in world coordinates, independent of the window's pixel mouse.
    pub map_mouse: Option<(f64, f64, i32)>,
    pub(crate) contributors: crate::map_view::Contributors,
    pub(crate) map_anchor: Option<crate::map_view::Anchor>,
    /// The frontend supplies dimensions and pointer coordinates in pixels.
    device: Device,
    adaptive_owners: BTreeSet<String>,
    pub main_window_size: Option<(i32, i32)>,
    /// A headless layout can have virtual dimensions without a pointer.
    pub headless: bool,
    pub mouse_requested: bool,
    pub mouse_position: Option<(i32, i32)>,
    /// Docked user windows only. Mini consoles have no entry.
    pub user_window_sizes: HashMap<String, (i32, i32)>,
    last_reported_sizes: HashMap<String, (i32, i32)>,
    pub app_style_sheet: String,
    /// Families that packages brought, and how often some were added.
    pub package_fonts: BTreeSet<String>,
    pub fonts_added: u32,
    pub profile_style_sheet: String,
    main_text_sheet_font: (Option<String>, Option<i32>),
    main_console_sheet_font: (Option<String>, Option<i32>),
    pub full_window_background: Option<Background>,
    pub labels: HashMap<String, LabelAppearance>,
    /// Optional frontend image decoder check for labels and cover mode.
    /// Without a decoder the file must exist.
    pub image_loadable: Option<fn(&str) -> bool>,
    /// User borders in pixels, in top, right, bottom, left order.
    pub borders: [i32; 4],
    pub border_color: Option<[u8; 3]>,
    /// Mini consoles, user windows and buffers, by name.
    pub consoles: HashMap<String, Console>,
    /// What `copy()` and `cut()` fill and `paste()` reads.
    pub clipboard: TBuffer,
    link_functions: Arc<LinkFunctions>,
    last_link_function: u32,
}

pub type SharedWindows = Rc<RefCell<Windows>>;

impl Windows {
    /// The wrap to save and to size side panels by. One that only follows
    /// the window counts as the default: it says nothing about the profile.
    pub fn chosen_wrap(&self) -> i32 {
        if self.wrap_fixed {
            self.main.buffer.wrap_at
        } else {
            mud_core::console::DEFAULT_WRAP_AT
        }
    }

    /// Wraps the main console for a window `cols` wide and returns the width
    /// the game should format for, which leaves out the timestamps.
    pub fn fit_wrap(&mut self, cols: u16) -> u16 {
        let stamps = if self.main.show_timestamps {
            TIMESTAMP_COLUMNS
        } else {
            0
        };
        let room = cols.saturating_sub(stamps).max(1);
        if self.wrap_fixed {
            return u16::try_from(self.main.buffer.wrap_at).unwrap_or(u16::MAX).min(room);
        }
        self.main.buffer.wrap_at = room.into();
        room
    }

    /// The main pane draws with the profile sheet over the requested display
    /// font. Keep the latter on main for getFont, settings and font events.
    pub fn main_text_font(&self) -> (&str, i32) {
        let (family, size) = &self.main_text_sheet_font;
        let (own_family, own_size) = &self.main_console_sheet_font;
        (
            family
                .as_deref()
                .or(own_family.as_deref())
                .unwrap_or(&self.main.font_family),
            size.or(*own_size).unwrap_or(self.main.font_size),
        )
    }

    fn text_font_size(&self, name: &str) -> Option<i32> {
        if is_main(name) {
            Some(self.main_text_font().1)
        } else {
            self.console(name).map(|console| console.font_size)
        }
    }

    pub(crate) fn echo_main(&mut self, text: &str) {
        // TConsoleModel::echo: a trigger can replace the whole line after
        // echoing a newline. Only the end of the pass breaks the line.
        if self.in_trigger_pass() && !self.main.buffer.lines.is_empty() {
            let b = &mut self.main.buffer;
            let y = b.lines.len() - 1;
            let end = mud_core::Point::new(b.lines[y].len() as i32, y as i32);
            let text: Vec<u16> = text.encode_utf16().filter(|&c| c != 13).collect();
            let mut format = self.main.format;
            format.flags |= Attr::ECHO;
            b.insert_in_line(end, &text, format);
        } else {
            self.main.echo(text);
        }
        self.record_echo(text);
        if let Some(output) = &mut self.terminal_echo {
            output.push_str(text);
        }
    }

    /// Prints a sent command on the main console at once, as Mudlet does,
    /// in the colours of the main command line.
    pub fn print_command(&mut self, command: &str) {
        if self.remote_echo {
            return;
        }
        self.log.command(command);
        let line = self.widgets.command_lines.get("main");
        let colour = |set: Option<[u8; 4]>, unset: Color| set.map_or(unset, |[r, g, b, a]| Color { r, g, b, a });
        // Host.h: mCommandFgColor and mCommandBgColor.
        let fg = colour(line.and_then(|line| line.foreground), Color::rgb(113, 113, 0));
        let bg = colour(line.and_then(|line| line.background), Color::BLACK);
        let in_trigger = self.in_trigger_pass();
        self.main.print_command(command, fg, bg, in_trigger);
    }

    fn record_echo(&mut self, text: &str) {
        self.log.append(text);
        if !self.main.format.flags.intersects(Attr::CONCEALED | Attr::SILENCED) {
            self.queue_announcement(text, false, "echo");
        }
    }

    /// True while triggers run for a line of the main console.
    pub fn in_trigger_pass(&self) -> bool {
        self.engine_cursor.is_some()
    }

    pub fn new() -> Windows {
        Windows::default()
    }

    /// The main console for `""` and `"main"`, else the console of that name.
    pub fn console(&self, name: &str) -> Option<&Console> {
        if is_main(name) {
            Some(&self.main)
        } else {
            self.consoles.get(name)
        }
    }

    pub fn console_mut(&mut self, name: &str) -> Option<&mut Console> {
        if is_main(name) {
            Some(&mut self.main)
        } else {
            self.consoles.get_mut(name)
        }
    }

    /// The script function behind a handle in [`Link::functions`].
    pub fn link_function(&self, lua: &Lua, handle: u32) -> Option<Function> {
        let key = self.link_functions.keys.lock().unwrap().get(&handle)?.clone();
        lua.registry_value(&key).ok()
    }

    /// Dropped registry keys queue unrefs. Flush them on the Lua thread
    /// even when a server burst clears the last link and no new keys follow.
    pub fn expire_link_callbacks(&self, lua: &Lua) {
        if self.link_functions.expired.swap(false, Ordering::AcqRel) {
            lua.expire_registry_values();
        }
    }

    fn attach_callbacks(&mut self, name: &str, pending: Vec<(u32, RegistryKey)>) {
        let Some(&(first, _)) = pending.first() else { return };
        let callbacks = LinkCallbacks {
            functions: Arc::downgrade(&self.link_functions),
            handles: pending.iter().map(|(handle, _)| *handle).collect(),
        };
        self.link_functions
            .keys
            .lock()
            .unwrap()
            .extend(pending.into_iter().map(|(handle, key)| (handle, Arc::new(key))));
        self.console_mut(name)
            .unwrap()
            .buffer
            .links
            .hold_callbacks(first, Arc::new(callbacks));
    }
}

pub(crate) fn is_main(name: &str) -> bool {
    name.is_empty() || name == "main"
}

const FUNCTIONS: &[(&str, ApiFn<Windows>)] = &[
    ("silenceLine", silence::control),
    ("silenceText", silence::control),
    ("getLineSilencing", silence::control),
    ("announce", silence::announce),
    ("getScroll", scroll::control),
    ("scrollTo", scroll::control),
    ("scrollUp", scroll::control),
    ("scrollDown", scroll::control),
    ("getScrollBarVisible", scroll::control),
    ("enableScrollBar", scroll::control),
    ("disableScrollBar", scroll::control),
    ("enableTimeStamps", scroll::control),
    ("disableTimeStamps", scroll::control),
    ("timeStampsEnabled", scroll::control),
    ("appendBuffer", append_buffer),
    ("getColumnCount", query::grid),
    ("getRowCount", query::grid),
    ("getMainConsoleWidth", query::grid),
    ("getBackgroundColor", query::background),
    ("startLogging", log::start),
    ("appendLog", log::append),
    ("getTime", log::now),
    ("getTimestamp", log::stamp),
    ("getBgColor", query::color),
    ("getFgColor", query::color),
    ("isAnsiBgColor", query::color),
    ("isAnsiFgColor", query::color),
    ("getConsoleBufferSize", query::size),
    ("setConsoleBufferSize", query::size),
    ("createBuffer", query::create),
    ("isPrompt", query::prompt),
    ("pasteWindow", query::paste_window),
    ("calcFontSize", calc_font_size),
    ("clearWindow", clear_window),
    ("copy", copy),
    ("cut", cut),
    ("deleteLine", delete_line),
    ("deselect", deselect),
    ("disableScrolling", set_scrolling::<false>),
    ("echo", echo),
    ("echoLink", single_link),
    ("echoPopup", popup),
    ("enableScrolling", set_scrolling::<true>),
    ("getBorderTop", get_border::<0>),
    ("getBorderRight", get_border::<1>),
    ("getBorderBottom", get_border::<2>),
    ("getBorderLeft", get_border::<3>),
    ("getBorderSizes", get_border_sizes),
    ("getColumnNumber", get_column_number),
    ("getCurrentLine", get_current_line),
    ("getFont", get_font),
    ("getAvailableFonts", format::fonts),
    ("setFont", format::font),
    ("setTextFormat", format::text),
    ("wrapLine", format::wrap),
    ("setWindowWrapIndent", format::indent),
    ("setWindowWrapHangingIndent", format::indent),
    ("setBorderColor", format::border),
    ("getBorderColor", format::border),
    ("getFontSize", get_font_size),
    ("getLastLineNumber", get_last_line_number),
    ("getLineCount", get_line_count),
    ("getLineNumber", get_line_number),
    ("getLines", get_lines),
    ("getMainWindowInfo", geometry::info),
    ("setAdaptiveLayout", geometry::adaptive),
    ("getWindowGeometry", geometry::geometry),
    ("getImageSize", geometry::image),
    ("getLabelSizeHint", geometry::hint),
    ("getMainWindowSize", get_main_window_size),
    ("addMouseEvent", mouse::actions),
    ("getMouseEvents", mouse::actions),
    ("removeMouseEvent", mouse::actions),
    ("getMousePosition", get_mouse_position),
    ("getSelection", get_selection),
    ("getTextFormat", get_text_format),
    ("getUserWindowSize", get_user_window_size),
    ("getWindowWrap", get_window_wrap),
    ("insertLink", single_link),
    ("insertPopup", popup),
    ("insertHTML", insert_html),
    ("setLinkStyle", appearance::link_style),
    ("resetLinkStyle", appearance::link_style),
    ("clearVisitedLinks", appearance::link_style),
    ("insertText", insert_text),
    ("moveCursor", move_cursor),
    ("moveCursorEnd", move_cursor_end),
    ("paste", paste),
    ("replace", replace),
    ("resetBackgroundImage", reset_background_image),
    ("resetFormat", reset_format),
    ("resetSvgTint", appearance::apply),
    ("setSvgTint", appearance::apply),
    ("setSvgRotation", appearance::apply),
    ("resetSvgRotation", appearance::apply),
    ("setSvgShear", appearance::apply),
    ("resetSvgShear", appearance::apply),
    ("resetSvgTransform", appearance::apply),
    ("setLabelCursor", appearance::apply),
    ("setLabelCustomCursor", appearance::apply),
    ("scrollingActive", scrolling_active),
    ("selectCaptureGroup", select_capture_group),
    ("selectCurrentLine", select_current_line),
    ("selectSection", select_section),
    ("selectString", select_string),
    ("setBackgroundImage", set_background_image),
    ("setBgColor", set_bg_color),
    ("setBold", set_bold),
    ("setBorderTop", set_border::<0>),
    ("setBorderRight", set_border::<1>),
    ("setBorderBottom", set_border::<2>),
    ("setBorderLeft", set_border::<3>),
    ("setBorderSizes", set_border_sizes),
    ("setFgColor", set_fg_color),
    ("setFontSize", set_font_size),
    ("setMiniConsoleFontSize", set_font_size),
    ("setItalics", set_italics),
    ("setLink", single_link),
    ("setPopup", popup),
    ("setOverline", set_overline),
    ("setProfileStyleSheet", set_profile_style_sheet),
    ("setReverse", set_reverse),
    ("setStrikeOut", set_strike_out),
    ("setUnderline", set_underline),
];

/// Names of the console functions [`register`] defines.
pub fn function_names() -> impl Iterator<Item = &'static str> {
    FUNCTIONS.iter().map(|(name, _)| *name)
}

/// Deliver nested trims synchronously like TBuffer. Bound recursion when
/// a listener repeatedly fills the same console during dispatch.
pub fn notify_shrink(lua: &Lua, windows: &SharedWindows, name: &str, count: usize) -> mlua::Result<()> {
    const MAX_DEPTH: u8 = 8;
    if windows.borrow().shrink_depth >= MAX_DEPTH && count != 0 {
        return Err(mlua::Error::runtime(
            "sysBufferShrinkEvent: maximum listener depth reached",
        ));
    }
    if count == 0 {
        return Ok(());
    }
    let Some(raise) = lua.globals().get::<Option<Function>>("raiseEvent")? else {
        return Ok(());
    };
    windows.borrow_mut().shrink_depth += 1;
    let result = raise.call::<()>(("sysBufferShrinkEvent", name, count));
    windows.borrow_mut().shrink_depth -= 1;
    result
}

/// The font a script last set on a console, which a sheet's may cover.
/// A buffer has no font event.
fn script_font(w: &Windows, name: &str) -> Option<(String, i32)> {
    if !is_main(name) {
        if let Some(font) = w.widgets.items.get(name).and_then(|item| item.requested_font.as_ref()) {
            return Some(font.clone());
        }
    }
    own_font(w, name)
}

/// A font event reports what the console itself received, before pane styling.
fn own_font(w: &Windows, name: &str) -> Option<(String, i32)> {
    let console = w.console(name).filter(|console| !console.is_buffer)?;
    let covered = w
        .widgets
        .items
        .get(name)
        .filter(|_| !is_main(name))
        .and_then(|item| item.font_before_sheet.clone());
    Some(covered.unwrap_or_else(|| (console.font_family.clone(), console.font_size)))
}

/// Puts a listener's error in the profile's error list.
pub(crate) fn report_event_error(shared: &SharedWindows, event: &str, result: mlua::Result<()>) {
    let Err(error) = result else { return };
    if let Some(automation) = shared.borrow().shrink_errors.upgrade() {
        if let Ok(mut state) = automation.try_borrow_mut() {
            state.errors.push(format!("{event}: {error}"));
        }
    }
}

/// Defines the console functions as Lua globals working on `windows`.
pub fn register(lua: &Lua, windows: &SharedWindows) -> mlua::Result<()> {
    let registrar = Registrar::new(lua)?;
    for &(name, function) in FUNCTIONS {
        let shared = Rc::clone(windows);
        registrar.define(name, move |lua, args| {
            let mut windows = shared
                .try_borrow_mut()
                .map_err(|_| mlua::Error::runtime(format!("{name}: called while its state is in use")))?;
            let target = if args.len() >= 2 || matches!(name, "paste" | "pasteWindow" | "appendBuffer") {
                args.raw_string(1)
            } else {
                None
            };
            let resized = matches!(
                name,
                "enableTimeStamps"
                    | "disableTimeStamps"
                    | "scrollTo"
                    | "scrollUp"
                    | "scrollDown"
                    | "enableScrolling"
                    | "disableScrolling"
                    | "clearWindow"
                    | "deleteLine"
            )
            // Without a window's name these act on the main console. A line
            // number names no window, and looking for one does no harm.
            .then(|| args.to_string(1).unwrap_or_default());
            let watched = target.as_ref().and_then(|target| {
                let pane = windows.consoles.get(target)?;
                (!pane.scrolling_enabled && !pane.is_buffer).then_some((target, pane.buffer.append_revision()))
            });
            let font_target = matches!(name, "setFont" | "setFontSize" | "setMiniConsoleFontSize")
                .then(|| target.clone().unwrap_or_default());
            let script_before = font_target.as_ref().and_then(|target| script_font(&windows, target));
            let pane_before =
                (name == "setProfileStyleSheet" || font_target.as_deref().is_some_and(is_main)).then(|| {
                    let (family, size) = windows.main_text_font();
                    (family.to_owned(), size)
                });
            let result = function(lua, &mut windows, args);
            if font_target.as_deref().is_some_and(is_main) && script_font(&windows, "main") != script_before {
                windows.main_console_sheet_font = crate::geyser::qss::window_font(
                    &windows.profile_style_sheet,
                    &windows.widgets.console_chain("main", false),
                );
            }
            if pane_before.is_some_and(|(family, size)| windows.main_text_font() != (family.as_str(), size)) {
                windows.layout_frames();
            }
            // The main event names the display font even when a sheet covers it.
            let new_font = font_target
                .filter(|target| script_font(&windows, target) != script_before)
                .and_then(|target| {
                    let (family, size) = own_font(&windows, &target)?;
                    let target = if is_main(&target) { "main".to_owned() } else { target };
                    Some((target, family, size))
                });
            let overflow = watched.and_then(|(target, before)| {
                let pane = windows.consoles.get(target)?;
                if pane.buffer.append_revision() == before {
                    return None;
                }
                let (_, rows) = query::grid_size(&windows, target)?;
                let excess = pane.buffer.len().saturating_sub(rows as usize);
                (excess > 0).then_some((target, excess))
            });
            let font_changed = new_font.as_ref().is_some_and(|(target, _, _)| target == "main");
            // Rejected links may drop pending registry keys before a
            // LinkCallbacks owner exists to schedule their release.
            if matches!(
                name,
                "echoLink" | "insertLink" | "setLink" | "echoPopup" | "insertPopup" | "setPopup"
            ) && !matches!(&result, Ok(values) if matches!(values.front(), Some(Value::Boolean(true))))
            {
                windows.link_functions.expired.store(true, Ordering::Release);
            }
            windows.expire_link_callbacks(lua);
            let main_removed = windows.main.apply_trims();
            let mini = target.as_ref().and_then(|target| {
                let removed = windows.consoles.get_mut(target)?.apply_trims();
                (removed > 0).then_some((target, removed))
            });
            drop(windows);
            // Listener errors must not change an already completed edit or skip later events.
            let report_error = |event: &str, result| report_event_error(&shared, event, result);
            report_error(
                "sysBufferShrinkEvent",
                notify_shrink(lua, &shared, "main", main_removed),
            );
            if let Some((target, count)) = mini {
                report_error("sysBufferShrinkEvent", notify_shrink(lua, &shared, target, count));
            }
            if let Some((target, count)) = overflow {
                let report = || -> mlua::Result<()> {
                    if shared.borrow().overflow_depth >= 8 {
                        return Err(mlua::Error::runtime("maximum listener depth reached"));
                    }
                    if let Some(raise) = lua.globals().get::<Option<Function>>("raiseEvent")? {
                        shared.borrow_mut().overflow_depth += 1;
                        let result = raise.call::<()>(("sysWindowOverflowEvent", target.as_str(), count));
                        shared.borrow_mut().overflow_depth -= 1;
                        result?;
                    }
                    Ok(())
                };
                report_error("sysWindowOverflowEvent", report());
            }
            if let Some(target) = resized {
                crate::geyser::sync_console_size(lua, &shared, &target);
            }
            if let Some((target, family, size)) = new_font {
                let report = || -> mlua::Result<()> {
                    if let Some(raise) = lua.globals().get::<Option<Function>>("raiseEvent")? {
                        raise.call::<()>(("sysFontChangeEvent", target, family, size))?;
                    }
                    Ok(())
                };
                report_error("sysFontChangeEvent", report());
            }
            // Host::updateConsolesFont: only a change of the main console's
            // font is a profile setting. Handlers may call window functions.
            if font_changed {
                // A console without the event API has no listener to tell.
                if let Some(raise) = lua.globals().get::<Option<Function>>("raiseEvent")? {
                    // A sysFontChangeEvent handler may have changed the display font again.
                    let font = {
                        let windows = shared.borrow();
                        (windows.main.font_family.clone(), windows.main.font_size)
                    };
                    raise.call::<()>(("sysSettingChanged", "main window font", font.0, font.1))?;
                }
            }
            result
        })?;
    }
    Ok(())
}

/// Mudlet: `WINDOW_NAME()`: a missing name means the main console.
fn window_name(a: &Args, pos: usize) -> Result<String, ApiError> {
    if a.is_none_or_nil(pos) {
        return Ok(String::new());
    }
    a.to_string(pos).ok_or_else(|| {
        a.raise(format!(
            "bad argument #{pos} type (window name as string expected, got {})!",
            a.type_name(pos)
        ))
    })
}

/// The window name at position 1 when the call has more than `rest`
/// arguments, and the position of the first argument after it.
fn leading_window_name(a: &Args, rest: usize) -> Result<(String, usize), ApiError> {
    if a.len() > rest {
        Ok((window_name(a, 1)?, 2))
    } else {
        Ok((String::new(), 1))
    }
}

/// Mudlet: `windowNotFound()`.
fn not_found(lua: &Lua, name: &str) -> Ret {
    warn(lua, format!("window \"{name}\" not found"))
}

fn nothing() -> Ret {
    Ok(mlua::MultiValue::new())
}

pub(crate) fn clear_window(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = if a.is_empty() {
        String::new()
    } else {
        // Mudlet reports the shared function's name whichever alias was called.
        a.to_string(1).ok_or_else(|| {
            ApiError::Raise(format!(
                "clearUserWindow: bad argument #1 type (window name as string is optional, got {}!)",
                a.type_name(1)
            ))
        })?
    };
    if is_main(&name) {
        w.silence_incoming = false;
        w.announcements.clear();
        // clear() leaves an empty row. The trigger's original row is gone
        // even if its index was zero.
        if w.engine_cursor.is_some() {
            w.engine_cursor = Some(1);
        }
    }
    match w.console_mut(&name) {
        Some(console) => {
            console.clear();
            nothing()
        }
        // Mudlet names the kind when another widget owns the name.
        None => crate::geyser::unavailable_window(lua, w, &name),
    }
}

fn copy(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    let Windows {
        main,
        consoles,
        clipboard,
        ..
    } = w;
    let console = if is_main(&name) {
        Some(&*main)
    } else {
        consoles.get(&name)
    };
    match console {
        Some(console) => {
            console.copy_to(clipboard);
            nothing()
        }
        None => not_found(lua, &name),
    }
}

fn record_edit(w: &Windows, name: &str, at: mud_core::Point, removed: i32, text: &str) {
    if is_main(name) {
        if let Some(layout) = &w.active_line {
            layout.edit(&w.main.buffer, at, removed, text);
        }
    }
}

fn cut(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    // Only a real string names a window here; anything else is the main one.
    let name = a.raw_string(1).unwrap_or_default();
    let Windows {
        main,
        consoles,
        clipboard,
        ..
    } = w;
    let console = if is_main(&name) {
        Some(main)
    } else {
        consoles.get_mut(&name)
    };
    match console {
        Some(console) => {
            let (begin, end) = console.selected();
            console.cut_to(clipboard);
            record_edit(w, &name, begin, end.x - begin.x, "");
            ret(lua, true)
        }
        None => not_found(lua, &name),
    }
}

fn paste(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    if is_main(&name) {
        let at = w.main.cursor();
        // Below the last line it appends instead.
        let text = match w.clipboard.lines.front() {
            Some(line) if w.main.buffer.len() as i32 - 1 > at.y => line.text_string(),
            _ => String::new(),
        };
        w.main.paste(&w.clipboard);
        record_edit(w, &name, at, 0, &text);
        return nothing();
    }
    match w.consoles.get_mut(&name) {
        Some(console) => {
            console.paste(&w.clipboard);
            nothing()
        }
        None => not_found(lua, &name),
    }
}

fn append_buffer(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    // Mist stages the trailing empty row before firing triggers. Mudlet
    // appends to the active line first and terminates it in appendBuffer.
    if is_main(&name) && w.clipboard.lines.front().is_some_and(|row| !row.is_empty()) {
        if let Some(layout) = &w.active_line {
            let buffer = &mut w.main.buffer;
            if buffer.lines.back().is_some_and(|row| row.is_empty())
                && layout
                    .positions(buffer)
                    .last()
                    .is_some_and(|y| *y + 2 == buffer.lines.len())
            {
                buffer.lines.pop_back();
            }
        }
    }
    let Windows {
        main,
        consoles,
        clipboard,
        ..
    } = w;
    let console = if is_main(&name) {
        Some(main)
    } else {
        consoles.get_mut(&name)
    };
    match console {
        Some(console) => {
            console.buffer.echoing_text = true;
            console.buffer.append_buffer(clipboard);
            console.buffer.echoing_text = false;
            console.follow_new_lines();
            nothing()
        }
        None => not_found(lua, &name),
    }
}

fn delete_line(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    let Some(console) = w.console_mut(&name) else {
        return not_found(lua, &name);
    };
    let marker = console
        .buffer
        .lines
        .get(console.cursor().y as usize)
        .map(|line| line.trigger_row);
    if console.delete_line_at_cursor() && is_main(&name) {
        if let Some(marker) = marker {
            w.log.deleted(marker);
        }
    }
    ret(lua, true)
}

fn deselect(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    let Some(console) = w.console_mut(&name) else {
        return not_found(lua, &name);
    };
    console.deselect();
    ret(lua, true)
}

fn reset_format(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    let Some(console) = w.console_mut(&name) else {
        return not_found(lua, &name);
    };
    console.reset_format();
    ret(lua, true)
}

fn move_cursor_end(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    let Some(console) = w.console_mut(&name) else {
        return not_found(lua, &name);
    };
    console.move_cursor_end();
    nothing()
}

fn select_current_line(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    let Some(console) = w.console_mut(&name) else {
        return not_found(lua, &name);
    };
    console.select_current_line();
    nothing()
}

pub(crate) fn echo(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let (name, text) = if a.len() > 1 {
        (a.string_optional(1, "console name")?, a.string(2, "text to display")?)
    } else {
        (String::new(), a.string(1, "text to display")?)
    };
    if is_main(&name) {
        w.echo_main(&text);
        return ret(lua, true);
    }
    if let Some(widget) = w.widgets.items.get_mut(&name).filter(|v| v.kind == "label") {
        if let Some(label) = w.labels.get_mut(&name) {
            if widget.text != text {
                label.drop_content();
            } else if let Some(movie) = &mut label.movie {
                // A repeated empty string stops playback but leaves the movie attached.
                movie.stop();
            }
        }
        widget.text_assigned = true;
        widget.text = if let Some(label) = w.labels.get(&name) {
            label.restore_anchors(&widget.text, text)
        } else {
            text
        };
        return ret(lua, true);
    }
    match w.consoles.get_mut(&name) {
        Some(console) => {
            console.append_text(&text);
            ret(lua, true)
        }
        None => warn(lua, format!("console/label '{name}' does not exist")),
    }
}

/// Link and popup overloads distinguish a window name from a format flag
/// by checking the type of the fourth argument.
fn link_prefix(a: &Args) -> Result<(String, String, usize, bool), ApiError> {
    let n = a.len();
    let fourth_is_flag = matches!(a.get(4), Some(Value::Boolean(_)));
    let has_window = n > 4 || (n == 4 && !fourth_is_flag);
    let has_flag = n > 4 || (n == 4 && fourth_is_flag);
    let mut pos = 1;
    let name = if has_window {
        pos += 1;
        a.string(1, "window name")?
    } else {
        String::new()
    };
    let text = a.string(pos, "text")?;
    Ok((name, text, pos, has_flag))
}

/// As with popups, keep a Lua callback local until the console accepts the link.
fn single_link(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let setting = a.func() == "setLink";
    let (name, text, pos, has_flag) = if setting {
        let (name, pos) = leading_window_name(a, 2)?;
        (name, String::new(), pos, false)
    } else {
        let (name, text, pos, flag) = link_prefix(a)?;
        (name, text, pos + 1, flag)
    };
    let mut pending = None;
    let mut handle = 0;
    let command = if let Some(Value::Function(function)) = a.get(pos) {
        handle = w
            .last_link_function
            .checked_add(1)
            .ok_or_else(|| a.raise("link function handles exhausted"))?;
        pending = Some(lua.create_registry_value(function)?);
        String::new()
    } else {
        a.to_string(pos).ok_or_else(|| {
            a.raise(format!(
                "bad argument #{pos} type (command as string or function expected, got {}!)",
                a.type_name(pos)
            ))
        })?
    };
    let hint = a.string(pos + 1, if setting { "tooltip" } else { "hint" })?;
    let current = has_flag && a.boolean(pos + 2, "useCurrentFormat")?;
    let link = Link {
        commands: vec![command],
        hints: vec![hint],
        functions: vec![handle],
    };
    let trigger = is_main(&name) && w.engine_cursor.is_some();
    let Some(console) = w.console_mut(&name) else {
        return not_found(lua, &name);
    };
    match a.func() {
        "echoLink" => {
            console.echo_link(&text, link, current);
            if is_main(&name) {
                w.record_echo(&text);
            }
        }
        "insertLink" => {
            if text.is_empty() {
                return warn(lua, "text is empty - cannot create link");
            }
            let at = console.cursor();
            if !console.insert_link_during(&text, link, current, trigger) {
                return warn(lua, "the cursor is outside the text - cannot create link");
            }
            record_edit(w, &name, at, 0, &text);
        }
        "setLink" => {
            if !console.set_link(link) {
                return warn(lua, "no text is selected - cannot create link");
            }
        }
        _ => unreachable!(),
    }
    if let Some(key) = pending {
        w.attach_callbacks(&name, vec![(handle, key)]);
        w.last_link_function = handle;
    }
    ret(lua, true)
}

/// Mudlet iterates both tables with lua_next, including non-array keys.
/// Keep registry handles local until the entire popup has been accepted.
fn popup(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let (name, text, pos, has_flag) = if a.func() == "setPopup" {
        let (name, pos) = leading_window_name(a, 2)?;
        (name, String::new(), pos, false)
    } else {
        let (name, text, pos, flag) = link_prefix(a)?;
        (
            name,
            text.split('\0').next().unwrap_or_default().to_owned(),
            pos + 1,
            flag,
        )
    };
    let mut link = Link::default();
    let mut pending = Vec::new();
    let mut last = w.last_link_function;
    for (index, what, item) in [
        (pos, "commands/functions", "command as string or function"),
        (pos + 1, "hints", "hint as string"),
    ] {
        let table = a
            .raw_table(index)
            .ok_or_else(|| a.type_error(index, what, "table", false))?;
        for (i, pair) in table.pairs::<Value, Value>().enumerate() {
            let (_, value) = pair?;
            if index == pos {
                if let Value::Function(f) = value {
                    last = last
                        .checked_add(1)
                        .ok_or_else(|| a.raise("link function handles exhausted"))?;
                    pending.push((last, lua.create_registry_value(f)?));
                    link.commands.push(String::new());
                    link.functions.push(last);
                    continue;
                }
            }
            let kind = crate::args::type_name(&value);
            let Some(s) = lua.coerce_string(value)? else {
                return Err(a.raise(format!(
                    "bad item #{} in table argument #{index} in type ({item} expected, got {kind}!)",
                    i + 1
                )));
            };
            let mut s = s.to_string_lossy();
            if let Some(nul) = s.find('\0') {
                s.truncate(nul);
            }
            if index == pos {
                link.commands.push(s);
                link.functions.push(0);
            } else {
                link.hints.push(s);
            }
        }
    }
    let current = has_flag && a.boolean(pos + 2, "useCurrentFormat")?;
    let trigger = is_main(&name) && w.engine_cursor.is_some();
    let Some(console) = w.console_mut(&name) else {
        return not_found(lua, &name);
    };
    if a.func() == "insertPopup" && text.is_empty() {
        return warn(lua, "text is empty - cannot create popup");
    }
    let (commands, hints) = (link.commands.len(), link.hints.len());
    if !(commands..=commands + 1).contains(&hints) {
        return warn(lua, format!("command table and hint table sizes do not match up ({commands} and {hints}, either they must be the same or there should be one extra hint) - cannot create popup"));
    }
    match a.func() {
        "echoPopup" => {
            console.echo_link(&text, link, current);
            if is_main(&name) {
                w.record_echo(&text);
            }
        }
        "insertPopup" => {
            let at = console.cursor();
            if !console.insert_link_during(&text, link, current, trigger) {
                return warn(lua, "the cursor is outside the text - cannot create popup");
            }
            record_edit(w, &name, at, 0, &text);
        }
        "setPopup" => {
            if !console.set_link(link) {
                return warn(lua, "no text is selected - cannot create popup");
            }
        }
        _ => unreachable!(),
    }
    w.attach_callbacks(&name, pending);
    w.last_link_function = last;
    ret(lua, true)
}

fn get_current_line(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let (name, flag_pos) = if matches!(a.get(1), Some(Value::Boolean(_))) {
        (String::new(), 1)
    } else {
        (window_name(a, 1)?, 2)
    };
    let full_error_reporting =
        !a.is_none_or_nil(flag_pos) && a.boolean_optional(flag_pos, "enableFullErrorReporting {default = false}")?;
    let Some(console) = w.console(&name) else {
        if full_error_reporting {
            return not_found(lua, &name);
        }
        return ret(
            lua,
            (
                "ERROR: mini console does not exist",
                format!("window \"{name}\" not found"),
            ),
        );
    };
    ret(lua, console.current_line().unwrap_or_default())
}

fn get_last_line_number(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    match w.console(&name) {
        Some(console) => ret(lua, console.buffer.last_line_number()),
        None => ret(lua, -1),
    }
}

fn get_line_count(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    match w.console(&name) {
        // Mudlet reports the number of the last line here, too.
        Some(console) => ret(lua, console.buffer.last_line_number()),
        None => not_found(lua, &name),
    }
}

fn get_line_number(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    match w.console(&name) {
        Some(console) => ret(lua, console.cursor().y),
        None => not_found(lua, &name),
    }
}

fn get_column_number(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    match w.console(&name) {
        Some(console) => ret(lua, console.cursor().x),
        None => not_found(lua, &name),
    }
}

fn get_window_wrap(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    match w.console(&name) {
        Some(console) => ret(lua, console.buffer.wrap_at),
        None => not_found(lua, &name),
    }
}

fn get_lines(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let (name, pos) = if a.len() > 2 {
        let what = r#"mini console, user window or buffer name {may be omitted for the "main" console}"#;
        (a.string_optional(1, what)?, 2)
    } else {
        (String::new(), 1)
    };
    let from = a.int(pos, "start line")?;
    let to = a.int(pos + 1, "end line")?;
    match w.console(&name) {
        Some(console) => ret(lua, lua.create_sequence_from(console.lines(from, to))?),
        None => warn(lua, format!("mini console, user window or buffer '{name}' not found")),
    }
}

fn move_cursor(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let (name, pos) = leading_window_name(a, 2)?;
    let x = a.int(pos, "x")?;
    let y = a.int(pos + 1, "y")?;
    match w.console_mut(&name) {
        Some(console) => ret(lua, console.move_cursor(x, y)),
        None => not_found(lua, &name),
    }
}

fn select_capture_group(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let active = lua.app_data_ref::<crate::automation::TriggerCapture>();
    let state = if a.is_none_or_nil(2) {
        active.as_deref()
    } else {
        let index = a.int(2, "multimatches row")?;
        active
            .as_deref()
            .and_then(|s| s.row(usize::try_from(index).ok()?.checked_sub(1)?))
    };
    let found = state.and_then(|state| state.found.as_ref());
    let index = if let Some(number) = a.to_number(1) {
        (number as usize).checked_sub(1)
    } else {
        let name = a
            .to_string(1)
            .ok_or_else(|| a.type_error(1, "capture group", "number or capture group name as string", false))?;
        found.and_then(|m| m.named_indices.iter().rfind(|(key, _)| *key == name).map(|(_, i)| *i))
    };
    let span = found
        .and_then(|m| m.captures.get(index?))
        .filter(|c| c.position >= 0 && !c.text.is_empty());
    // Mudlet returns the console selection boolean as a number.
    let result = state.zip(span).map_or(-1, |(state, c)| {
        i32::from(state.select(w, c.position, c.text.encode_utf16().count() as i32, &c.text))
    });
    drop(active);
    ret(lua, result)
}

fn select_section(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let (name, pos) = leading_window_name(a, 2)?;
    let from = a.int(pos, "from position")?;
    let length = a.int(pos + 1, "length")?;
    match w.console_mut(&name) {
        Some(console) => ret(lua, console.select_section(from, length)),
        None => not_found(lua, &name),
    }
}

fn select_string(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let (name, pos) = leading_window_name(a, 2)?;
    let text = a.string(pos, "text to select")?;
    let occurrence = a.int(pos + 1, "match count {1 for first}")?;
    match w.console_mut(&name) {
        Some(console) => ret(lua, console.select_string(&text, occurrence)),
        None => not_found(lua, &name),
    }
}

fn get_selection(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    let Some(console) = w.console(&name) else {
        return not_found(lua, &name);
    };
    match console.selection() {
        Some(selection) => ret(lua, (selection.text, selection.start, selection.length)),
        None => warn(lua, "the selection is no longer valid"),
    }
}

fn get_text_format(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = if a.is_empty() {
        String::new()
    } else {
        a.string_optional(1, "window name")?
    };
    let shown = if is_main(&name) { "main" } else { name.as_str() };
    let Some(console) = w.console(&name) else {
        return warn(lua, format!("window '{shown}' not found"));
    };
    let format = match console.text_attributes() {
        Ok(format) => format,
        Err(NoFormat::InvalidSelection) => {
            return warn(lua, format!("current selection invalid in window '{shown}'"));
        }
        Err(NoFormat::NoCharacter) => {
            return warn(
                lua,
                format!("no character under cursor or selection in window '{shown}'"),
            );
        }
    };
    ret(lua, text_format_table(lua, format)?)
}

fn text_format_table(lua: &Lua, format: TChar) -> mlua::Result<mlua::Table> {
    let flags = format.flags;
    let underlines = Attr::UNDERLINE | Attr::UNDERLINE_WAVY | Attr::UNDERLINE_DOTTED | Attr::UNDERLINE_DASHED;
    let underline_style = if !flags.intersects(underlines) {
        "none"
    } else if flags.contains(Attr::UNDERLINE_WAVY) {
        "wavy"
    } else if flags.contains(Attr::UNDERLINE_DOTTED) {
        "dotted"
    } else if flags.contains(Attr::UNDERLINE_DASHED) {
        "dashed"
    } else {
        "solid"
    };
    let blinking = if flags.contains(Attr::FAST_BLINK) {
        "fast"
    } else if flags.contains(Attr::BLINK) {
        "slow"
    } else {
        "none"
    };
    let alternate_font = (1..=9u8).find(|n| flags.contains(Attr::alt_font(*n))).unwrap_or(0);
    let rgb = |color: Color| lua.create_sequence_from([color.r, color.g, color.b]);
    let table = lua.create_table()?;
    table.set("bold", flags.contains(Attr::BOLD))?;
    table.set("italic", flags.contains(Attr::ITALIC))?;
    table.set("overline", flags.contains(Attr::OVERLINE))?;
    table.set("reverse", flags.contains(Attr::REVERSE))?;
    table.set("strikeout", flags.contains(Attr::STRIKEOUT))?;
    table.set("underline", flags.intersects(underlines))?;
    table.set("underlineStyle", underline_style)?;
    table.set("blinking", blinking)?;
    table.set("concealed", flags.contains(Attr::CONCEALED))?;
    table.set("alternateFont", alternate_font)?;
    table.set("foreground", rgb(format.fg)?)?;
    table.set("background", rgb(format.bg)?)?;
    table.set("backgroundAlpha", format.bg.a)?;
    Ok(table)
}

/// A colour component, or the message for one outside 0 to 255.
fn component(value: i32, which: &str) -> Result<u8, String> {
    u8::try_from(value).map_err(|_| format!("{which} value {value} needs to be between 0-255"))
}

fn set_fg_color(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let (name, pos) = leading_window_name(a, 3)?;
    let mut rgb = [0u8; 3];
    for (i, which) in ["red", "green", "blue"].into_iter().enumerate() {
        let value = a.int(pos + i, &format!("{which} component value"))?;
        match component(value, which) {
            Ok(value) => rgb[i] = value,
            Err(message) => return warn(lua, message),
        }
    }
    let Some(console) = w.console_mut(&name) else {
        return not_found(lua, &name);
    };
    console.set_fg_color(Color::rgb(rgb[0], rgb[1], rgb[2]));
    ret(lua, true)
}

fn set_bg_color(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let mut pos = 1;
    let mut name = String::new();
    if a.to_number(1).is_none() {
        match a.raw_string(1) {
            Some(window) => {
                name = window;
                pos = 2;
            }
            None => {
                return Err(a.raise(format!(
                    "bad argument #1 type (window name as string, or red value 0-255 as number expected, got {}!)",
                    a.type_name(1)
                )));
            }
        }
    }
    let Some(red) = a.to_number(pos) else {
        return Err(a.raise(format!(
            "bad argument #{pos} type (red value 0-255 as number expected, got {}!)",
            a.type_name(pos)
        )));
    };
    // The saturating cast keeps a huge number out of range.
    let mut rgba = [red as i32, 0, 0, 255];
    rgba[1] = a.int(pos + 1, "green value 0-255")?;
    rgba[2] = a.int(pos + 2, "blue value 0-255")?;
    if a.len() > pos + 2 {
        rgba[3] = a.int_optional(pos + 3, "alpha value 0-255")?;
    }
    let mut parts = [0u8; 4];
    for (i, which) in ["red", "green", "blue", "alpha"].into_iter().enumerate() {
        match component(rgba[i], which) {
            Ok(value) => parts[i] = value,
            Err(message) => return warn(lua, message),
        }
    }
    let Some(console) = w.console_mut(&name) else {
        return not_found(lua, &name);
    };
    console.set_bg_color(Color {
        r: parts[0],
        g: parts[1],
        b: parts[2],
        a: parts[3],
    });
    ret(lua, true)
}

fn set_attribute(lua: &Lua, w: &mut Windows, a: &Args, attribute: Attr, what: &str) -> Ret {
    let (name, pos) = leading_window_name(a, 1)?;
    let enabled = a.boolean(pos, &format!("enable {what} attribute"))?;
    let Some(console) = w.console_mut(&name) else {
        return not_found(lua, &name);
    };
    console.set_attributes(attribute, enabled);
    ret(lua, true)
}

fn set_bold(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    set_attribute(lua, w, a, Attr::BOLD, "bold")
}

fn set_italics(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    set_attribute(lua, w, a, Attr::ITALIC, "italic")
}

fn set_overline(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    set_attribute(lua, w, a, Attr::OVERLINE, "overline")
}

fn set_reverse(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    set_attribute(lua, w, a, Attr::REVERSE, "reverse")
}

fn set_strike_out(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    set_attribute(lua, w, a, Attr::STRIKEOUT, "strikeout")
}

fn set_underline(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    set_attribute(lua, w, a, Attr::UNDERLINE, "underline")
}

// Mudlet routes this legacy function through Host::insertWindowText.
// The markup is ordinary console text, including the angle brackets.
fn insert_html(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let text = a.string(1, "sendText")?;
    let at = w.main.cursor();
    w.main.insert_text(&text);
    record_edit(w, "main", at, 0, &text);
    ret(lua, ())
}

fn insert_text(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let (name, pos) = leading_window_name(a, 1)?;
    let text = a.qt_string(pos, "text")?;
    let trigger = is_main(&name) && w.engine_cursor.is_some();
    let Some(console) = w.console_mut(&name) else {
        return not_found(lua, &name);
    };
    let at = console.cursor();
    // TConsoleModel::insertText leaves embedded newlines for wrapLine
    // while a trigger is running, even at the end of the current row.
    if trigger {
        let units: Vec<_> = text.encode_utf16().collect();
        console.buffer.insert_in_line(at, &units, console.format);
    } else {
        console.insert_text(&text);
    }
    record_edit(w, &name, at, 0, &text);
    ret(lua, true)
}

fn replace(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    // GUIUtils passes an explicit nil or boolean as keepColor on main.
    let (name, pos) = if a.len() == 2 && matches!(a.get(2), Some(Value::Nil | Value::Boolean(_))) {
        (String::new(), 1)
    } else {
        leading_window_name(a, 1)?
    };
    let text = a.string(pos, "with")?;
    // Any truthy value counts, as it always has in Mudlet.
    let keep_color = a.truthy(pos + 1);
    let Some(console) = w.console_mut(&name) else {
        return not_found(lua, &name);
    };
    let (begin, end) = console.selected();
    if console.replace(&text, keep_color) {
        record_edit(w, &name, begin, end.x - begin.x, &text);
    }
    ret(lua, true)
}

fn get_border<const SIDE: usize>(lua: &Lua, w: &mut Windows, _: &Args) -> Ret {
    ret(lua, w.borders[SIDE])
}

fn get_border_sizes(lua: &Lua, w: &mut Windows, _: &Args) -> Ret {
    let sizes = lua.create_table()?;
    for (name, size) in ["top", "right", "bottom", "left"].into_iter().zip(w.borders) {
        sizes.raw_set(name, size)?;
    }
    ret(lua, sizes)
}

fn border_size(value: f64, pos: usize) -> Result<i32, String> {
    const MAX: i32 = 1_000_000;
    if !(-f64::from(MAX)..=f64::from(MAX)).contains(&value) {
        let value = if value.is_nan() {
            "nan".into()
        } else {
            value.to_string()
        };
        return Err(format!(
            "border size {value} (argument #{pos}) is out of range, it must be between -{MAX} and {MAX}"
        ));
    }
    Ok(value as i32)
}

fn set_border<const SIDE: usize>(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    match border_size(a.number(1, "new size")?, 1) {
        Ok(size) => w.borders[SIDE] = size,
        Err(message) => return warn(lua, message),
    }
    ret(lua, true)
}

fn set_border_sizes(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let names: &[&str] = match a.len() {
        0 => return ret(lua, true),
        1 => &["new size"],
        2 => &["new height", "new width"],
        3 => &["new top size", "new width", "new bottom size"],
        _ => &["new top size", "new right size", "new bottom size", "new left size"],
    };
    // A type error takes precedence over any range warning.
    let mut requested = [0.0; 4];
    for (index, name) in names.iter().enumerate() {
        requested[index] = a.number(index + 1, name)?;
    }
    let mut sizes = [0; 4];
    for index in 0..names.len() {
        match border_size(requested[index], index + 1) {
            Ok(size) => sizes[index] = size,
            Err(message) => return warn(lua, message),
        }
    }
    let [top, right, bottom, _] = sizes;
    w.borders = match names.len() {
        1 => [top; 4],
        2 => [top, right, top, right],
        3 => [top, right, bottom, right],
        _ => sizes,
    };
    ret(lua, true)
}

fn calc_font_size(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    // A mini console that wraps by itself asks for the average width. It needs
    // the exact one: rounded, long lines would stop short or run over the edge.
    if let (2, Some(Value::String(_)), Some(Value::Boolean(true))) = (a.len(), a.get(1), a.get(2)) {
        let name = window_name(a, 1)?;
        if let Some(advance) = w.measured_advance(&name) {
            let height = w.text_font_size(&name).map(|points| font_metrics(points).1);
            return ret(lua, (advance, height));
        }
    }
    // A trailing boolean requests average width. For the headless fixed
    // pitch estimate it equals the width of W. A trailing nil is accepted
    // after a window name but is an invalid font name after a number.
    let mut count = a.len();
    if matches!(a.get(count), Some(Value::Boolean(_)))
        || (count == 2 && matches!(a.get(1), Some(Value::String(_))) && a.is_none_or_nil(2))
    {
        count -= 1;
    }
    let points = if count == 2 {
        let size = a.int(1, "font size")?;
        a.string(2, "font name")?;
        size
    } else if count == 1 && a.to_number(1).is_some() {
        a.int(1, "font size")?
    } else {
        let name = if count == 0 { String::new() } else { window_name(a, 1)? };
        let Some(size) = w.text_font_size(&name) else {
            let kind = if w.labels.contains_key(&name) {
                "label"
            } else if let Some(widget) = w.widgets.items.get(&name) {
                widget.kind
            } else {
                return not_found(lua, &name);
            };
            return warn(
                lua,
                format!(r#"window "{name}" is of type "{kind}", which this function cannot use"#),
            );
        };
        size
    };
    ret(lua, font_metrics(points))
}

pub(crate) fn font_metrics(points: i32) -> (i32, i32) {
    // Approximate a 96 dpi monospace face with 0.6 em advance and 1.2 em
    // line height. Never return zero, since Geyser divides by these sizes.
    let em = f64::from(if points > 0 { points } else { 12 }) * 96.0 / 72.0;
    ((em * 0.6).round() as i32, (em * 1.2).round() as i32)
}

fn get_font(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    match w.console(&name) {
        Some(console) => ret(lua, console.font_family.as_str()),
        None if w.labels.contains_key(&name) => {
            let label = &w.labels[&name];
            ret(
                lua,
                label
                    .sheet_family
                    .as_ref()
                    .or(label.font_family.as_ref())
                    .map_or("sans-serif", String::as_str),
            )
        }
        None => not_found(lua, &name),
    }
}

fn get_font_size(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    match w.text_font_size(&name) {
        Some(size) => ret(lua, (size >= 0).then_some(size)),
        None if w.labels.contains_key(&name) => {
            let label = &w.labels[&name];
            ret(lua, label.sheet_size.or(label.font_size).unwrap_or(10))
        }
        None => not_found(lua, &name),
    }
}

pub(crate) fn set_font_size(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let (name, pos) = if a.is_empty() && a.func() == "setMiniConsoleFontSize" {
        (String::new(), 2)
    } else {
        leading_window_name(a, 1)?
    };
    let size = a.int(pos, "size")?;
    if size <= 0 {
        return warn(lua, "size cannot be 0 or negative");
    }
    if size > 1000 {
        return warn(lua, format!("size {size} is too large, it cannot be more than 1000"));
    }
    if let Some(console) = w.console_mut(&name) {
        if is_main(&name) || console.is_buffer {
            console.font_size = size;
        } else {
            let (family, previous) = script_font(w, &name).expect("sub-console");
            if previous != size {
                crate::geyser::set_console_font(w, &name, (family, size), true);
            }
        }
    } else if let Some(label) = w.labels.get_mut(&name) {
        label.font_size = Some(size);
    } else {
        return not_found(lua, &name);
    }
    ret(lua, true)
}

fn coordinates(lua: &Lua, pair: Option<(i32, i32)>) -> Ret {
    match pair {
        Some(pair) => ret(lua, pair),
        None => warn(lua, "the profile has no main window"),
    }
}

fn get_main_window_size(lua: &Lua, w: &mut Windows, _: &Args) -> Ret {
    coordinates(lua, w.main_window_size)
}

fn get_mouse_position(lua: &Lua, w: &mut Windows, _: &Args) -> Ret {
    if w.headless {
        return coordinates(lua, None);
    }
    w.mouse_requested = true;
    // A newly opened canvas has no motion events yet.
    coordinates(lua, w.mouse_position.or(w.main_window_size.map(|_| (0, 0))))
}

fn get_user_window_size(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    if let Some(&size) = w.user_window_sizes.get(&name) {
        // TWindowRegistry caches sizes only when queried. Ignore transient
        // widths during a dock change if Lua has seen a usable size before.
        if size.0 < 50 {
            return ret(lua, w.last_reported_sizes.get(&name).copied().unwrap_or(size));
        }
        w.last_reported_sizes.insert(name, size);
        return ret(lua, size);
    }
    if name.is_empty() || name.eq_ignore_ascii_case("main") {
        return coordinates(lua, w.main_window_size);
    }
    warn(lua, format!("user window name '{name}' not found"))
}

fn set_scrolling<const ENABLED: bool>(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    if is_main(&name) {
        return warn(lua, "scrolling cannot be enabled/disabled for the 'main' window");
    }
    let Some(console) = w.consoles.get_mut(&name) else {
        return not_found(lua, &name);
    };
    if console.is_buffer {
        return warn(
            lua,
            format!("scrolling cannot be enabled/disabled for buffer \"{name}\""),
        );
    }
    console.scrolling_enabled = ENABLED;
    if !ENABLED {
        console.scroll_to(None);
    }
    ret(lua, true)
}

fn scrolling_active(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    match w.console(&name) {
        Some(c) => ret(lua, is_main(&name) || c.scrolling_enabled),
        None => not_found(lua, &name),
    }
}

fn set_profile_style_sheet(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let sheet = a.string(1, "style sheet")?;
    // TMainConsole::setProfileStyleSheet gives each dock the profile's sheet.
    let profile = w.widgets.profile_name().to_owned();
    let mut docks = Vec::new();
    for (name, dock) in w.widgets.items.iter_mut().filter(|(_, item)| item.kind == "userwindow") {
        dock.style.clone_from(&sheet);
        // A selector can name one dock.
        if let Some(title) = crate::geyser::qss::dock_title(&sheet, &profile, name, dock.dock == "floating") {
            dock.title = title;
        }
        docks.push(name.clone());
    }
    for name in docks {
        crate::geyser::apply_sheet_font(w, &name);
    }
    w.main_text_sheet_font = crate::geyser::qss::window_font(&sheet, &w.widgets.console_chain("main", true));
    w.profile_style_sheet = sheet;
    crate::geyser::apply_mini_sheet_fonts(w);
    crate::geyser::restyle_contents(w, None);
    ret(lua, true)
}

fn reset_background_image(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let (name, pos) = match a.raw_string(1) {
        Some(name) => (name, 2),
        None => ("main".to_owned(), 1),
    };
    let full = a.len() >= pos && a.boolean(pos, "fullWindow")?;
    if full {
        if !is_main(&name) {
            return warn(lua, "the full window background can only be reset on the main console");
        }
        w.full_window_background = None;
    } else if is_main(&name) {
        w.main.background = None;
    } else if let Some(label) = w.labels.get_mut(&name) {
        // An image or movie is the label's content and takes the slot of its text.
        let content = std::mem::take(&mut label.pixmap) || label.movie.is_some();
        label.movie = None;
        label.image = None;
        // A tiled image lives in the style sheet; one inside a rule stays.
        if let Some(item) = w.widgets.items.get_mut(&name) {
            if content {
                item.text.clear();
                item.text_assigned = false;
            }
            let plain = crate::geyser::qss::without_background_image(&item.style);
            if plain != item.style {
                item.style = plain;
                crate::geyser::restyle_label(w, &name);
            }
        }
    } else if let Some(console) = w.consoles.get_mut(&name) {
        console.background = None;
    } else {
        return warn(lua, format!("console '{name}' not found"));
    }
    ret(lua, true)
}

fn image_available(lua: &Lua, host: Option<fn(&str) -> bool>, path: &str) -> bool {
    if let Some(check) = host {
        return check(path);
    }
    mounted_resource(lua, path).is_some() || std::path::Path::new(path).is_file()
}

/// The archive member mounted at `path`: its bytes, or the function reading them.
fn mounted_resource(lua: &Lua, path: &str) -> Option<Value> {
    // Mudlet takes backslashes in image paths on every system.
    let key = path.replace('\\', "/");
    lua.named_registry_value::<mlua::Table>(crate::profile::PACKAGE_RESOURCES)
        .and_then(|files| files.raw_get::<Value>(key))
        .ok()
        .filter(|v| matches!(v, Value::String(_) | Value::Function(_)))
}

/// Mudlet's test for an SVG: gzip, or `<` first after a byte order mark and
/// white space, within the first 64 bytes.
fn svg_candidate(lua: &Lua, path: &str) -> bool {
    use std::io::Read;
    let mut head = Vec::new();
    if let Some(resource) = mounted_resource(lua, path) {
        let bytes = match resource {
            Value::Function(read) => read.call::<Option<mlua::LuaString>>(()).ok().flatten(),
            Value::String(bytes) => Some(bytes),
            _ => None,
        };
        head.extend(
            bytes
                .iter()
                .flat_map(|b| b.as_bytes().iter().copied().take(64).collect::<Vec<_>>()),
        );
    } else if std::fs::File::open(path)
        .and_then(|f| f.take(64).read_to_end(&mut head))
        .is_err()
    {
        return false;
    }
    if head.starts_with(b"\x1f\x8b") {
        return true;
    }
    let (skip, utf16) = match head.as_slice() {
        [0xef, 0xbb, 0xbf, ..] => (3, false),
        [0xff, 0xfe, ..] | [0xfe, 0xff, ..] => (2, true),
        _ => (0, false),
    };
    head[skip..]
        .iter()
        .find(|&&b| !(utf16 && b == 0) && !matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c))
        == Some(&b'<')
}

fn set_background_image(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    // A real string in slot two selects the named-window overload.
    let (name, pos) = if matches!(a.get(2), Some(Value::String(_))) {
        (a.string(1, "console or label name")?, 2)
    } else {
        ("main".to_owned(), 1)
    };
    let path = a.string(pos, "image path")?;
    let mode = if a.len() > pos { a.int(pos + 1, "mode")? } else { 1 };
    let full = a.len() > pos + 1 && a.boolean(pos + 2, "fullWindow")?;
    if !(1..=5).contains(&mode) {
        return warn(
            lua,
            format!(
                "{mode} is not a valid mode! Valid modes are 1 'border', 2 'center', 3 'tile', 4 'style', 5 'cover'"
            ),
        );
    }
    if mode == 5 && !full {
        return warn(lua, "mode 'cover' is not supported for the main display - pass true as the 4th argument to apply it to the full window background instead");
    }
    if full && !is_main(&name) {
        return warn(lua, "the full window background can only be used with the main console");
    }
    let source = match mode {
        4 => path.clone(),
        _ if cfg!(windows) => path.replace('/', "\\"),
        _ => path.replace('\\', "/"),
    };
    let loadable = |s: &str| image_available(lua, w.image_loadable, s);
    if full {
        if mode == 5 && !loadable(&source) {
            return warn(lua, format!("could not use '{path}' as a full window background image"));
        }
        w.full_window_background = Some(Background { source, mode });
    } else if is_main(&name) {
        w.main.background = Some(Background { source, mode });
    } else if let Some(label) = w.labels.get_mut(&name) {
        if path.is_empty() {
            // TLabel takes an empty path to mean no image; the text goes with it.
            label.movie = None;
            label.image = None;
            label.pixmap = false;
            if let Some(item) = w.widgets.items.get_mut(&name) {
                item.text.clear();
                item.text_assigned = false;
            }
            return ret(lua, true);
        }
        if !loadable(&source) {
            return warn(
                lua,
                format!("console or label '{name}' not found, or '{path}' could not be loaded as an image"),
            );
        }
        let svg = svg_candidate(lua, &source);
        // A raster stops the movie; an SVG is drawn under it.
        if !svg {
            label.movie = None;
        }
        label.image_size = geometry::image_size(lua, &source);
        label.image = Some(source);
        label.pixmap = mode != 4 && !svg;
        label.image_revision = label.image_revision.wrapping_add(1);
        // A pixmap takes the place of the label's text; an SVG is drawn under it.
        if let Some(item) = w.widgets.items.get_mut(&name).filter(|_| mode != 4 && !svg) {
            item.text.clear();
            item.text_assigned = false;
        }
    } else if let Some(console) = w.consoles.get_mut(&name) {
        console.background = Some(Background { source, mode });
    } else {
        return warn(
            lua,
            format!("console or label '{name}' not found, or '{path}' could not be loaded as an image"),
        );
    }
    ret(lua, true)
}
