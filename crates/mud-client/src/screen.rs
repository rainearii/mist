//! Only publish display data and selected vitals, never the full Lua/GMCP state.
use crate::{bridge::Bridge, roomview, Session};
use mud_client::Transport;
use serde_json::{json, Value};

// Keep diagnostics in the session's Lua state, so switching profiles drops
// them. Bound the total as well as each entry since every frame includes it.
#[derive(Default)]
struct LuaErrors {
    entries: std::collections::VecDeque<String>,
    bytes: usize,
    serial: u64,
    origins: std::collections::VecDeque<Option<(u64, mud_lua::automation::RuleOrigin)>>,
}

impl LuaErrors {
    fn push(&mut self, error: &str, origin: Option<mud_lua::automation::RuleOrigin>) {
        self.serial += 1;
        self.origins.push_back(origin.map(|rule| (self.serial, rule)));
        let mut entry = error[..error.floor_char_boundary(2048)].to_owned();
        if error.len() > 2048 {
            entry.truncate(error.floor_char_boundary(2048 - "…".len()));
            entry.push('…');
        }
        self.bytes += entry.len();
        self.entries.push_back(entry);
        while self.entries.len() > 100 || self.bytes > 32 * 1024 {
            self.origins.pop_front();
            self.bytes -= self.entries.pop_front().unwrap().len();
        }
    }
}

/// Discards errors raised during a password prompt and hides those that look like credentials.
pub fn drain_lua_errors(session: &Session) {
    let mut state = session.profile.automation.borrow_mut();
    let origins = state.take_error_origins();
    if state.errors.is_empty() {
        return;
    }
    // A script error can contain the current input. Never keep diagnostics
    // generated during a password prompt, even for later display.
    if session.remote_echo {
        state.errors.clear();
        return;
    }
    if session.lua.app_data_ref::<LuaErrors>().is_none() {
        session.lua.set_app_data(LuaErrors::default());
    }
    let mut log = session.lua.app_data_mut::<LuaErrors>().unwrap();
    for (i, error) in state.errors.drain(..).enumerate() {
        let private = mud_client::auth::private_line(&error);
        let safe = if private {
            "Lua diagnostic hidden (possible credentials)"
        } else {
            &error
        };
        eprintln!("Lua: {}", safe.escape_default());
        log.push(safe, if private { None } else { origins.get(&i).copied() });
    }
}

fn lua_sources(session: &Session) -> Value {
    if !session.remote_echo {
        if let Some(log) = session.lua.app_data_ref::<LuaErrors>() {
            let state = session.profile.automation.borrow();
            return json!(log
                .origins
                .iter()
                .map(|entry| {
                    let (serial, origin) = (*entry)?;
                    let category = state.origin_category(origin)?;
                    Some((
                        serial,
                        if origin.condition.is_some() {
                            "condition"
                        } else {
                            category
                        },
                    ))
                })
                .collect::<Vec<_>>());
        }
    }
    json!([])
}

// Resolve against the exact rules used for the editor response. Old links
// can outlive their callback, especially after a save, reload or deletion.
pub type ErrorTarget = (u64, &'static str, usize, Option<usize>);

pub fn error_targets(session: &Session) -> Vec<ErrorTarget> {
    let Some(log) = session.lua.app_data_ref::<LuaErrors>() else {
        return vec![];
    };
    let state = session.profile.automation.borrow();
    log.origins
        .iter()
        .flatten()
        .filter_map(|&(serial, origin)| {
            let (category, index) = state.origin_position(origin)?;
            Some((serial, category, index, origin.condition))
        })
        .collect()
}

fn lua_errors(session: &Session) -> Value {
    if !session.remote_echo {
        if let Some(log) = session.lua.app_data_ref::<LuaErrors>() {
            return json!(&log.entries);
        }
    }
    json!([])
}

/// Script errors since the profile was loaded, including those no longer listed.
pub fn error_count(session: &Session) -> u64 {
    session.lua.app_data_ref::<LuaErrors>().map_or(0, |log| log.serial)
}

pub fn resize(
    session: &mut Session,
    cols: u16,
    rows: u16,
    width: u16,
    height: u16,
    device: mud_lua::console::Device,
) -> mlua::Result<()> {
    session.fit_window(cols, rows);
    let size = (width.into(), height.into());
    let mut windows = session.profile.windows.borrow_mut();
    let resized = windows.main_window_size != Some(size);
    let font_changed = windows.device().advance != device.advance;
    let changed = windows.update_viewport(size, device);
    drop(windows);
    crate::window::measured(session);
    crate::window::notify(&session.lua, &session.profile.automation, size, resized, changed)?;
    if font_changed {
        mud_lua::geyser::refit_docks(&session.lua, &session.profile.windows)?;
    }
    Ok(())
}

fn vitals(session: &Session) -> Value {
    let Ok(gmcp) = session.lua.globals().raw_get::<mlua::Table>("gmcp") else {
        return Value::Null;
    };
    // Tsunami publishes char.vitals. Keep each packet separate so missing
    // fields cannot pick up stale data from the other namespace.
    let read = |group: &str, name: &str| gmcp.raw_get::<mlua::Table>(group)?.raw_get::<mlua::Table>(name);
    let state = session.profile.automation.borrow();
    let table = match state.vitals_package.as_deref().and_then(|key| key.split_once('.')) {
        Some((group, key)) => read(group, key),
        // Scripts can populate the table before a packet arrives.
        None => read("Char", "Vitals").or_else(|_| read("char", "vitals")),
    };
    let Ok(table) = table else { return Value::Null };
    let mut values = serde_json::Map::new();
    for key in [
        "hp", "maxhp", "mp", "maxmp", "mana", "maxmana", "moves", "maxmoves", "mv", "maxmv", "sp", "maxsp",
    ] {
        let number = table.raw_get::<f64>(key).or_else(|error| match key {
            "maxhp" => table.raw_get("max_hp"),
            "maxsp" => table.raw_get("max_sp"),
            _ => Err(error),
        });
        if let Ok(number) = number {
            if number.is_finite() {
                values.insert(key.into(), json!(number));
            }
        }
    }
    values.into()
}

fn stored_count(c: &mud_core::Console) -> usize {
    let lines = &c.buffer.lines;
    lines.len() - usize::from(lines.back().is_some_and(|l| l.is_empty()))
}

/// Where a reader wants to go in the main console's stored output.
#[derive(Clone, Copy, Debug, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PageTo {
    /// The page that starts at the first stored row.
    Oldest,
    /// The page holding the rows above this one. It names the first row actually
    /// rendered, since a view can be frozen locally while new text arrives.
    Before(usize),
    /// The page holding the rows below the current one.
    Newer,
}

/// Turns the main console's page. No cursor changes. Neighbouring pages share
/// rows where the budgets allow, so a short remainder still fills the view and
/// the reader keeps their place.
pub fn page(session: &Session, revision: u64, to: PageTo) {
    const SHARED: usize = mud_client::snapshot::MAX_ROWS / 2;
    let end = mud_client::snapshot::main_end(session);
    let mut windows = session.profile.windows.borrow_mut();
    let c = &mut windows.main;
    if session.remote_echo || c.scroll_revision != revision || !c.scrolling_enabled {
        return;
    }
    let fits = |start| mud_client::snapshot::page_end(c, start).min(stored_count(c));
    let next = match to {
        PageTo::Oldest => fits(0),
        PageTo::Before(first) if first > 0 && first < end => fits(first.saturating_sub(SHARED)).max(first),
        PageTo::Newer if c.scroll_row.is_some() => {
            let shared = fits(end.saturating_sub(SHARED));
            let next = if shared > end { shared } else { fits(end) };
            if next <= end {
                return;
            }
            next
        }
        _ => return,
    };
    if next > 0 {
        c.scroll_to(Some(next - 1));
    }
}

/// Follows new output again in the main console or the named mini console, unless a script scrolled it meanwhile.
pub fn latest(session: &Session, revision: u64, name: Option<&str>) {
    let mut windows = session.profile.windows.borrow_mut();
    let console = match name {
        None => Some(&mut windows.main),
        Some(name) => windows.console_mut(name),
    };
    if let Some(c) = console.filter(|c| c.scroll_revision == revision && c.scroll_row.is_some()) {
        c.scroll_to(None);
    }
}

/// Sends a snapshot only if it differs from the last one.
pub fn publish(
    bridge: &Bridge,
    links: &mut crate::links::Links,
    session: &Session,
    walk: &crate::walking::Walk,
    search: &Value,
) {
    publish_with_startup(bridge, links, session, walk, search, None);
}

pub fn publish_with_startup(
    bridge: &Bridge,
    links: &mut crate::links::Links,
    session: &Session,
    walk: &crate::walking::Walk,
    search: &Value,
    startup_can_dial: Option<bool>,
) {
    crate::window::flush(session);
    crate::chat_panel::update(session);
    crate::discord::update(session);
    // Keep primary and secondary PNG IDs alive together, with one shared budget.
    let (chart, views) = {
        let mut frame = bridge.images.frame();
        (
            roomview::snapshot(session, &mut frame),
            roomview::secondary(session, &mut frame),
        )
    };
    let state = session.profile.automation.borrow();
    let transport = match state.transport {
        Transport::Telnet => "Telnet",
        Transport::Tls => "TLS",
        Transport::SshShell => "SSH shell",
        Transport::SshSubsystem => "SSH subsystem",
    };
    let (lines, tail, widgets) = links.snapshot_with_tail(session);
    let windows = session.profile.windows.borrow();
    *bridge.movies.lock().unwrap() = windows
        .labels
        .values()
        .filter_map(|l| l.movie.as_ref())
        .map(|m| (m.id, m.pixels.clone()))
        .collect();
    *bridge.audio.lock().unwrap() = state.media.active();
    let mut snapshot = json!({
        "transcript":windows.log.snapshot(),
        "recording":session.lua.app_data_ref::<crate::capture::View>().as_deref(),
        "replay":session.lua.app_data_ref::<crate::replay::View>().as_deref(),
        "display":crate::display::snapshot(session),
        "highlights":crate::highlights::snapshot(session),
        "protocols":crate::protocols::snapshot(session),
        "profileGeneration":bridge.generation,
        "scrollRevision":windows.main.scroll_revision,
        "pinned":windows.main.scroll_row.is_some(),
        "scrollEnd":mud_client::snapshot::main_end(session),
        "scrollTotal":stored_count(&windows.main),
        "scrollBar":windows.main.scroll_bar,
        "views":views,
        "profile":session.profile.map.borrow().profile_name,
        "historyRevision":crate::preferences::revision(session),
        "savedCommands":crate::preferences::snapshot(session),
        "host":state.server.0,"port":state.server.1,"connected":state.connected,
        "transport":transport,"gmcp":state.gmcp_enabled,"secret":session.remote_echo,
        "attention":crate::attention::snapshot(session),
        "discordInvite":crate::discord::invite(session),
        "sharing":crate::sharing::snapshot(session),
        "gameLink":crate::destinations::snapshot(session),
        "trackMouse":windows.mouse_requested,
        "mouseActions":windows.mouse_actions.values().map(|m|(m.id,&m.display,&m.tooltip)).collect::<Vec<_>>(),
        "announcements":&windows.announcements,
        "speech": &state.speech,
        "media":state.media.tracks.values().collect::<Vec<_>>(),
        "buttons":state.button_views(),
        "actions": state.commands.items.values().collect::<Vec<_>>(),
        "keys": if state.connected && !session.remote_echo { state.key_bindings() } else { Vec::new() },
        "lines":lines,
        "widgets":widgets,
        "walk":walk.snapshot(),
        "search":search,
        "vitals":vitals(session),"map":chart,
        "packages":session.profile.packages.borrow().installed.len(),
    });
    snapshot["irc"] = json!(crate::script_io::irc::allowed(&session.lua));
    snapshot["builtInMap"] = json!(session.profile.config.borrow().switch("mistBuiltInMap"));
    snapshot["packageOffer"] = crate::offers::snapshot(session);
    snapshot["mapOffer"] = crate::offers::maps::snapshot(session);
    snapshot["discordNote"] = json!(crate::discord::note_for_page(session));
    snapshot["mapDownload"] = json!(crate::offers::maps::available(session));
    // Set here because the literal above is at the macro's recursion limit.
    if let Some(tail) = tail {
        snapshot["tail"] = json!(tail);
    }
    if state.connected && snapshot["display"]["interface"]["announcements"] == true {
        if let Some(text) = mud_client::snapshot::open_line(session) {
            snapshot["openLine"] = json!(text);
        }
    }
    if let Some(place) = crate::reader::place(session) {
        snapshot["place"] = place;
    }
    snapshot["viewAreas"] = json!(roomview::view_areas(session));
    snapshot["ownWindows"] = json!(windows.own_windows());
    snapshot["windowSize"] = json!(windows.main_window_size);
    if let Some(can_dial) = startup_can_dial {
        snapshot["startupIdle"] = json!({"canDial":can_dial});
    }
    snapshot["retry"] = json!(session.lua.app_data_ref::<crate::attempts::Retry>().as_deref());
    snapshot["historyLimit"] = json!(crate::preferences::limit(session));
    snapshot["palette"] = json!((!session.remote_echo && state.connected).then(|| crate::palette::snapshot(session)));
    snapshot["roomSources"] =
        json!((!session.remote_echo && state.connected).then(|| crate::room_sources::snapshot(session)));
    snapshot["roomData"] = json!((!session.remote_echo && state.connected).then_some(&session.room_data));
    snapshot["overlay"] =
        json!((!session.remote_echo).then(|| crate::overlay::snapshot(&session.profile.map.borrow())));
    let alert = snapshot["display"]["interface"]["alerts"] != false && !snapshot["attention"]["alert"].is_null();
    crate::window::tab_status(session, state.connected, alert);
    snapshot["roomConfirmed"] = json!(session.profile.map.borrow().player_room_confirmed);
    snapshot["health"] = crate::health::snapshot(session);
    snapshot["timing"] = json!([state.wire.latency, session.processing_seconds, session.prompt_marker]);
    snapshot["automationPaused"] = json!(state.paused || state.safe);
    snapshot["safeStart"] = json!(state.safe);
    snapshot["switchedOff"] = json!(state.held_items().iter().map(crate::stuck::json).collect::<Vec<_>>());
    snapshot["luaErrors"] = lua_errors(session);
    snapshot["luaSources"] = lua_sources(session);
    snapshot["texts"] = crate::texts::snapshot(session);
    snapshot["files"] = session.game_texts.borrow().files();
    snapshot["encoding"] = json!(state.wire.encoding);
    snapshot["encodings"] = json!(mud_core::encoding::SERVER_ENCODINGS);
    let snapshot = snapshot.to_string();
    bridge.state.send_if_modified(|previous| {
        if *previous == snapshot {
            return false;
        }
        *previous = snapshot;
        true
    });
}

// Validate against the live model, since the widget or a scroll-box ancestor
// may have changed between a browser snapshot and the input reaching Rust.
pub(crate) fn target(session: &Session, name: &str, kind: &str) -> Option<(i32, i32)> {
    if session.remote_echo {
        return None;
    }
    let model = session.profile.windows.borrow();
    let items = &model.widgets.items;
    let widget = items.get(name).filter(|w| {
        (w.kind == kind
            || (w.kind == "userwindow" && kind == "miniconsole")
            || (matches!(w.kind, "userwindow" | "miniconsole") && kind == "commandline" && w.command_line))
            && w.visible
            && w.size.0 > 0
            && w.size.1 > 0
    })?;
    let mut parent = widget.parent.as_str();
    for _ in 0..=24 {
        if parent.is_empty() || parent == "main" {
            return Some(widget.size);
        }
        parent = items
            .get(parent)
            .filter(|w| w.visible && matches!(w.kind, "scrollbox" | "userwindow") && w.size.0 > 0 && w.size.1 > 0)?
            .parent
            .as_str();
    }
    None
}

// Browser drafts stay in the browser. Forget only the script-provided
// prefill, without publishing an edit that could erase the next command.
pub fn submitted(session: &Session, name: &str) {
    if let Some(line) = session.profile.windows.borrow_mut().widgets.command_lines.get_mut(name) {
        line.text.clear();
        line.selected = false;
    }
}

pub fn mouse_menu(
    session: &Session,
    name: &str,
    id: u64,
    selection: Option<[(usize, usize, u64); 2]>,
) -> mlua::Result<()> {
    if session.remote_echo
        || !session.profile.automation.borrow().connected
        || (name != "main" && target(session, name, "miniconsole").is_none())
    {
        return Ok(());
    }
    let model = session.profile.windows.borrow();
    // A label may be called "main"; its clickthrough says nothing about the console.
    if name != "main" && model.widgets.items.get(name).is_some_and(|w| w.clickthrough) {
        return Ok(());
    }
    let Some((key, item)) = model.mouse_actions.iter().find(|(_, m)| m.id == id) else {
        return Ok(());
    };
    let Some(console) = model.console(name) else {
        return Ok(());
    };
    let event = item.event.clone();
    let mut coords = [None; 4];
    if let Some([a, b]) = selection {
        let valid = |(x, y, marker)| {
            console
                .buffer
                .lines
                .get(y)
                .is_some_and(|line: &mud_core::buffer::Line| line.trigger_row == marker && x < line.len())
        };
        if (a.1, a.0) > (b.1, b.0) || !valid(a) || !valid(b) {
            return Ok(());
        }
        coords = [Some(a.0), Some(a.1), Some(b.0), Some(b.1)];
    }
    use mlua::IntoLuaMulti;
    let args = (key.as_str(), name, coords[0], coords[1], coords[2], coords[3]).into_lua_multi(&session.lua)?;
    drop(model);
    mud_lua::automation::raise_event(&session.lua, &session.profile.automation, &event, &args);
    Ok(())
}

pub fn submit_widget(session: &mut Session, name: &str, text: &str) -> mlua::Result<()> {
    if target(session, name, "commandline").is_none() {
        return Ok(());
    }
    crate::preferences::named::record(session, name, text);
    submitted(session, name);
    if !mud_lua::geyser::dispatch_command_line(&session.profile.windows, name, text)? {
        session.input(text)?;
    }
    Ok(())
}

// A drag begins with a hit on the live label. Ordinary pointer messages
// cannot borrow a drag's permission to report out-of-bounds coordinates.
pub struct Drag {
    name: String,
    id: u32,
    button: u8,
}

// MouseEvent.button orders middle before right. MouseEvent.buttons
// assigns bit 1 to right and bit 2 to middle.
fn button_mask(button: u8) -> u8 {
    match button {
        0 => 1,
        1 => 4,
        2 => 2,
        _ => 0,
    }
}

/// Ends a drag whose label is gone, hidden or click-through.
pub fn validate_drag(session: &Session, drag: &mut Option<Drag>) {
    if let Some(active) = drag {
        if target(session, &active.name, "label").is_none()
            || session.profile.windows.borrow().widgets.items[&active.name].clickthrough
        {
            *drag = None;
        }
    }
}

/// Reported only if a script asked, and never during hidden input.
pub fn mouse_position(session: &Session, x: u16, y: u16) {
    let mut w = session.profile.windows.borrow_mut();
    if w.mouse_requested && !session.remote_echo {
        w.mouse_position = Some((x.into(), y.into()));
    }
}

pub fn pointer(
    session: &Session,
    drag: &mut Option<Drag>,
    name: &str,
    x: i32,
    y: i32,
    input: crate::bridge::Pointer,
) -> mlua::Result<()> {
    use crate::bridge::PointerKind;
    validate_drag(session, drag);
    let Some((width, height)) = target(session, name, "label") else {
        return Ok(());
    };
    if input.drag != 0 && matches!(input.kind, PointerKind::Move | PointerKind::Release) {
        let Some(active) = drag.as_ref().filter(|d| d.name == name && d.id == input.drag) else {
            return Ok(());
        };
        let mask = button_mask(active.button);
        if input.kind == PointerKind::Release {
            if input.button != active.button || input.buttons & mask != 0 {
                return Ok(());
            }
            *drag = None;
        } else if input.buttons & mask == 0 {
            *drag = None;
            return Ok(());
        }
    } else {
        if !(0..width).contains(&x) || !(0..height).contains(&y) {
            return Ok(());
        }
        if matches!(input.kind, PointerKind::Press | PointerKind::Double) {
            *drag = None;
            if input.drag != 0 {
                let model = session.profile.windows.borrow();
                let label = &model.widgets.items[name];
                if label.clickthrough
                    || !(label.has_callback("setLabelMoveCallback") || label.has_callback("setLabelReleaseCallback"))
                {
                    return Ok(());
                }
                let mask = button_mask(input.button);
                if input.buttons & mask == 0 {
                    return Ok(());
                }
                *drag = Some(Drag {
                    name: name.to_owned(),
                    id: input.drag,
                    button: input.button,
                });
            }
        }
    }
    // Callbacks read getMousePosition; the motion reports trail this event.
    if input.at.is_some() {
        session.profile.windows.borrow_mut().mouse_position = input.at;
    }
    let event = session.lua.create_table()?;
    event.set("x", x)?;
    event.set("y", y)?;
    event.set("globalX", input.gx)?;
    event.set("globalY", input.gy)?;
    if input.kind.activates() || input.kind == PointerKind::Move {
        let button = match (input.kind, input.button) {
            (PointerKind::Move, _) => "NoButton",
            (_, 0) => "LeftButton",
            (_, 1) => "MidButton",
            (_, 2) => "RightButton",
            _ => return Ok(()),
        };
        event.set("button", button)?;
    }
    if input.kind != PointerKind::Enter {
        let held = ["LeftButton", "RightButton", "MidButton"]
            .into_iter()
            .enumerate()
            .filter_map(|(bit, name)| (input.buttons & (1 << bit) != 0).then_some(name));
        event.set("buttons", session.lua.create_sequence_from(held)?)?;
    }
    if input.kind == PointerKind::Wheel {
        event.set("angleDeltaX", input.dx)?;
        event.set("angleDeltaY", input.dy)?;
    }
    mud_lua::geyser::dispatch_label(&session.profile.windows, name, input.kind.setter(), event)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn condition_error_targets_address_the_exact_pattern() {
        let mut s = Session::new("test", ".".as_ref()).unwrap();
        s.connect("localhost", 23);
        mud_lua::automation::replace_named(
            &s.lua,
            &s.profile.automation,
            br#"{"version":1,"aliases":[],"timers":[],"triggers":[
              {"name":"Watch","source":"","enabled":true,
               "data":[{"exact":"miss"},{"lua_condition":"error('bad predicate')"}]}
            ]}"#,
            || Ok(()),
        )
        .unwrap();
        s.receive(b"line\r\n").unwrap();
        drain_lua_errors(&s);
        assert_eq!(lua_sources(&s), json!([[1, "condition"]]));
        assert_eq!(error_targets(&s), vec![(1, "triggers", 0, Some(1))]);
    }

    #[test]
    fn error_targets_use_saved_ids_not_names_or_lua_messages() {
        let mut s = Session::new("test", ".".as_ref()).unwrap();
        s.connect("localhost", 23);
        s.lua
            .load(
                r#"
            permAlias("Travel","","^one$","return")
            tempAlias("^fake$",function() error("alias 1: fake") end)
            permAlias("Travel","","^two$","error('alias 1: wrong name')")
        "#,
            )
            .exec()
            .unwrap();
        s.input("fake").unwrap();
        s.input("two").unwrap();
        drain_lua_errors(&s);
        assert_eq!(lua_sources(&s), json!([null, [2, "aliases"]]));
        assert_eq!(error_targets(&s), vec![(2, "aliases", 1, None)]);
        s.input("two").unwrap();
        s.mark_remote_echo(true);
        drain_lua_errors(&s);
        assert_eq!(lua_sources(&s), json!([]));
        s.mark_remote_echo(false);
        s.profile
            .automation
            .borrow_mut()
            .errors
            .push("alias 3: unrelated".into());
        drain_lua_errors(&s);
        assert_eq!(lua_sources(&s), json!([null, [2, "aliases"], null]));
        mud_lua::automation::replace_named(
            &s.lua,
            &s.profile.automation,
            br#"{"version":1,"aliases":[],"timers":[],"triggers":[]}"#,
            || Ok(()),
        )
        .unwrap();
        assert!(error_targets(&s).is_empty());
        assert_eq!(lua_sources(&s), json!([null, null, null]));
    }

    #[test]
    fn lua_error_log_is_bounded_and_drops_password_diagnostics() {
        let mut session = Session::new("demo", ".".as_ref()).unwrap();
        let automation = session.profile.automation.clone();
        automation.borrow_mut().errors.extend((0..101).map(|i| i.to_string()));
        drain_lua_errors(&session);
        assert_eq!(lua_errors(&session).as_array().unwrap().len(), 100);
        assert_eq!(lua_errors(&session)[0], "1");
        session.mark_remote_echo(true);
        automation.borrow_mut().errors.push("password".into());
        drain_lua_errors(&session);
        assert_eq!(lua_errors(&session), json!([]));
        session.mark_remote_echo(false);
        assert!(automation.borrow().errors.is_empty());
        assert_eq!(lua_errors(&session)[99], "100");

        let mut log = LuaErrors::default();
        for _ in 0..100 {
            log.push(&"猫".repeat(1024), None);
        }
        assert_eq!(log.entries.len(), 16);
        assert!(log.entries.iter().all(|s| s.ends_with('…') && s.len() <= 2048));
    }

    #[test]
    fn tsunami_vitals_normalize_maxima_and_filter_unrelated_fields() {
        let session = Session::new("demo", ".".as_ref()).unwrap();
        session
            .lua
            .load("gmcp = {char={vitals={hp=286,max_hp=350,sp=85,max_sp=120,private=77,mp=0/0}}}")
            .exec()
            .unwrap();
        assert_eq!(
            vitals(&session),
            json!({"hp":286.0,"maxhp":350.0,"sp":85.0,"maxsp":120.0})
        );
    }

    #[test]
    fn pages_are_guarded_by_revision_and_keep_dense_lines_in_order() {
        let mut session = Session::new("pages", ".".as_ref()).unwrap();
        session.profile.windows.borrow_mut().main.buffer.wrap_at = mud_core::buffer::NO_WRAP;
        session.connect("localhost", 4000);
        let bytes = format!("first\n{}\n{}\nlast\n", "A".repeat(35000), "B".repeat(35000));
        session.receive(bytes.as_bytes()).unwrap();
        let revision = session.profile.windows.borrow().main.scroll_revision;
        let end = |session: &Session| mud_client::snapshot::main_end(session);
        // Both long lines don't fit one page, so this ends before the second.
        page(&session, revision, PageTo::Before(2));
        assert_eq!(end(&session), 2);
        page(&session, revision, PageTo::Newer);
        assert_eq!(end(&session), 2);
        session.mark_remote_echo(true);
        page(&session, revision + 1, PageTo::Newer);
        assert_eq!(end(&session), 2);
        session.mark_remote_echo(false);
        page(&session, revision + 1, PageTo::Newer);
        assert_eq!(end(&session), 4);
        page(&session, revision + 2, PageTo::Newer);
        assert_eq!(session.profile.windows.borrow().main.scroll_revision, revision + 2);
        page(&session, revision + 2, PageTo::Oldest);
        assert_eq!(end(&session), 2);
    }

    #[test]
    fn the_newest_rows_return_only_in_the_console_that_was_asked_for() {
        let session = Session::new("latest", ".".as_ref()).unwrap();
        let script = r#"
            for _, name in ipairs{"one", "two"} do
                createMiniConsole(name, 0, 0, 100, 100)
                for i = 1, 9 do echo(name, i .. "\n") end
                scrollTo(name, 2)
            end
        "#;
        session.lua.load(script).exec().unwrap();
        let at = |name: &str| {
            let mut windows = session.profile.windows.borrow_mut();
            let c = windows.console_mut(name).unwrap();
            (c.scroll_row.is_some(), c.scroll_revision)
        };
        let revision = at("one").1;
        latest(&session, revision + 1, Some("one"));
        latest(&session, revision, Some("none"));
        latest(&session, 0, None);
        assert!(at("one").0 && at("two").0);
        latest(&session, revision, Some("one"));
        assert!(!at("one").0 && at("two").0);
    }

    #[test]
    fn turning_pages_never_leaves_a_short_band() {
        let mut session = Session::new("pages", ".".as_ref()).unwrap();
        session.connect("localhost", 4000);
        let text: String = (0..1000).map(|i| format!("Row {i}\n")).collect();
        session.receive(text.as_bytes()).unwrap();
        let view = || {
            let rows = mud_client::snapshot::lines(&session).len();
            let end = mud_client::snapshot::main_end(&session);
            (end - rows, end)
        };
        let turn = |to| {
            let revision = session.profile.windows.borrow().main.scroll_revision;
            page(&session, revision, to);
            view()
        };
        let total = view().1;
        // Thirty rows remain above. They come with the rows that follow.
        assert_eq!(turn(PageTo::Before(30)), (0, 200));
        assert_eq!(turn(PageTo::Newer), (100, 300));
        assert_eq!(turn(PageTo::Before(250)), (150, 350));
        assert_eq!(turn(PageTo::Oldest), (0, 200));
        for _ in 0..9 {
            turn(PageTo::Newer);
        }
        assert_eq!(view(), (total - 200, total));
    }

    #[test]
    fn latest_vitals_spelling_drives_display_without_changing_lua_events() {
        let mut session = Session::new("demo", ".".as_ref()).unwrap();
        session.connect("localhost", 4000);
        session
            .lua
            .load(
                r#"
            hits = 0
            registerAnonymousEventHandler("gmcp.cHaR.VITALS", function()
                hits = hits + 1
                assert(gmcp.cHaR.VITALS.hp == 7)
            end)
        "#,
            )
            .exec()
            .unwrap();
        session
            .receive(b"\xff\xfb\xc9\xff\xfa\xc9Char.Vitals {\"hp\":8,\"sp\":2}\xff\xf0")
            .unwrap();
        session.receive(b"\xff\xfa\xc9cHaR.VITALS {\"hp\":7}\xff\xf0").unwrap();
        session.receive(b"\xff\xfa\xc9char.vitals {bad}\xff\xf0").unwrap();
        assert_eq!(vitals(&session), json!({"hp":7.0}));
        session
            .lua
            .load("assert(hits == 1 and gmcp.Char.Vitals.hp == 8 and gmcp.char == nil)")
            .exec()
            .unwrap();
        session.receive(b"\xff\xfc\xc9").unwrap();
        assert!(vitals(&session).is_null());
        assert!(session.profile.automation.borrow().vitals_package.is_none());
    }

    #[test]
    fn a_clickthrough_label_named_main_leaves_the_console_menu() {
        let mut s = Session::new("demo", ".".as_ref()).unwrap();
        s.connect("localhost", 4000);
        s.lua
            .load(
                r#"
            assert(addMouseEvent("action","inspect"))
            count=0
            registerAnonymousEventHandler("inspect",function() count=count+1 end)
            assert(createLabel("main",0,0,10,10,1))
            assert(enableClickthrough("main"))
        "#,
            )
            .exec()
            .unwrap();
        let id = s.profile.windows.borrow().mouse_actions["action"].id;
        mouse_menu(&s, "main", id, None).unwrap();
        s.lua.load("assert(count==1)").exec().unwrap();
    }

    #[test]
    fn console_actions_reject_stale_or_hidden_requests() {
        let mut s = Session::new("demo", ".".as_ref()).unwrap();
        s.connect("localhost", 4000);
        s.lua
            .load(
                r#"
            assert(addMouseEvent("action","inspect"))
            count=0
            registerAnonymousEventHandler("inspect",function(_,key,name,...)
                assert(key=="action" and name=="main" and select('#',...)==4)
                assert(select(1,...)==nil)
                count=count+1
                removeMouseEvent(key)
            end)
        "#,
            )
            .exec()
            .unwrap();
        let id = s.profile.windows.borrow().mouse_actions["action"].id;
        mouse_menu(&s, "main", id, Some([(0, 999, 0); 2])).unwrap();
        s.mark_remote_echo(true);
        mouse_menu(&s, "main", id, None).unwrap();
        s.mark_remote_echo(false);
        s.lua
            .load("assert(count==0 and removeMouseEvent('action') and addMouseEvent('action','inspect'))")
            .exec()
            .unwrap();
        mouse_menu(&s, "main", id, None).unwrap();
        s.lua.load("assert(count==0)").exec().unwrap();
        let id = s.profile.windows.borrow().mouse_actions["action"].id;
        mouse_menu(&s, "main", id, None).unwrap();
        s.lua
            .load("assert(count==1 and not next(getMouseEvents()))")
            .exec()
            .unwrap();
    }

    fn naws(cols: u8) -> Vec<u8> {
        vec![0xff, 0xfa, 0x1f, 0, cols, 0, 24, 0xff, 0xf0]
    }

    #[test]
    fn lines_wrap_at_the_window_and_the_game_is_told_the_same_width() {
        let mut s = Session::new("wrap", ".".as_ref()).unwrap();
        s.connect("localhost", 4000);
        s.receive(b"\xff\xfd\x1f").unwrap();
        s.take_output();
        let fit = |s: &mut Session, cols: u16| resize(s, cols, 24, 1600, 900, Default::default()).unwrap();
        fit(&mut s, 175);
        assert_eq!(s.take_output(), naws(175));
        let rule = "-".repeat(175);
        s.receive(format!("{rule}\n{rule}+\nend\n").as_bytes()).unwrap();
        let rows = |s: &Session| {
            let windows = s.profile.windows.borrow();
            let lines = windows.main.buffer.lines.iter();
            lines
                .map(|l| l.text_string())
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
        };
        assert_eq!(rows(&s), [&rule, &rule, "+", "end"]);
        // Packages size side panels by this, so the window's width stays out of it.
        s.lua
            .load("assert(getWindowWrap()==175 and getMainConsoleWidth()==calcFontSize(getFontSize())*101)")
            .exec()
            .unwrap();
        // Timestamps take room from the text.
        s.profile.windows.borrow_mut().main.show_timestamps = true;
        assert_eq!(s.take_output(), naws(162));
        s.profile.windows.borrow_mut().main.show_timestamps = false;
        assert_eq!(s.take_output(), naws(175));
        assert!(s.take_output().is_empty());
        // A script's own wrap wins until the window is narrower.
        s.lua.load("setWindowWrap(120)").exec().unwrap();
        assert_eq!(s.take_output(), naws(120));
        fit(&mut s, 150);
        assert!(s.take_output().is_empty());
        assert_eq!(s.profile.windows.borrow().main.buffer.wrap_at, 120);
        fit(&mut s, 90);
        assert_eq!(s.take_output(), naws(90));
    }

    #[test]
    fn a_reloaded_profile_keeps_fitting_the_window() {
        let mut old = Session::new("wrap", ".".as_ref()).unwrap();
        old.connect("localhost", 4000);
        resize(&mut old, 175, 24, 1600, 900, Default::default()).unwrap();
        let mut new = Session::new("wrap", ".".as_ref()).unwrap();
        new.resume_connection(&mut old);
        new.take_output();
        assert_eq!(new.profile.windows.borrow().main.buffer.wrap_at, 175);
    }

    #[test]
    fn resize_announces_only_class_or_device_changes_after_dimensions() {
        let mut s = Session::new("demo", ".".as_ref()).unwrap();
        s.profile.windows.borrow_mut().main_window_size = Some((599, 479));
        s.lua
            .load(
                r#"
            events={}
            registerAnonymousEventHandler("sysWindowResizeEvent",function(_,w,h)
                local i=getMainWindowInfo()
                assert(i.width==w and i.height==h)
                table.insert(events,"resize")
            end)
            registerAnonymousEventHandler("sysMainWindowClassChanged",function()
                local i=getMainWindowInfo()
                table.insert(events,i.widthClass..i.heightClass..i.orientation..i.pointer)
            end)
        "#,
            )
            .exec()
            .unwrap();
        for (w, h) in [(598, 479), (600, 480), (839, 500), (840, 900), (900, 900)] {
            resize(&mut s, 80, 24, w, h, Default::default()).unwrap();
        }
        let device = mud_lua::console::Device {
            coarse: true,
            hover: false,
            ratio: 2.0,
            ..Default::default()
        };
        resize(&mut s, 80, 24, 900, 900, device).unwrap();
        s.lua.load(r#"
            assert(table.concat(events,",")=="resize,resize,mediummediumlandscapefine,resize,resize,expandedexpandedportraitfine,resize,resize,expandedexpandedportraitcoarse")
            assert(not getMainWindowInfo().hover and getMainWindowInfo().devicePixelRatio==2)
        "#).exec().unwrap();
    }

    #[test]
    fn chat_wraps_at_the_width_the_page_measured() {
        let mut s = Session::new("demo", ".".as_ref()).unwrap();
        s.lua
            .load(
                r#"
            events=0
            classes=0
            registerAnonymousEventHandler("sysMainWindowClassChanged",function() classes=classes+1 end)
            registerAnonymousEventHandler("sysUserWindowResizeEvent",function() events=events+1 end)
            dock=Geyser.UserWindow:new({name="Dock",docked=true,x=0,y=0,width=502,height=300})
            text=Geyser.MiniConsole:new({name="Text",x=0,y=0,width=500,height=200,autoWrap=true,scrollBar=true,fontSize=11},dock)
            own=Geyser.MiniConsole:new({name="Own",x=0,y=0,width=500,height=200,autoWrap=true,scrollBar=true,fontSize=11})
        "#,
            )
            .exec()
            .unwrap();
        let wrap = |s: &Session, name: &str| {
            s.lua
                .load(format!("return getWindowWrap('{name}')"))
                .eval::<i32>()
                .unwrap()
        };
        let events = |s: &Session| s.lua.globals().get::<i32>("events").unwrap();
        resize(&mut s, 80, 24, 900, 600, Default::default()).unwrap();
        s.profile
            .windows
            .borrow_mut()
            .consoles
            .get_mut("Own")
            .unwrap()
            .font_family = "Consolas".into();
        // Nothing measured: 9 pixels are assumed.
        assert_eq!((wrap(&s, "Text"), wrap(&s, "Own")), (53, 53));
        let mut device = mud_lua::console::Device::default();
        for (width, columns) in [(8.066_f32, 60), (8.4, 57), (9.5, 51)] {
            device.advance[10] = width;
            let before = events(&s);
            resize(&mut s, 80, 24, 900, 600, device).unwrap();
            assert_eq!(wrap(&s, "Text"), columns, "{width}");
            // A font that a script chose was not measured.
            assert_eq!(wrap(&s, "Own"), 53);
            assert_eq!(events(&s), before + 1);
            resize(&mut s, 80, 24, 900, 600, device).unwrap();
            assert_eq!(events(&s), before + 1, "nothing changed");
        }
        s.lua
            .load("assert(classes==1,classes) local w=calcFontSize('Text') assert(w==9 and calcFontSize(11)==9)")
            .exec()
            .unwrap();
    }

    #[test]
    fn character_widths_must_be_possible() {
        let mut device = mud_lua::console::Device::default();
        assert!(device.valid());
        for (width, good) in [
            (8.066_f32, true),
            (3.0, false),
            (40.0, false),
            (-8.0, false),
            (f32::NAN, false),
        ] {
            device.advance[10] = width;
            assert_eq!(device.valid(), good, "{width}");
        }
        // Pages from before 0.6.4 do not send any.
        let old: mud_lua::console::Device = serde_json::from_str(r#"{"coarse":true,"hover":false,"ratio":2}"#).unwrap();
        assert!(old.valid() && old.advance[10] == 0.0);
    }

    #[test]
    fn conventional_vitals_take_precedence_without_merging_packets() {
        let session = Session::new("demo", ".".as_ref()).unwrap();
        session
            .lua
            .load("gmcp = {Char={Vitals={hp=8,maxhp=10,max_hp=20}},char={vitals={sp=9}}}")
            .exec()
            .unwrap();
        assert_eq!(vitals(&session), json!({"hp":8.0,"maxhp":10.0}));
    }

    #[test]
    fn drag_requires_a_live_press_and_ends_on_release_or_hide() {
        use crate::bridge::{Pointer, PointerKind};
        let mut session = Session::new("demo", ".".as_ref()).unwrap();
        session.profile.windows.borrow_mut().main_window_size = Some((800, 600));
        session.connect("localhost", 4000);
        session
            .lua
            .load(
                r#"
            handle = Geyser.Label:new{name="handle",x=20,y=0,width=70,height=18}
            handle:setMoveCallback(function(e) send("move "..e.x..","..e.y,false) end)
            handle:setReleaseCallback(function(e) send("release "..e.x..","..e.y,false) end)
        "#,
            )
            .exec()
            .unwrap();
        let mut drag = None;
        let press = || Pointer {
            drag: 42,
            ..Pointer::default()
        };
        let motion = || Pointer {
            kind: PointerKind::Move,
            ..press()
        };
        let release = || Pointer {
            kind: PointerKind::Release,
            buttons: 0,
            ..press()
        };
        pointer(&session, &mut drag, "handle", -5, 44, motion()).unwrap();
        pointer(&session, &mut drag, "handle", 70, 0, press()).unwrap();
        assert!(drag.is_none());
        pointer(&session, &mut drag, "handle", 2, 3, press()).unwrap();
        pointer(&session, &mut drag, "handle", -5, 44, Pointer { drag: 9, ..motion() }).unwrap();
        pointer(
            &session,
            &mut drag,
            "handle",
            -5,
            44,
            Pointer { button: 2, ..release() },
        )
        .unwrap();
        pointer(&session, &mut drag, "handle", -5, 44, motion()).unwrap();
        pointer(&session, &mut drag, "handle", -8, 42, release()).unwrap();
        pointer(&session, &mut drag, "handle", -8, 42, release()).unwrap();
        assert!(drag.is_none());
        assert_eq!(session.take_output(), b"move -5,44\r\nrelease -8,42\r\n");
        pointer(&session, &mut drag, "handle", 2, 3, press()).unwrap();
        session.lua.load("handle:hide()").exec().unwrap();
        validate_drag(&session, &mut drag);
        session.lua.load("handle:show()").exec().unwrap();
        pointer(&session, &mut drag, "handle", 5, 5, release()).unwrap();
        pointer(&session, &mut drag, "handle", 2, 3, press()).unwrap();
        session.mark_remote_echo(true);
        validate_drag(&session, &mut drag);
        assert!(drag.is_none());
        assert!(session.take_output().is_empty());
    }

    #[test]
    fn mouse_tracking_requires_a_query_and_pauses_for_hidden_input() {
        let mut session = Session::new("demo", ".".as_ref()).unwrap();
        session.profile.windows.borrow_mut().main_window_size = Some((800, 600));
        mouse_position(&session, 10, 5);
        let position = |s: &Session| s.lua.load("return getMousePosition()").eval::<(i32, i32)>().unwrap();
        assert_eq!(position(&session), (0, 0));
        mouse_position(&session, 90, 125);
        assert_eq!(position(&session), (90, 125));
        session.mark_remote_echo(true);
        mouse_position(&session, 5, 10);
        assert_eq!(position(&session), (90, 125));
    }

    #[test]
    fn label_callbacks_see_the_mouse_where_the_event_happened() {
        use crate::bridge::{Pointer, PointerKind};
        let mut session = Session::new("demo", ".".as_ref()).unwrap();
        session.profile.windows.borrow_mut().main_window_size = Some((800, 600));
        session.connect("localhost", 4000);
        session
            .lua
            .load(
                r#"
            handle = Geyser.Label:new{name="handle",x=20,y=10,width=70,height=18}
            local function report() send(table.concat({getMousePosition()},","),false) end
            handle:setClickCallback(report)
            handle:setMoveCallback(report)
        "#,
            )
            .exec()
            .unwrap();
        let mut drag = None;
        let mut event = |x, y, kind, at| {
            let input = Pointer {
                drag: 7,
                kind,
                at,
                ..Pointer::default()
            };
            pointer(&session, &mut drag, "handle", x, y, input).unwrap();
        };
        // The first query, then a drag past the surface's edge.
        event(2, 3, PointerKind::Press, Some((22, 13)));
        event(-30, 5, PointerKind::Move, Some((-10, 15)));
        // A press outside the label is refused and leaves the position alone.
        event(500, 500, PointerKind::Press, Some((520, 510)));
        // The keyboard has no position.
        event(1, 1, PointerKind::Press, None);
        assert_eq!(session.take_output(), b"22,13\r\n-10,15\r\n-10,15\r\n");
    }

    #[test]
    fn stale_widget_input_does_not_reach_lua_or_socket() {
        let mut session = Session::new("demo", ".".as_ref()).unwrap();
        session.profile.windows.borrow_mut().main_window_size = Some((800, 600));
        session.connect("localhost", 4000);
        session
            .lua
            .load(
                r#"
          box=Geyser.ScrollBox:new{name='panel',x=0,y=0,width=180,height=100}
          local label=Geyser.Label:new({name='button',x=0,y=0,width=50,height=30},box)
          label:setClickCallback(function() send('clicked',false) end)
          entry=Geyser.CommandLine:new{name='input',x=20,y=50,width=80,height=30}
        "#,
            )
            .exec()
            .unwrap();
        pointer(&session, &mut None, "button", 49, 29, Default::default()).unwrap();
        submit_widget(&mut session, "input", "north").unwrap();
        assert_eq!(session.take_output(), b"clicked\r\nnorth\r\n");
        pointer(&session, &mut None, "button", 50, 29, Default::default()).unwrap();
        session.mark_remote_echo(true);
        submit_widget(&mut session, "input", "hidden").unwrap();
        pointer(&session, &mut None, "button", 10, 10, Default::default()).unwrap();
        session.mark_remote_echo(false);
        session.lua.load("box:hide();entry:delete()").exec().unwrap();
        pointer(&session, &mut None, "button", 10, 10, Default::default()).unwrap();
        submit_widget(&mut session, "input", "stale").unwrap();
        assert!(session.take_output().is_empty());
    }
}
