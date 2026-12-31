// Ported from Mudlet src/TLuaInterpreter.cpp (getConfig, setConfig) at
// e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2023, 2025-2026 by Stephen
// Lyons, 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris
// Leacy, 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2025 by Lecker
// Kebap. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Profile settings from Mudlet's TLuaInterpreter::getConfig/setConfig.
//! Command options live in Automation so changes take effect during scripts.
//! Protocol preferences are separate from the active connection's negotiated state.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

use mlua::{Lua, MultiValue, Value};
use mud_core::{BlankLineBehaviour, Color};

use crate::automation::{raise_event, SharedAutomation};
use crate::{ret, warn, Args, Registrar, Ret};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CommandEchoMode {
    Never,
    Always,
    #[default]
    Script,
}

impl CommandEchoMode {
    pub fn should_echo(self, requested: bool) -> bool {
        match self {
            Self::Never => false,
            Self::Always => true,
            Self::Script => requested,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::Always => "always",
            Self::Script => "script",
        }
    }
}

// Mudlet defaults from Host.h and MudletMedia.h. This is also the list
// of writable switches. Unknown names never create entries.
const SWITCHES: &[(&str, bool)] = &[
    ("muteMediaAPI", false),
    ("muteMediaGame", false),
    ("enableGMCP", true),
    ("enableMSSP", true),
    ("enableMSDP", false),
    ("enableMSP", true),
    ("enableMTTS", true),
    ("advertiseScreenReader", false),
    ("accessibleLabels", false),
    ("enableClosedCaption", false),
    ("mapperPanelVisible", true),
    ("mapLargeAreaExitArrows", false),
    ("mapSymbolFontOnlyUseSelected", false),
    ("enableMNES", false),
    ("enableMXP", true),
    ("enableOSC8Hyperlinks", true),
    ("serverMayRedefineColors", false),
    ("enableNAWS", true),
    ("enableCHARSET", true),
    ("enableNEWENVIRON", true),
    ("undoServerWrap", false),
    ("askTlsAvailable", true),
    ("acceptServerGUI", true),
    ("acceptServerMedia", true),
    ("echoLuaErrors", false),
    ("promptForMXPProcessorOn", false),
    ("promptForVersionInTTYPE", false),
    ("versionInTTYPE", false),
    ("inputLineStrictUnixEndings", false),
    ("autoClearInputLine", false),
    ("highlightHistory", true),
    ("compactInputLine", false),
    ("announceIncomingText", true),
    ("f3SearchEnabled", false),
    ("lazyCaptureGlobals", true),
    ("specialForceCompressionOff", false),
    ("specialForceGAOff", false),
    ("fixUnnecessaryLinebreaks", false),
    ("specialForceMXPProcessorOn", false),
    ("editorAutoComplete", true),
    ("logInHTML", false),
    ("logTimestamps", false),
    ("alertOnNewData", true),
    ("show3dMapView", false),
    ("mistTerrainTiles", false),
    ("mistBuiltInMap", true),
    ("mistChatPanel", true),
    ("mistFloorsAbove", true),
    ("mistFloorsBelow", true),
    ("experiment.3dmap.modernmapper", true),
    ("experiment.3d-player-icon", false),
    ("experiment.render-in-out-exits", false),
    ("experiment.rendering.originalish", false),
    ("experiment.rendering.more-transparent", false),
    ("mapRoundRooms", false),
    ("showRoomIdsOnMap", false),
    ("mapShowRoomBorders", true),
    ("mapShowSpecialExitMarkers", true),
    ("mapShowGrid", false),
    ("mapStitchAreas", true),
    ("showUpperLowerLevels", true),
    ("mapDeletedRoomExitsAsStubs", false),
];

fn switch_key(key: &str) -> (&str, bool) {
    match key {
        "specialForceMxpNegotiationOff" => ("enableMXP", true),
        "specialForceCharsetNegotiationOff" => ("enableCHARSET", true),
        "forceNewEnvironNegotiationOff" => ("enableNEWENVIRON", true),
        _ => (key, false),
    }
}

/// The colors that the player mixes up, chosen under Preferences.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorVision {
    #[default]
    Off,
    Protan,
    Deutan,
    Tritan,
}

impl ColorVision {
    pub fn is_off(&self) -> bool {
        *self == Self::Off
    }

    fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Protan => "protan",
            Self::Deutan => "deutan",
            Self::Tritan => "tritan",
        }
    }

    /// Colors for packages, bright enough for black. ui/color-vision-test.mjs
    /// checks how far apart each kind of color vision sees them.
    fn colors(self) -> [(&'static str, &'static str); 5] {
        let [good, warning, bad, info, neutral] = match self {
            Self::Off => ["#4cd07d", "#f0c040", "#f05050", "#6aa8ff", "#a0a0a0"],
            Self::Protan => ["#66e6ff", "#ffbf00", "#ff0000", "#b366ff", "#8c8c8c"],
            Self::Deutan => ["#66e6ff", "#ffdf80", "#df4020", "#994ce6", "#8c8c8c"],
            Self::Tritan => ["#1aff40", "#ffbf00", "#ff002b", "#4c73e6", "#a0a0a0"],
        };
        [
            ("good", good),
            ("warning", warning),
            ("bad", bad),
            ("info", info),
            ("neutral", neutral),
        ]
    }
}

pub struct Config {
    color_vision: ColorVision,
    /// Distance, tilt from overhead, azimuth and roll in degrees.
    pub camera: [f64; 4],
    pub default_area_visible: Option<bool>,
    automation: SharedAutomation,
    switches: BTreeMap<&'static str, bool>,
    symbol_scale: f64,
    pub(crate) map: std::rc::Weak<RefCell<mud_core::map::Map>>,
    standalone_symbol_font: String,
    info_color: [u8; 4],
    map_colors: HashMap<&'static str, Color>,
    pub command_history_size: usize,
    console_buffer_size: usize,
    use_max_buffer_size: bool,
    control_characters: &'static str,
    caret_shortcut: &'static str,
    pub undo_server_wrap_width: i32,
    /// Room size in tenths of a grid square.
    pub map_room_size: i32,
    pub map_exit_size: f64,
    pub map_room_border_size: f64,
    pub map_style: &'static str,
    pub mapper_button: &'static str,
}

/// The settings that decide how a game's bytes become lines.
#[derive(Clone)]
pub struct TextSettings {
    switches: BTreeMap<&'static str, bool>,
    control_characters: &'static str,
    server_wrap_width: i32,
    ambiguous_width: &'static str,
    encoding: &'static str,
    options: [bool; 256],
}

pub type SharedConfig = Rc<RefCell<Config>>;

impl Config {
    pub fn new(automation: SharedAutomation) -> Self {
        Self {
            color_vision: ColorVision::Off,
            camera: default_camera(),
            default_area_visible: None,
            automation,
            switches: SWITCHES.iter().copied().collect(),
            symbol_scale: 1.,
            map: Default::default(),
            standalone_symbol_font: "monospace".into(),
            info_color: [255; 4],
            map_colors: HashMap::from([
                ("mapRoomBorderColor", Color::LIGHT_GRAY),
                ("mapRoomCollisionBorderColor", Color::rgb(255, 255, 0)),
                ("mapLowerLevelColor", Color::rgb(128, 128, 128)),
                ("mapUpperLevelColor", Color::rgb(255, 255, 255)),
                (
                    "mapGridColor",
                    Color {
                        a: 64,
                        ..Color::rgb(211, 211, 211)
                    },
                ),
            ]),
            command_history_size: 500,
            console_buffer_size: 100_000,
            use_max_buffer_size: false,
            control_characters: "asis",
            caret_shortcut: "none",
            undo_server_wrap_width: 80,
            map_room_size: 5,
            map_exit_size: 10.0,
            map_room_border_size: 10.0,
            map_style: "tiles",
            mapper_button: "default",
        }
    }

    pub fn text_settings(&self) -> TextSettings {
        let wire = &self.automation.borrow().wire;
        TextSettings {
            switches: self.switches.clone(),
            control_characters: self.control_characters,
            server_wrap_width: self.undo_server_wrap_width,
            ambiguous_width: wire.ambiguous_width,
            encoding: wire.encoding,
            options: wire.options,
        }
    }

    pub fn use_text_settings(&mut self, settings: TextSettings) {
        self.switches = settings.switches;
        self.control_characters = settings.control_characters;
        self.undo_server_wrap_width = settings.server_wrap_width;
        self.set_ambiguous_width(settings.ambiguous_width);
        let mut automation = self.automation.borrow_mut();
        automation.set_encoding(settings.encoding);
        automation.wire.options = settings.options;
    }

    pub fn ambiguous_width(&self) -> &'static str {
        self.automation.borrow().wire.ambiguous_width
    }

    /// Set the profile's ambiguous East Asian character width for future wraps.
    pub fn set_ambiguous_width(&mut self, mode: &str) -> bool {
        let mode = match mode {
            "auto" => "auto",
            "narrow" => "narrow",
            "wide" => "wide",
            _ => return false,
        };
        let mut automation = self.automation.borrow_mut();
        automation.wire.ambiguous_width = mode;
        automation.wire.sync_width();
        true
    }

    /// A blank display preference disables rejoining without discarding the last width.
    pub fn set_server_wrap(&mut self, width: Option<u16>) {
        if let Some(width) = width {
            self.undo_server_wrap_width = i32::from(width);
        }
        self.switches.insert("undoServerWrap", width.is_some());
    }

    pub fn set_input_preferences(&mut self, clear: bool, select_history: bool, unix: bool, ignore_ga: bool) {
        self.switches.insert("autoClearInputLine", clear);
        self.switches.insert("highlightHistory", select_history);
        self.switches.insert("inputLineStrictUnixEndings", unix);
        self.switches.insert("specialForceGAOff", ignore_ga);
    }

    pub fn perspective_enabled(&self) -> bool {
        self.switch("show3dMapView") == Some(true) && self.switch("experiment.3dmap.modernmapper") == Some(true)
    }

    /// Value of a supported boolean switch including its legacy inverse name.
    pub fn switch(&self, key: &str) -> Option<bool> {
        let (key, inverse) = switch_key(key);
        self.switches.get(key).map(|value| *value ^ inverse)
    }
}

pub fn function_names() -> impl Iterator<Item = &'static str> {
    ["getConfig", "setConfig"].into_iter()
}

pub fn register(lua: &Lua, config: &SharedConfig) -> mlua::Result<()> {
    let registrar = Registrar::new(lua)?;
    registrar.add_shared("receiveMSP", config, |lua, shared, a| {
        let c = shared.try_borrow().map_err(mlua::Error::external)?;
        let automation = c.automation.clone();
        let mut state = automation.try_borrow_mut().map_err(mlua::Error::external)?;
        if !state.media.msp_enabled || c.switch("enableMSP") != Some(true) {
            return warn(lua, "MSP is not currently enabled");
        }
        state
            .media
            .receive_msp(&a.string(1, "message")?, c.switch("muteMediaGame") == Some(true));
        drop(state);
        drop(c);
        crate::automation::media::report_msp_refusal(lua, &automation, false)?;
        ret(lua, true)
    })?;
    registrar.add("mistVisionColors", config, |lua, config, _| {
        ret(lua, lua.create_table_from(config.color_vision.colors())?)
    })?;
    registrar.add("getConfig", config, get_config)?;
    registrar.add_shared("setConfig", config, set_config)
}

fn invalid(lua: &Lua, key: &str) -> Ret {
    warn(lua, format!("'{key}' isn't a valid configuration option"))
}

/// The session host owns IRC connection state. Only expose non-secret
/// preferences through this hook, including in table-based calls.
pub struct IrcSettings(pub fn(&Lua, &str, &Args) -> Ret);

fn irc_setting(lua: &Lua, key: &str, a: &Args) -> Ret {
    let Some(handler) = lua.app_data_ref::<IrcSettings>().map(|h| h.0) else {
        return invalid(lua, key);
    };
    handler(lua, key, a)
}

const ANSI_NAMES: [&str; 16] = [
    "ansiBlack",
    "ansiRed",
    "ansiGreen",
    "ansiYellow",
    "ansiBlue",
    "ansiMagenta",
    "ansiCyan",
    "ansiWhite",
    "ansiLightBlack",
    "ansiLightRed",
    "ansiLightGreen",
    "ansiLightYellow",
    "ansiLightBlue",
    "ansiLightMagenta",
    "ansiLightCyan",
    "ansiLightWhite",
];

pub fn publish_palette(lua: &Lua, palette: &[Color; 16]) -> mlua::Result<()> {
    if let Ok(colors) = lua.globals().raw_get::<mlua::Table>("color_table") {
        for (index, color) in palette.iter().enumerate() {
            publish_ansi(lua, &colors, index, *color)?;
        }
    }
    Ok(())
}

pub(crate) fn publish_ansi(lua: &Lua, colors: &mlua::Table, index: usize, c: Color) -> mlua::Result<()> {
    let name = ANSI_NAMES[index];
    let (prefix, hue) = match name.strip_prefix("ansiLight") {
        Some(hue) => ("ansi_light_", hue),
        None => ("ansi_", &name[4..]),
    };
    let rgb = || lua.create_sequence_from([c.r, c.g, c.b]);
    colors.raw_set(format!("ansi_{index:03}"), rgb()?)?;
    colors.raw_set(name, rgb()?)?;
    colors.raw_set(format!("{prefix}{}", hue.to_ascii_lowercase()), rgb()?)
}

fn color_setting(lua: &Lua, a: &Args, key: &str, current: &mut Color) -> Ret {
    if a.func() == "getConfig" {
        return ret(lua, current.hex_rgb());
    }
    let text = a.string(2, "value")?;
    let Some(color) = text
        .starts_with('#')
        .then(|| crate::console::appearance::color(lua, &text))
        .flatten()
    else {
        return warn(lua, format!("{key} takes a colour as #rrggbb, got '{text}'"));
    };
    *current = Color { a: current.a, ..color };
    ret(lua, true)
}

fn mapper_setting(lua: &Lua, config: &mut Config, key: &str, a: &Args) -> Ret {
    if let Some(color) = config.map_colors.get_mut(key) {
        return color_setting(lua, a, key, color);
    }
    let Some(shared) = config.map.upgrade() else {
        return invalid(lua, key);
    };
    let mut map = shared
        .try_borrow_mut()
        .map_err(|_| mlua::Error::runtime("map is in use"))?;
    let write = a.func() == "setConfig";
    match key {
        "mapPlayerRoomStyle" => {
            const STYLES: [&str; 4] = ["original", "redRing", "blueYellowRing", "customRing"];
            if !write {
                return ret(
                    lua,
                    STYLES.get(map.player_room_style as usize).copied().unwrap_or(STYLES[0]),
                );
            }
            let name = a.string(2, "value")?;
            let Some(style) = STYLES.iter().position(|&s| s == name) else {
                return warn(
                    lua,
                    format!(r#"{key} must be "original", "redRing", "blueYellowRing" or "customRing", got "{name}""#),
                );
            };
            map.player_room_style = style as u8;
            ret(lua, true)
        }
        "mapPlayerRoomOuterDiameter" | "mapPlayerRoomInnerDiameter" => {
            let (field, min, max) = if key == "mapPlayerRoomOuterDiameter" {
                (&mut map.player_room_outer_diameter, 50, 200)
            } else {
                (&mut map.player_room_inner_diameter, 0, 96)
            };
            if !write {
                return ret(lua, *field);
            }
            let value = a.int(2, "value")?;
            if !(min..=max).contains(&value) {
                return warn(lua, format!("{key} must be from {min} to {max}, got {value}"));
            }
            *field = value as u8;
            ret(lua, true)
        }
        "mapPlayerRoomOuterColor" => color_setting(lua, a, key, &mut map.player_room_outer_color),
        "mapPlayerRoomInnerColor" => color_setting(lua, a, key, &mut map.player_room_inner_color),
        _ => {
            let Some(index) = ANSI_NAMES
                .iter()
                .position(|name| key.strip_prefix("mapAnsi") == name.strip_prefix("ansi"))
            else {
                return invalid(lua, key);
            };
            // TMap::restore16ColorSet puts black last in each half.
            let slot = (index & 8) + (index + 7) % 8;
            color_setting(lua, a, key, &mut map.mapper_palette[slot])
        }
    }
}

fn console_setting(lua: &Lua, config: &Config, key: &str, a: &Args) -> Ret {
    let Some(shared) = config.automation.borrow().wire.windows.upgrade() else {
        return invalid(lua, key);
    };
    let mut windows = shared
        .try_borrow_mut()
        .map_err(|_| mlua::Error::runtime("windows are in use"))?;
    let write = a.func() == "setConfig";
    if key == "logDirectory" && !write {
        let Some(home) = &windows.log.home else {
            return invalid(lua, key);
        };
        return ret(lua, mud_core::script_path(&home.join("logs")));
    }
    if matches!(key, "commandForegroundColor" | "commandBackgroundColor") {
        let line = windows.widgets.command_lines.get("main");
        let foreground = key == "commandForegroundColor";
        let [r, g, b, alpha] = if foreground {
            line.and_then(|l| l.foreground).unwrap_or([113, 113, 0, 255])
        } else {
            line.and_then(|l| l.background).unwrap_or([0, 0, 0, 255])
        };
        let original = Color { r, g, b, a: alpha };
        let mut color = original;
        let result = color_setting(lua, a, key, &mut color)?;
        if write && color != original {
            let line = windows.widgets.command_lines.entry("main".to_owned()).or_default();
            let slot = if foreground {
                &mut line.foreground
            } else {
                &mut line.background
            };
            *slot = Some([color.r, color.g, color.b, alpha]);
        }
        return Ok(result);
    }
    if matches!(key, "mapBackgroundColor" | "mapLinkColor") {
        let (slot, fallback) = if key == "mapBackgroundColor" {
            (&mut windows.map_background, Color::BLACK)
        } else {
            (&mut windows.map_exits, Color::LIGHT_GRAY)
        };
        let mut color = slot.unwrap_or(fallback);
        let result = color_setting(lua, a, key, &mut color)?;
        if write && color != slot.unwrap_or(fallback) {
            *slot = Some(color);
        }
        return Ok(result);
    }
    let main = &mut windows.main;
    if key == "blankLinesBehaviour" {
        let mode = &mut main.buffer.blank_line_behaviour;
        if !write {
            return ret(
                lua,
                match mode {
                    BlankLineBehaviour::Show => "show",
                    BlankLineBehaviour::Hide => "hide",
                    BlankLineBehaviour::ReplaceWithSpace => "replacewithspace",
                },
            );
        }
        *mode = match a.string(2, "value")?.as_str() {
            "show" => BlankLineBehaviour::Show,
            "hide" => BlankLineBehaviour::Hide,
            "replacewithspace" => BlankLineBehaviour::ReplaceWithSpace,
            value => {
                return warn(
                    lua,
                    format!(r#"blankLinesBehaviour must be "show", "hide" or "replacewithspace", got "{value}""#),
                )
            }
        };
        return ret(lua, true);
    }
    let index = ANSI_NAMES.iter().position(|&name| name == key);
    let old = match (key, index) {
        ("foregroundColor", _) => main.fg,
        ("backgroundColor", _) => main.bg,
        (_, Some(i)) => main.buffer.palette.ansi[i],
        _ => return invalid(lua, key),
    };
    if !write {
        return ret(lua, old.hex_rgb());
    }
    let value = a.string(2, "value")?;
    let Some(mut color) = value
        .starts_with('#')
        .then(|| crate::console::appearance::color(lua, &value))
        .flatten()
    else {
        return warn(lua, format!("{key} must be a colour in #rrggbb format"));
    };
    color.a = old.a;
    if let Some(i) = index {
        if let Ok(colors) = lua.globals().raw_get::<mlua::Table>("color_table") {
            publish_ansi(lua, &colors, i, color)?;
        }
        main.buffer.palette.ansi[i] = color;
    } else if key == "foregroundColor" {
        main.fg = color;
        main.buffer.palette.fg = color;
        if !main.format.explicit_fg {
            main.format.fg = color;
        }
    } else {
        set_main_background(main, color);
    }
    ret(lua, true)
}

pub(crate) fn set_main_background(main: &mut mud_core::Console, color: Color) {
    main.bg = color;
    main.buffer.palette.bg = color;
    if !main.format.explicit_bg {
        main.format.bg = color;
    }
}

fn get_config(lua: &Lua, config: &mut Config, a: &Args) -> Ret {
    let key = a.string(1, "key")?;
    match key.as_str() {
        "" => warn(lua, "you must provide a key"),
        "commandSeparator" => ret(lua, config.automation.borrow().command_separator.clone()),
        "showSentText" => {
            let mode = config.automation.borrow().command_echo_mode;
            if matches!(a.get(2), Some(Value::Boolean(true))) {
                ret(lua, mode.name())
            } else {
                ret(lua, mode != CommandEchoMode::Never)
            }
        }
        "ambiguousEAsianWidthCharacters" => ret(lua, config.ambiguous_width()),
        "commandLineHistorySaveSize" => ret(lua, config.command_history_size),
        "consoleBufferSize" => ret(lua, config.console_buffer_size),
        "useMaxConsoleBufferSize" => ret(lua, config.use_max_buffer_size),
        "caretShortcut" => ret(lua, config.caret_shortcut),
        "controlCharacterHandling" => ret(lua, config.control_characters),
        "undoServerWrapWidth" => ret(lua, config.undo_server_wrap_width),
        "mapRoomSize" => ret(lua, config.map_room_size),
        "mapExitSize" => ret(lua, config.map_exit_size),
        "mapRoomBorderSize" => ret(lua, config.map_room_border_size),
        "mapSymbolFontScaling" => {
            let scale = if let Some(map) = config.map.upgrade() {
                map.try_borrow()
                    .map_err(|_| mlua::Error::runtime("map is in use"))?
                    .symbol_font_fudge
            } else {
                config.symbol_scale
            };
            ret(lua, scale)
        }
        "mapSymbolFont" => {
            if let Some(map) = config.map.upgrade() {
                let map = map.try_borrow().map_err(|_| mlua::Error::runtime("map is in use"))?;
                ret(lua, map.symbol_font.family.as_str())
            } else {
                ret(lua, config.standalone_symbol_font.as_str())
            }
        }
        "experiment.list" => {
            let mut names: Vec<_> = config
                .switches
                .keys()
                .copied()
                .filter(|k| k.starts_with("experiment."))
                .collect();
            names.sort_unstable();
            ret(lua, lua.create_sequence_from(names)?)
        }
        name if name.starts_with("experiment.") => {
            if let Some(group) = name.strip_suffix("active").filter(|s| s.ends_with('.')) {
                let active = config
                    .switches
                    .iter()
                    .filter(|(_, on)| **on)
                    .filter_map(|(name, _)| name.strip_prefix(group))
                    .min();
                ret(lua, active)
            } else {
                ret(lua, config.switch(name).unwrap_or(false))
            }
        }
        "mapInfoColor" => ret(lua, lua.create_sequence_from(config.info_color)?),
        "serverEncoding" => ret(lua, config.automation.borrow().wire.lua_encoding()),
        "mobileLayout" => ret(lua, false),
        "colorVision" => ret(lua, config.color_vision.name()),
        "logDirectory"
        | "blankLinesBehaviour"
        | "foregroundColor"
        | "backgroundColor"
        | "commandForegroundColor"
        | "commandBackgroundColor"
        | "mapBackgroundColor"
        | "mapLinkColor" => console_setting(lua, config, &key, a),
        name if ANSI_NAMES.contains(&name) => console_setting(lua, config, &key, a),
        "ircHostName" | "ircHostPort" | "ircHostSecure" | "ircChannels" | "ircNickName" => irc_setting(lua, &key, a),
        "mapStyle" => ret(lua, config.map_style),
        "mapperButton" => ret(lua, config.mapper_button),
        name if name.starts_with("mapPlayerRoom")
            || name.starts_with("mapAnsi")
            || config.map_colors.contains_key(name) =>
        {
            mapper_setting(lua, config, name, a)
        }
        _ => match config.switch(&key) {
            Some(value) => ret(lua, value),
            None => invalid(lua, &key),
        },
    }
}

// Notify only after releasing the borrow so a listener can read or change the switch.
fn set_switch(lua: &Lua, shared: &SharedConfig, name: &str, value: bool) -> mlua::Result<()> {
    let mut config = shared
        .try_borrow_mut()
        .map_err(|_| mlua::Error::runtime("settings are in use"))?;
    let automation = config.automation.clone();
    if matches!(name, "enableOSC8Hyperlinks" | "serverMayRedefineColors") {
        if let Some(windows) = automation.borrow().wire.windows.upgrade() {
            let mut windows = windows
                .try_borrow_mut()
                .map_err(|_| mlua::Error::runtime("windows are in use"))?;
            if name == "enableOSC8Hyperlinks" {
                windows.main.buffer.set_osc8_enabled(value);
            } else {
                windows.main.buffer.allow_palette_changes(value);
            }
        }
    }
    if name == "mapDeletedRoomExitsAsStubs" {
        if let Some(map) = config.map.upgrade() {
            map.try_borrow_mut()
                .map_err(|_| mlua::Error::runtime("map is in use"))?
                .rooms
                .deleted_room_exits_as_stubs = value;
        }
    }
    let Some(slot) = config.switches.get_mut(name) else {
        return Ok(());
    };
    if *slot == value {
        return Ok(());
    }
    // A compact-mode change returns a script-placed command line to the
    // footer. Fail without changing either setting on a reentrant write.
    let mut moved = false;
    if name == "compactInputLine" {
        let windows = automation
            .try_borrow()
            .map_err(|_| mlua::Error::runtime("automation is in use"))?
            .wire
            .windows
            .upgrade();
        if let Some(windows) = windows {
            let mut windows = windows
                .try_borrow_mut()
                .map_err(|_| mlua::Error::runtime("windows are in use"))?;
            moved = windows.widgets.main_command_geometry.take().is_some();
        }
    }
    if name == "lazyCaptureGlobals" {
        crate::automation::capture_globals::enable(lua, value)?;
    }
    *slot = value;
    if name == "f3SearchEnabled" {
        let owner = automation.borrow_mut().commands.search_changed(value);
        if let Some(owner) = owner {
            if let Some(windows) = automation.borrow().wire.windows.upgrade() {
                if let Ok(mut w) = windows.try_borrow_mut() {
                    w.main.echo(&format!("F3 is already taken by \"{owner}\".\n"));
                }
            }
        }
    }
    if value && name.starts_with("experiment.rendering.") {
        for (other, enabled) in &mut config.switches {
            if *other != name && other.starts_with("experiment.rendering.") {
                *enabled = false;
            }
        }
    }
    if (name == "muteMediaGame" && value) || (name == "enableMSP" && !value) {
        config.automation.borrow_mut().media.stop_msp();
    }
    if matches!(
        name,
        "muteMediaAPI"
            | "muteMediaGame"
            | "compactInputLine"
            | "announceIncomingText"
            | "mapperPanelVisible"
            | "enableClosedCaption"
            | "advertiseScreenReader"
            | "accessibleLabels"
    ) {
        drop(config);
        if moved {
            let args = MultiValue::from_vec(vec![Value::String(lua.create_string("footer")?)]);
            raise_event(lua, &automation, "sysMainCommandLineMoved", &args);
        }
        let args = MultiValue::from_vec(vec![Value::String(lua.create_string(name)?), Value::Boolean(value)]);
        raise_event(lua, &automation, "sysSettingChanged", &args);
    }
    Ok(())
}

pub fn apply_console_preferences(
    lua: &Lua,
    shared: &SharedConfig,
    compact: bool,
    announce: bool,
    f3: bool,
    activity: bool,
) -> mlua::Result<()> {
    set_switch(lua, shared, "compactInputLine", compact)?;
    set_switch(lua, shared, "announceIncomingText", announce)?;
    set_switch(lua, shared, "alertOnNewData", activity)?;
    set_switch(lua, shared, "f3SearchEnabled", f3)
}

pub fn apply_color_vision(lua: &Lua, shared: &SharedConfig, kind: ColorVision) -> mlua::Result<()> {
    let mut config = shared
        .try_borrow_mut()
        .map_err(|_| mlua::Error::runtime("settings are in use"))?;
    if std::mem::replace(&mut config.color_vision, kind) == kind {
        return Ok(());
    }
    let automation = config.automation.clone();
    drop(config);
    let args = ["colorVision", kind.name()].map(|text| lua.create_string(text).map(Value::String));
    let args = args.into_iter().collect::<mlua::Result<_>>()?;
    raise_event(lua, &automation, "sysSettingChanged", &args);
    Ok(())
}

pub fn apply_media_mutes(lua: &Lua, shared: &SharedConfig, api: bool, game: bool) -> mlua::Result<()> {
    set_switch(lua, shared, "muteMediaAPI", api)?;
    set_switch(lua, shared, "muteMediaGame", game)
}

// Use the selected face's actual character coverage where Fontconfig is
// available. Unknown coverage must not turn a valid setting into a failure.
fn room_symbols(map: &mud_core::map::Map) -> std::collections::BTreeSet<String> {
    map.rooms
        .rooms()
        .values()
        .map(|room| &room.symbol)
        .filter(|s| !s.is_empty())
        .cloned()
        .collect()
}
fn missing_symbols(lua: &Lua, symbols: std::collections::BTreeSet<String>, family: &str) -> Option<String> {
    if symbols.is_empty() {
        return None;
    }
    fn lookup(_lua: &Lua, family: &str) -> Option<String> {
        #[cfg(test)]
        if let Some(callback) = _lua.app_data_ref::<TestFontLookup>().map(|test| test.0) {
            return Some(callback(_lua, family));
        }
        let output = std::process::Command::new("/usr/bin/fc-match")
            .args(["--format=%{family}\n%{charset}", "--", family])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        String::from_utf8(output.stdout).ok()
    }
    let response = lookup(lua, family)?;
    let (faces, charset) = response.split_once('\n')?;
    let exact = faces.split(',').any(|face| face.trim().eq_ignore_ascii_case(family));
    let ranges: Vec<_> = charset
        .split_ascii_whitespace()
        .filter_map(|word| {
            let (a, b) = word.split_once('-').unwrap_or((word, word));
            Some((u32::from_str_radix(a, 16).ok()?, u32::from_str_radix(b, 16).ok()?))
        })
        .collect();
    if ranges.is_empty() {
        return None;
    }
    let mut missing = symbols.into_iter().filter(|s| {
        s.chars().any(|c| {
            let code = c as u32;
            let i = ranges.partition_point(|&(_, end)| end < code);
            ranges.get(i).is_none_or(|&(start, _)| code < start)
        })
    });
    let mut names: Vec<_> = missing.by_ref().take(10).collect();
    if names.is_empty() {
        return None;
    }
    let more = missing.count();
    if more > 0 {
        names.push(format!("(and {more} more)"));
    }
    let face = if exact {
        format!("font '{family}'")
    } else {
        format!("font '{family}' resolved to fallback '{faces}', which")
    };
    Some(format!(
        "{face} has no glyph for these room symbols, which will show as the replacement character: {}",
        names.join(" ")
    ))
}

fn set_config(lua: &Lua, shared: &SharedConfig, a: &Args) -> Ret {
    let key = a.string(1, "key")?;
    let mut config = shared
        .try_borrow_mut()
        .map_err(|_| mlua::Error::runtime("setConfig: called while its state is in use"))?;
    match key.as_str() {
        "" => return warn(lua, "you must provide key"),
        "commandSeparator" => config.automation.borrow_mut().command_separator = a.string(2, "value")?,
        "showSentText" => {
            let mode = match a.get(2) {
                Some(Value::Boolean(true)) => CommandEchoMode::Script,
                Some(Value::Boolean(false)) => CommandEchoMode::Never,
                _ => match a.to_string(2).as_deref() {
                    Some("always") => CommandEchoMode::Always,
                    Some("never") => CommandEchoMode::Never,
                    Some("script") => CommandEchoMode::Script,
                    Some(value) => {
                        return warn(
                            lua,
                            format!(r#"showSentText must be "never", "always" or "script", got "{value}""#),
                        )
                    }
                    None => {
                        return warn(
                            lua,
                            format!("showSentText must be a boolean or a string, got {}", a.type_name(2)),
                        )
                    }
                },
            };
            config.automation.borrow_mut().command_echo_mode = mode;
        }
        "ambiguousEAsianWidthCharacters" => {
            let value = a.string(2, "value")?;
            if !config.set_ambiguous_width(&value) {
                return warn(
                    lua,
                    format!(r#"{key} must be "narrow", "wide" or "auto", got "{value}""#),
                );
            }
        }
        "commandLineHistorySaveSize" => {
            let size = a.int(2, "value")?;
            if !(0..=1_000_000).contains(&size) {
                return warn(
                    lua,
                    format!("{key} {size} is outside of the supported range of 0 to 1000000"),
                );
            }
            config.command_history_size = size as usize;
        }
        "consoleBufferSize" | "useMaxConsoleBufferSize" => {
            let mut size = config.console_buffer_size;
            let mut maximum = config.use_max_buffer_size;
            if key == "consoleBufferSize" {
                let value = a.int(2, "value")?;
                if value < 100 {
                    return warn(lua, format!("{key} {value} is below the least of 100 lines"));
                }
                size = value as usize;
            } else {
                maximum = a.boolean(2, "value")?;
            }
            // Reapplying a snapshot must preserve a custom setConsoleBufferSize batch.
            if (size, maximum) != (config.console_buffer_size, config.use_max_buffer_size) {
                let limit = if maximum {
                    mud_core::buffer::MAX_LINES_LIMIT
                } else {
                    size
                };
                if let Some(shared) = config.automation.borrow().wire.windows.upgrade() {
                    let mut w = shared
                        .try_borrow_mut()
                        .map_err(|_| mlua::Error::runtime("windows are in use"))?;
                    w.main.buffer.set_buffer_size(limit, 100.max(limit / 5));
                }
                config.console_buffer_size = size;
                config.use_max_buffer_size = maximum;
            }
        }
        "caretShortcut" | "controlCharacterHandling" => {
            let value = a.string(2, "value")?;
            let (slot, choices, message): (&mut &'static str, &[&'static str], _) = if key == "caretShortcut" {
                (
                    &mut config.caret_shortcut,
                    &["none", "tab", "ctrltab", "f6"],
                    r#""none", "tab", "ctrltab" or "f6""#,
                )
            } else {
                (
                    &mut config.control_characters,
                    &["asis", "oem", "picture"],
                    r#""asis", "oem" or "picture""#,
                )
            };
            let Some(&choice) = choices.iter().find(|&&item| item == value) else {
                return warn(lua, format!(r#"{key} must be {message}, got "{value}""#));
            };
            *slot = choice;
        }
        "undoServerWrapWidth" => {
            let width = a.int(2, "value")?;
            if !(20..=500).contains(&width) {
                return warn(
                    lua,
                    format!("width {width} is outside of the supported range of 20 to 500"),
                );
            }
            config.undo_server_wrap_width = width;
        }
        "mapRoomSize" => {
            let size = a.int(2, "value")?;
            if size < 1 {
                return warn(lua, format!("mapRoomSize must be at least 1, got {size}"));
            }
            config.map_room_size = size;
        }
        "mapExitSize" | "mapRoomBorderSize" => {
            let size = a.number(2, "value")?;
            if !size.is_finite() || size < 1.0 {
                let value = if size.is_nan() { "nan".into() } else { size.to_string() };
                return warn(lua, format!("{key} must be a number of at least 1, got {value}"));
            }
            if key == "mapExitSize" {
                config.map_exit_size = size;
            } else {
                config.map_room_border_size = size;
            }
        }
        "mapSymbolFontScaling" => {
            let value = a.number(2, "value")?;
            if !(0.5..=2.).contains(&value) {
                return warn(
                    lua,
                    format!("mapSymbolFontScaling {value} is out of range, it must be between 0.50 and 2.00"),
                );
            }
            if let Some(map) = config.map.upgrade() {
                map.try_borrow_mut()
                    .map_err(|_| mlua::Error::runtime("map is in use"))?
                    .symbol_font_fudge = value;
            } else {
                config.symbol_scale = value;
            }
        }
        "mapSymbolFont" => {
            let name = a.string(2, "value")?;
            if name.trim().is_empty() {
                return warn(lua, "mapSymbolFont must not be empty");
            }
            let Some(family) = crate::console::families()
                .iter()
                .find(|f| f.eq_ignore_ascii_case(&name))
            else {
                return warn(lua, format!("font '{name}' is not available"));
            };
            if let Some(map) = config.map.upgrade() {
                let mut map = map
                    .try_borrow_mut()
                    .map_err(|_| mlua::Error::runtime("map is in use"))?;
                map.symbol_font.family.clone_from(family);
                let symbols = room_symbols(&map);
                drop(map);
                drop(config);
                if let Some(message) = missing_symbols(lua, symbols, family) {
                    return ret(lua, (true, message));
                }
                return ret(lua, true);
            } else {
                config.standalone_symbol_font.clone_from(family);
            }
        }
        "showMapInfo" | "hideMapInfo" => {
            let name = a.string(2, "value")?;
            let Some(windows) = config.automation.borrow().wire.windows.upgrade() else {
                return invalid(lua, &key);
            };
            let windows = windows
                .try_borrow()
                .map_err(|_| mlua::Error::runtime("windows are in use"))?;
            if !windows.contributors.set_enabled(&name, key == "showMapInfo") {
                return warn(lua, format!("map info '{name}' does not exist"));
            }
        }
        "mapInfoColor" => {
            let Some(table) = a.raw_table(2) else {
                return warn(lua, "mapInfoColor requires a table {r, g, b} or {r, g, b, a}");
            };
            let mut color = [255; 4];
            for (index, component) in ["red", "green", "blue", "alpha"].into_iter().enumerate() {
                let value = table.raw_get::<Value>(index + 1)?;
                if index == 3 && value.is_nil() {
                    break;
                }
                let Some(n) = lua.coerce_number(value)? else {
                    return warn(
                        lua,
                        format!(
                            "mapInfoColor requires a numeric {component} component at index {}",
                            index + 1
                        ),
                    );
                };
                if !(0.0..=255.0).contains(&n) {
                    return warn(
                        lua,
                        format!("mapInfoColor {component} value {n} is outside the range 0 to 255"),
                    );
                }
                color[index] = n as u8;
            }
            config.info_color = color;
        }
        "blankLinesBehaviour"
        | "foregroundColor"
        | "backgroundColor"
        | "commandForegroundColor"
        | "commandBackgroundColor"
        | "mapBackgroundColor"
        | "mapLinkColor" => return console_setting(lua, &config, &key, a),
        name if ANSI_NAMES.contains(&name) => return console_setting(lua, &config, &key, a),
        "serverEncoding" => {
            let label = a.string(2, "value")?;
            if let Err(message) = config.automation.borrow_mut().select_lua_encoding(&label) {
                return warn(lua, message);
            }
        }
        "ircHostName" | "ircHostPort" | "ircHostSecure" | "ircChannels" | "ircNickName" => {
            return irc_setting(lua, &key, a)
        }
        "mapStyle" => {
            const STYLES: [&str; 7] = [
                "tiles",
                "blueprint",
                "terminal",
                "transit",
                "hologram",
                "inkwash",
                "diorama",
            ];
            let label = a.string(2, "value")?;
            let Some(style) = STYLES.into_iter().find(|&id| id == label) else {
                return warn(
                    lua,
                    format!(
                        r#"mapStyle must be "tiles", "blueprint", "terminal", "transit", "hologram", "inkwash" or "diorama", got "{label}""#
                    ),
                );
            };
            config.map_style = style;
        }
        name if name.starts_with("mapPlayerRoom")
            || name.starts_with("mapAnsi")
            || config.map_colors.contains_key(name) =>
        {
            return mapper_setting(lua, &mut config, name, a)
        }
        "mapperButton" => {
            config.mapper_button = match a.string(2, "value")?.as_str() {
                "default" => "default",
                "scripted" => "scripted",
                "disabled" => "disabled",
                value => {
                    return warn(
                        lua,
                        format!(r#"mapperButton must be "default", "scripted" or "disabled", got "{value}""#),
                    )
                }
            };
        }
        _ => {
            let (name, inverse) = switch_key(&key);
            if !config.switches.contains_key(name) {
                return invalid(lua, &key);
            }
            let value = a.boolean(2, "value")? ^ inverse;
            drop(config);
            set_switch(lua, shared, name, value)?;
        }
    }
    ret(lua, true)
}

impl Config {
    /// Canonical keys only. Inverse aliases would duplicate saved values.
    pub fn snapshot(&self) -> std::collections::BTreeMap<String, serde_json::Value> {
        let mut values: std::collections::BTreeMap<_, _> =
            self.switches.iter().map(|(&k, &v)| (k.to_owned(), v.into())).collect();
        let state = self.automation.borrow();
        for (key, value) in [
            ("commandSeparator", state.command_separator.clone().into()),
            ("showSentText", state.command_echo_mode.name().into()),
            ("ambiguousEAsianWidthCharacters", state.wire.ambiguous_width.into()),
            ("commandLineHistorySaveSize", self.command_history_size.into()),
            ("consoleBufferSize", self.console_buffer_size.into()),
            ("useMaxConsoleBufferSize", self.use_max_buffer_size.into()),
            ("caretShortcut", self.caret_shortcut.into()),
            ("controlCharacterHandling", self.control_characters.into()),
            ("undoServerWrapWidth", self.undo_server_wrap_width.into()),
            ("mapRoomSize", self.map_room_size.into()),
            ("mapExitSize", self.map_exit_size.into()),
            ("mapRoomBorderSize", self.map_room_border_size.into()),
            ("mapStyle", self.map_style.into()),
            ("mapperButton", self.mapper_button.into()),
        ] {
            values.insert(key.into(), value);
        }
        values
    }
}

// Older profiles always showed all floors.
fn show_floor() -> bool {
    true
}

fn default_camera() -> [f64; 4] {
    [1., 41., 270., 0.]
}

/// Only visual settings, without protocol switches or script callbacks.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapAppearance {
    pub grid: bool,
    pub ids: bool,
    pub round: bool,
    pub borders: bool,
    pub perspective: bool,
    #[serde(default)]
    pub tiles: bool,
    #[serde(default = "show_floor")]
    pub above: bool,
    #[serde(default = "show_floor")]
    pub below: bool,
    #[serde(default = "default_camera")]
    pub camera: [f64; 4],
    pub size: i32,
    pub exits: f64,
    pub stroke: f64,
}

impl Config {
    pub fn appearance(&self) -> MapAppearance {
        MapAppearance {
            grid: self.switches["mapShowGrid"],
            ids: self.switches["showRoomIdsOnMap"],
            round: self.switches["mapRoundRooms"],
            borders: self.switches["mapShowRoomBorders"],
            perspective: self.switches["show3dMapView"],
            tiles: self.switches["mistTerrainTiles"],
            above: self.switches["mistFloorsAbove"],
            below: self.switches["mistFloorsBelow"],
            camera: self.camera,
            size: self.map_room_size.clamp(1, 9),
            exits: self.map_exit_size.clamp(1., 40.),
            stroke: self.map_room_border_size.clamp(1., 40.),
        }
    }

    pub fn apply_appearance(&mut self, style: MapAppearance) {
        for (key, enabled) in [
            ("mapShowGrid", style.grid),
            ("showRoomIdsOnMap", style.ids),
            ("mapRoundRooms", style.round),
            ("mapShowRoomBorders", style.borders),
            ("show3dMapView", style.perspective),
            ("mistTerrainTiles", style.tiles),
            ("mistFloorsAbove", style.above),
            ("mistFloorsBelow", style.below),
        ] {
            self.switches.insert(key, enabled);
        }
        self.camera = style.camera;
        self.map_room_size = style.size;
        self.map_exit_size = style.exits;
        self.map_room_border_size = style.stroke;
    }
}

#[cfg(test)]
struct TestFontLookup(fn(&Lua, &str) -> String);

#[test]
fn font_substitution_does_not_report_the_requested_face_as_missing_glyphs() {
    let lua = Lua::new();
    let home = tempfile::tempdir().unwrap();
    let profile = crate::profile::Profile::new("font", home.path());
    profile.register(&lua).unwrap();
    let mut map = profile.map.borrow_mut();
    assert!(map.rooms.add_room(1));
    map.rooms.room_mut(1).unwrap().symbol = "Z".into();
    drop(map);
    lua.set_app_data(TestFontLookup(|lua, family| {
        // Re-enter both APIs. This would fail if setConfig held either borrow.
        assert_eq!(family, "monospace");
        lua.load("assert(getConfig('mapSymbolFont')=='monospace'); assert(getRoomName(1)); probed=true")
            .exec()
            .unwrap();
        "Test Fallback\n20-41".to_owned()
    }));
    lua.load(
        r#"
 local ok,warning=setConfig("mapSymbolFont","monospace")
 assert(probed and ok and warning:find("fallback 'Test Fallback'",1,true) and warning:find("Z",1,true))
 "#,
    )
    .exec()
    .unwrap();
}
