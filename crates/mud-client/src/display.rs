//! Per-profile graphical preferences. Only an explicit Save writes a file.
use crate::{discord, script_io::irc, storage::Storage, Session};
use mud_client::chat;
use mud_lua::config::{ColorVision, CommandEchoMode, MapAppearance};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, collections::BTreeMap, path::Path};

#[derive(Deserialize)]
#[serde(untagged)]
pub enum Preference {
    Display(Box<Request>),
    Highlights(crate::highlights::Request),
    Sources(crate::room_sources::Request),
    Palette(crate::palette::Request),
    Protocols(crate::protocols::Request),
    Health(crate::health::Request),
}

impl Preference {
    pub fn apply(self, session: &Session, generation: u64) -> bool {
        match self {
            Self::Display(edit) => edit.apply(session, generation),
            Self::Highlights(edit) => edit.apply(session, generation),
            Self::Palette(edit) => edit.apply(session, generation),
            Self::Sources(edit) => edit.apply(session, generation),
            Self::Protocols(edit) => edit.apply(session, generation),
            Self::Health(request) => request.apply(session, generation),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Width {
    #[default]
    Auto,
    Narrow,
    Wide,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq)]
struct Codec(&'static str);

impl<'de> Deserialize<'de> for Codec {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        mud_core::encoding::canonical(&name)
            .map(Self)
            .ok_or_else(|| serde::de::Error::custom("unknown server encoding"))
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Family {
    #[default]
    Default,
    System,
    Courier,
    Local,
    Portable,
}

// Keep the display snapshot Copy while bounding CSS family names in profile files.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(try_from = "String", into = "String")]
struct FontName([u8; 96]);

impl Default for FontName {
    fn default() -> Self {
        Self([0; 96])
    }
}

impl TryFrom<String> for FontName {
    type Error = &'static str;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        let mut name = Self::default();
        if value.len() > name.0.len() || value.chars().any(|c| c.is_control() || matches!(c, '"' | '\\')) {
            return Err("invalid local font family");
        }
        name.0[..value.len()].copy_from_slice(value.as_bytes());
        Ok(name)
    }
}

impl From<FontName> for String {
    fn from(name: FontName) -> Self {
        let len = name.0.iter().position(|&b| b == 0).unwrap_or(name.0.len());
        String::from_utf8(name.0[..len].to_vec()).expect("validated font name")
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(try_from = "String", into = "String")]
struct ColorChoice(Option<u32>);

impl ColorChoice {
    fn is_default(&self) -> bool {
        self.0.is_none()
    }
}

impl TryFrom<String> for ColorChoice {
    type Error = &'static str;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.is_empty() {
            return Ok(Self(None));
        }
        if value.len() == 7 && value.starts_with('#') && value[1..].bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(Self(u32::from_str_radix(&value[1..], 16).ok()));
        }
        Err("expected a six-digit RGB color or the empty default")
    }
}

impl From<ColorChoice> for String {
    fn from(choice: ColorChoice) -> Self {
        choice.0.map(|n| format!("#{n:06x}")).unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Blanks {
    #[default]
    Keep,
    Collapse,
    Hide,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum MenuLanguage {
    #[default]
    En,
    Es,
    De,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum ReviewKey {
    #[default]
    Off,
    F7,
    CtrlF7,
}

/// The click that scrolls what is under the pointer to its end.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
enum ScrollClick {
    #[default]
    Middle,
    CtrlMiddle,
    ShiftMiddle,
    AltMiddle,
    Off,
}

impl ScrollClick {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

// Stable menu IDs are also the keys in display.json. Keep the hot snapshot
// fixed-size and reject unknown actions instead of invoking arbitrary buttons.
const MENU_ACTIONS: [(&str, &str); 49] = [
    ("quit", "Alt+D"),
    ("connections-open", ""),
    ("reconnect", "Alt+R"),
    ("script-editor", "Alt+E"),
    ("package-manager-open", "Alt+O"),
    ("variables-open", ""),
    ("compactInput", "Alt+L"),
    ("show-map", "Alt+M"),
    ("quick-replay", "Ctrl+Alt+R"),
    ("quick-log", "Ctrl+Alt+L"),
    ("display-open", "Alt+P"),
    ("toggle-time", "Ctrl+Alt+T"),
    ("mute", "Alt+K"),
    ("reader-mode", "Alt+Shift+R"),
    ("reader-place", "Alt+W"),
    ("reader-status", "Alt+S"),
    ("reader-quiet", "Alt+Q"),
    ("show-errors", ""),
    ("room-inspect", ""),
    ("review-output", ""),
    ("automation-triggers", ""),
    ("automation-aliases", ""),
    ("automation-timers", ""),
    ("automation-scripts", ""),
    ("automation-keys", ""),
    ("highlights-open", ""),
    ("backups-open", ""),
    ("notepad-open", "Alt+N"),
    ("files-open", ""),
    ("history", ""),
    ("multi-open", ""),
    ("record", ""),
    ("share", ""),
    ("muteApi", ""),
    ("muteGame", ""),
    ("fullscreen", ""),
    ("on-top", ""),
    ("tabs-open", ""),
    ("tab-move", ""),
    ("menu-find", ""),
    ("menu-console", ""),
    ("hide-package-map", ""),
    ("smaller", ""),
    ("larger", ""),
    ("help-open", ""),
    ("health-open", ""),
    ("tour-open", ""),
    ("shortcuts-open", ""),
    ("about-open", ""),
];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "BTreeMap<String, String>")]
struct MenuKeys(#[serde(serialize_with = "serialize_keys")] [Option<MenuChord>; MENU_ACTIONS.len()]);

#[derive(Clone, Copy, Debug, PartialEq)]
enum MenuChord {
    Alt { ctrl: bool, shift: bool, key: u8 },
    Function { shift: bool, number: u8 },
}

impl std::fmt::Display for MenuChord {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Alt { ctrl, shift, key } => write!(
                f,
                "{}Alt+{}{}",
                if *ctrl { "Ctrl+" } else { "" },
                if *shift { "Shift+" } else { "" },
                char::from(*key)
            ),
            Self::Function { shift, number } => write!(f, "{}F{number}", if *shift { "Shift+" } else { "" }),
        }
    }
}

fn serialize_keys<S: serde::Serializer>(
    keys: &[Option<MenuChord>; MENU_ACTIONS.len()],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeMap;
    let mut map = serializer.serialize_map(None)?;
    for ((id, default), key) in MENU_ACTIONS.iter().zip(keys) {
        let chord = key.map(|key| key.to_string()).unwrap_or_default();
        if chord != *default {
            map.serialize_entry(id, &chord)?;
        }
    }
    map.end()
}

impl Default for MenuKeys {
    fn default() -> Self {
        Self::try_from(BTreeMap::new()).expect("valid built-in menu bindings")
    }
}

impl TryFrom<BTreeMap<String, String>> for MenuKeys {
    type Error = &'static str;

    fn try_from(mut overrides: BTreeMap<String, String>) -> Result<Self, Self::Error> {
        // An old entry for the script editor. Its key is kept if the editor has no other.
        if let Some(key) = overrides.remove("automation-open") {
            if overrides.get("script-editor").is_some_and(String::is_empty) {
                overrides.insert("script-editor".into(), key);
            }
        }
        // Settings saved before these had a key may use it for another action.
        for (id, default) in MENU_ACTIONS {
            let newer = id == "reconnect" || id.starts_with("reader-");
            if newer && !overrides.contains_key(id) && overrides.values().any(|key| key == default) {
                overrides.insert(id.into(), String::new());
            }
        }
        let mut keys = [None; MENU_ACTIONS.len()];
        for (i, (id, default)) in MENU_ACTIONS.iter().enumerate() {
            let value = overrides.remove(*id);
            let chord = value.as_deref().unwrap_or(default);
            if chord.is_empty() {
                continue;
            }
            let ctrl = chord.starts_with("Ctrl+");
            let key = if let Some(tail) = chord.strip_prefix(if ctrl { "Ctrl+Alt+" } else { "Alt+" }) {
                let shift = tail.starts_with("Shift+");
                let [key] = tail.strip_prefix("Shift+").unwrap_or(tail).as_bytes() else {
                    return Err("expected a single key");
                };
                if !(key.is_ascii_uppercase() || !shift && key.is_ascii_digit()) {
                    return Err("expected a letter or an unshifted digit");
                }
                MenuChord::Alt { ctrl, shift, key: *key }
            } else {
                let shift = chord.starts_with("Shift+");
                let tail = chord.strip_prefix("Shift+").unwrap_or(chord);
                let number = tail
                    .strip_prefix('F')
                    .and_then(|n| n.parse::<u8>().ok())
                    .filter(|n| matches!(n, 4 | 8 | 9 | 13..=24) && tail == format!("F{n}"))
                    .ok_or("unsupported or reserved function key")?;
                MenuChord::Function { shift, number }
            };
            let key = Some(key);
            if chord == "Ctrl+Alt+S" || keys[..i].contains(&key) {
                return Err("duplicate or reserved menu binding");
            }
            keys[i] = key;
        }
        if !overrides.is_empty() {
            return Err("unknown menu action");
        }
        Ok(Self(keys))
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum WebSearch {
    #[default]
    Off,
    Google,
    DuckDuckGo,
    Bing,
}

/// How the page speaks through a screen reader.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
struct Reader {
    /// Screen reader mode. None until the player chose it. The shared choice of all games replaces it.
    mode: Option<bool>,
    speak: Spoken,
    prompts: Prompts,
    /// Also read lines and signs that only decorate.
    decoration: bool,
    /// Repeat each command that was sent.
    own: bool,
    /// Read only while the player is in this window.
    focused: bool,
}

impl Reader {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Spoken {
    #[default]
    All,
    /// Lines of the chat panel, and what scripts announce.
    Chat,
    /// Only what scripts announce.
    Scripts,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Prompts {
    #[default]
    Changed,
    Always,
    Questions,
}

/// Graphical controls apply to the connected view, independently of the
/// launch configuration and package-defined widgets.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields, rename_all = "camelCase")]
struct Interface {
    ansi: [ColorChoice; 16],
    foreground: ColorChoice,
    background: ColorChoice,
    input_foreground: ColorChoice,
    input_background: ColorChoice,
    input_caret: ColorChoice,
    input_selection: ColorChoice,
    input_selected: ColorChoice,
    input_console_font: bool,
    compact_input: bool,
    f3_search: bool,
    activity: bool,
    lua_text: ColorChoice,
    lua_background: ColorChoice,
    lua_gutter: ColorChoice,
    lua_keyword: ColorChoice,
    lua_string: ColorChoice,
    lua_number: ColorChoice,
    lua_call: ColorChoice,
    lua_comment: ColorChoice,
    editor_syntax: bool,
    editor_numbers: bool,
    theme: Option<crate::theme::Theme>,
    menu_language: MenuLanguage,
    avoid_map: bool,
    route_preview: bool,
    camera_zoom: i8,
    completion: bool,
    select_history: bool,
    unix_endings: bool,
    ignore_ga: bool,
    mute_api: bool,
    mute_game: bool,
    sent_text: CommandEchoMode,
    notifications: bool,
    alerts: bool,
    web_search: WebSearch,
    log_html: Option<bool>,
    log_time: Option<bool>,
    log_template: mud_lua::console::LogTemplate,
    family: Family,
    local_font: FontName,
    spacing: u8,
    input_size: u8,
    input_rows: u8,
    input_grow: bool,
    auto_clear: bool,
    buffer_lines: usize,
    blank_lines: Blanks,
    control_pictures: bool,
    columns: Option<u16>,
    toolbar: bool,
    menu_bar: bool,
    send_button: bool,
    password_button: bool,
    editor_auto: bool,
    editor_min: u8,
    editor_api: bool,
    editor_size: u8,
    editor_tab: u8,
    editor_wrap: bool,
    announcements: bool,
    speech_captions: bool,
    review_key: ReviewKey,
    reduce_motion: bool,
    /// Fade text that a game marks as blinking.
    blink: bool,
    /// Percent size of menus, script buttons and map controls.
    icon_size: u8,
    /// What Discord shows. Saved here only if no file holds the choice for all games.
    #[serde(skip_serializing_if = "Option::is_none")]
    discord_status: Option<discord::Mode>,
    /// The switch that `discord_status` replaced. On was the same as its `Game`.
    discord: bool,
    discord_id: String,
    focus_outline: bool,
    irc: irc::Preferences,
    menu_keys: MenuKeys,
    shortcuts: bool,
    /// Whether the connection manager opens this profile as a tab. Written only
    /// when off, so an older version can still read the file.
    #[serde(skip_serializing_if = "Clone::clone")]
    open_in_tab: bool,
    /// Keep the newest output in view below older output.
    #[serde(skip_serializing_if = "Clone::clone")]
    split_scroll: bool,
    #[serde(skip_serializing_if = "ScrollClick::is_default")]
    scroll_click: ScrollClick,
    #[serde(skip_serializing_if = "chat::Mode::is_default")]
    chat_panel: chat::Mode,
    #[serde(skip_serializing_if = "ColorChoice::is_default")]
    chat_foreground: ColorChoice,
    #[serde(skip_serializing_if = "ColorChoice::is_default")]
    chat_background: ColorChoice,
    #[serde(skip_serializing_if = "ColorVision::is_off")]
    color_vision: ColorVision,
    /// In percent.
    #[serde(skip_serializing_if = "is_full")]
    color_vision_strength: u8,
    #[serde(skip_serializing_if = "Reader::is_default")]
    reader: Reader,
}

fn is_full(percent: &u8) -> bool {
    *percent == 100
}

impl Interface {
    /// Takes over the player's choice for all games.
    fn follow(&mut self, reader: bool) {
        self.reader.mode = Some(reader);
        if reader {
            self.announcements = true;
            if self.review_key == ReviewKey::Off {
                self.review_key = ReviewKey::F7;
            }
        }
    }
}

impl Default for Interface {
    fn default() -> Self {
        Self {
            ansi: [ColorChoice::default(); 16],
            foreground: ColorChoice::default(),
            background: ColorChoice::default(),
            input_foreground: ColorChoice::default(),
            input_background: ColorChoice::default(),
            input_caret: ColorChoice::default(),
            input_selection: ColorChoice::default(),
            input_selected: ColorChoice::default(),
            input_console_font: false,
            compact_input: false,
            f3_search: false,
            activity: true,
            lua_text: ColorChoice::default(),
            lua_background: ColorChoice::default(),
            lua_gutter: ColorChoice::default(),
            lua_keyword: ColorChoice::default(),
            lua_string: ColorChoice::default(),
            lua_number: ColorChoice::default(),
            lua_call: ColorChoice::default(),
            lua_comment: ColorChoice::default(),
            editor_syntax: true,
            editor_numbers: true,
            theme: None,
            menu_language: MenuLanguage::En,
            avoid_map: false,
            route_preview: false,
            camera_zoom: 0,
            completion: true,
            select_history: true,
            unix_endings: false,
            ignore_ga: false,
            mute_api: false,
            mute_game: false,
            sent_text: CommandEchoMode::Script,
            notifications: true,
            alerts: true,
            web_search: WebSearch::Off,
            log_html: None,
            log_time: None,
            log_template: Default::default(),
            family: Family::Default,
            local_font: FontName::default(),
            spacing: 122,
            input_size: 18,
            input_rows: 1,
            input_grow: false,
            auto_clear: false,
            buffer_lines: mud_core::buffer::DEFAULT_LINES_LIMIT,
            blank_lines: Blanks::Keep,
            control_pictures: false,
            columns: None,
            toolbar: true,
            menu_bar: true,
            send_button: true,
            password_button: true,
            editor_auto: false,
            editor_min: 3,
            editor_api: true,
            editor_size: 14,
            editor_tab: 2,
            editor_wrap: true,
            announcements: true,
            speech_captions: false,
            review_key: ReviewKey::Off,
            reduce_motion: false,
            blink: true,
            icon_size: 100,
            discord_status: None,
            discord: false,
            discord_id: String::new(),
            focus_outline: false,
            irc: irc::Preferences::default(),
            menu_keys: MenuKeys::default(),
            shortcuts: true,
            open_in_tab: true,
            split_scroll: true,
            scroll_click: ScrollClick::Middle,
            chat_panel: chat::Mode::Auto,
            chat_foreground: ColorChoice::default(),
            chat_background: ColorChoice::default(),
            color_vision: ColorVision::Off,
            color_vision_strength: 100,
            reader: Reader::default(),
        }
    }
}

struct Display {
    interface: Interface,
    /// None if this session must not write it.
    file: Option<Storage>,
    /// Screen reader mode as saved, for this game or for all.
    kept: Option<bool>,
    font: Option<u8>,
    // Do not pin a server-negotiated encoding on an unrelated font edit.
    encoding: Option<Codec>,
    initial: &'static str,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(default)]
    interface: Interface,
    font: u8,
    timestamps: bool,
    scrollbar: bool,
    map: MapAppearance,
    #[serde(default)]
    width: Width,
    #[serde(default)]
    rejoin: Option<u16>,
    #[serde(default)]
    encoding: Option<Codec>,
}

impl Settings {
    fn valid(&self) -> bool {
        self.interface.irc.valid()
            && (!matches!(self.interface.family, Family::Local | Family::Portable)
                || !String::from(self.interface.local_font).trim().is_empty())
            && (-4..=8).contains(&self.interface.camera_zoom)
            && (100..=200).contains(&self.interface.spacing)
            && (100..=200).contains(&self.interface.icon_size)
            && (10..=100).contains(&self.interface.color_vision_strength)
            && (self.interface.discord_id.is_empty() || discord::id(&self.interface.discord_id).is_some())
            && (11..=32).contains(&self.interface.input_size)
            && (1..=8).contains(&self.interface.input_rows)
            && (2..=8).contains(&self.interface.editor_min)
            && (11..=32).contains(&self.interface.editor_size)
            && (1..=8).contains(&self.interface.editor_tab)
            && (11..=26).contains(&self.font)
            && (100..=mud_core::buffer::MAX_LINES_LIMIT).contains(&self.interface.buffer_lines)
            && self.interface.columns.is_none_or(|n| (20..=500).contains(&n))
            && self.rejoin.is_none_or(|n| (20..=500).contains(&n))
            && (0.05..=5000.).contains(&self.map.camera[0])
            && (0.01..=82.).contains(&self.map.camera[1])
            && (0.0..360.).contains(&self.map.camera[2])
            && (0.0..360.).contains(&self.map.camera[3])
            && (1..=9).contains(&self.map.size)
            && (1.0..=40.0).contains(&self.map.stroke)
            && (1.0..=40.0).contains(&self.map.exits)
    }

    fn apply(&self, session: &Session) -> mlua::Result<()> {
        session
            .lua
            .set_app_data(mud_client::snapshot::ControlPictures(self.interface.control_pictures));
        chat::with(&session.lua, |chat| chat.mode = self.interface.chat_panel);
        discord::configure(
            session,
            self.interface.discord_status,
            discord::id(&self.interface.discord_id),
        );
        let mut windows = session.profile.windows.borrow_mut();
        let buffer = &mut windows.main.buffer;
        let limit = self.interface.buffer_lines;
        if limit != buffer.lines_limit() {
            buffer.set_buffer_size(limit, limit / 10);
        }
        windows.reader = self.interface.reader.mode == Some(true);
        windows.main.show_timestamps = self.timestamps;
        windows.main.scroll_bar = self.scrollbar;
        windows.log.template = self.interface.log_template;
        drop(windows);
        let mut config = session.profile.config.borrow_mut();
        let options = &self.interface;
        config.set_input_preferences(
            options.auto_clear,
            options.select_history,
            options.unix_endings,
            options.ignore_ga,
        );
        session.profile.automation.borrow_mut().command_echo_mode = options.sent_text;
        config.apply_appearance(self.map);
        config.set_server_wrap(self.rejoin);
        config.set_ambiguous_width(match self.width {
            Width::Auto => "auto",
            Width::Narrow => "narrow",
            Width::Wide => "wide",
        });
        drop(config);
        mud_lua::config::apply_console_preferences(
            &session.lua,
            &session.profile.config,
            options.compact_input,
            options.announcements,
            options.f3_search,
            options.activity,
        )?;
        mud_lua::config::apply_color_vision(&session.lua, &session.profile.config, options.color_vision)?;
        mud_lua::config::apply_media_mutes(
            &session.lua,
            &session.profile.config,
            options.mute_api,
            options.mute_game,
        )
    }
}

pub fn register(session: &Session, home: &Path) -> crate::Result<()> {
    let read = |bytes: &[u8]| {
        let saved: Settings = serde_json::from_slice(bytes)?;
        if saved.valid() {
            Ok(saved)
        } else {
            Err("a value is not allowed".into())
        }
    };
    let path = home.join("display.json");
    let (file, mut saved) = match crate::damaged::settings(session, &path, "display settings", read) {
        Some((file, saved)) => (Some(file), saved),
        None => (None, None),
    };
    let initial = session.profile.automation.borrow().wire.encoding;
    let shared = crate::reader::shared();
    if let Some(on) = shared.filter(|_| saved.as_ref().is_none_or(|s| s.interface.reader.mode != shared)) {
        saved.get_or_insert_with(|| snapshot(session)).interface.follow(on);
    }
    if let Some(settings) = &saved {
        if let Some(codec) = settings.encoding {
            session.profile.automation.borrow_mut().set_encoding(codec.0);
        }
        settings.apply(session)?;
    }
    session.lua.set_app_data(RefCell::new(Display {
        file,
        kept: saved.as_ref().and_then(|s| s.interface.reader.mode),
        interface: saved.as_ref().map(|s| s.interface.clone()).unwrap_or_default(),
        font: saved.as_ref().map(|s| s.font),
        encoding: saved.and_then(|s| s.encoding),
        initial,
    }));
    Ok(())
}

pub fn apply_saved_irc(session: &Session) {
    if let Some(display) = session.lua.app_data_ref::<RefCell<Display>>() {
        display.borrow().interface.irc.apply(&session.lua);
    }
}

/// The key that reconnects a browser or desktop window, if one is set.
pub fn reconnect_key(session: &Session) -> Option<String> {
    let interface = snapshot(session).interface;
    let index = MENU_ACTIONS.iter().position(|(id, _)| *id == "reconnect")?;
    let key = interface.menu_keys.0[index].filter(|_| interface.shortcuts)?;
    Some(key.to_string())
}

/// The Discord choice saved for this game, and the player's own application ID.
pub fn discord(session: &Session) -> (Option<discord::Mode>, Option<u64>) {
    session
        .lua
        .app_data_ref::<RefCell<Display>>()
        .map_or((None, None), |state| {
            let interface = &state.borrow().interface;
            let old = interface.discord.then_some(discord::Mode::Game);
            (interface.discord_status.or(old), discord::id(&interface.discord_id))
        })
}

pub fn split_scroll(session: &Session) -> bool {
    session
        .lua
        .app_data_ref::<RefCell<Display>>()
        .is_none_or(|display| display.borrow().interface.split_scroll)
}

pub fn snapshot(session: &Session) -> Settings {
    let windows = session.profile.windows.borrow();
    let config = session.profile.config.borrow();
    let display = session.lua.app_data_ref::<RefCell<Display>>();
    Settings {
        interface: Interface {
            buffer_lines: windows.main.buffer.lines_limit(),
            sent_text: session.profile.automation.borrow().command_echo_mode,
            compact_input: config.switch("compactInputLine") == Some(true),
            announcements: config.switch("announceIncomingText") == Some(true),
            activity: config.switch("alertOnNewData") == Some(true),
            f3_search: config.switch("f3SearchEnabled") == Some(true),
            select_history: config.switch("highlightHistory") == Some(true),
            unix_endings: config.switch("inputLineStrictUnixEndings") == Some(true),
            ignore_ga: config.switch("specialForceGAOff") == Some(true),
            mute_api: config.switch("muteMediaAPI") == Some(true),
            mute_game: config.switch("muteMediaGame") == Some(true),
            auto_clear: config.switch("autoClearInputLine") == Some(true),
            discord_status: discord::mode(session),
            ..display
                .as_ref()
                .map(|s| s.borrow().interface.clone())
                .unwrap_or_default()
        },
        font: display.as_ref().and_then(|s| s.borrow().font).unwrap_or(18),
        encoding: display.as_ref().and_then(|s| s.borrow().encoding),
        timestamps: windows.main.show_timestamps,
        scrollbar: windows.main.scroll_bar,
        map: session.profile.config.borrow().appearance(),
        rejoin: {
            let config = session.profile.config.borrow();
            (config.switch("undoServerWrap") == Some(true)).then_some(config.undo_server_wrap_width as u16)
        },
        width: match session.profile.config.borrow().ambiguous_width() {
            "narrow" => Width::Narrow,
            "wide" => Width::Wide,
            _ => Width::Auto,
        },
    }
}

/// A change from the settings page. Refused if the settings changed since they were shown.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    profile: u64,
    before: Settings,
    after: Settings,
    persist: bool,
}

impl Request {
    pub fn apply(self, session: &Session, generation: u64) -> bool {
        if session.remote_echo
            || !session.profile.automation.borrow().connected
            || self.profile != generation
            || !self.after.valid()
            || self.before != snapshot(session)
        {
            return false;
        }
        let Some(display) = session.lua.app_data_ref::<RefCell<Display>>() else {
            return false;
        };
        let mut state = display.borrow_mut();
        let mut share = None;
        if self.persist {
            let Some(file) = &mut state.file else {
                return false;
            };
            let mut saved = self.after.clone();
            if discord::file().is_some() {
                saved.interface.discord_status = None;
            }
            let Ok(bytes) = serde_json::to_vec_pretty(&saved) else {
                return false;
            };
            if file.save(&bytes).is_err() {
                return false;
            }
            let mode = self.after.interface.reader.mode;
            // Not compared with `before`: the mode may have been tried for this session first.
            share = mode.filter(|_| mode != state.kept);
            state.kept = mode;
        }
        if self.after.encoding != state.encoding {
            let codec = self.after.encoding.map_or(state.initial, |c| c.0);
            session.profile.automation.borrow_mut().set_encoding(codec);
            state.encoding = self.after.encoding;
        }
        if self.before.interface.irc != self.after.interface.irc {
            self.after.interface.irc.apply(&session.lua);
        }
        state.interface = self.after.interface.clone();
        state.font = Some(self.after.font);
        drop(state);
        drop(display);
        if let Some(on) = share {
            crate::reader::share(session, on);
        }
        if let Some(mode) = self.after.interface.discord_status.filter(|_| self.persist) {
            discord::share(session, mode);
        }
        self.after.apply(session).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn packages_hear_which_colors_the_player_mixes_up() {
        let d = tempfile::tempdir().unwrap();
        let s = Session::new("Harbour", d.path()).unwrap();
        register(&s, d.path()).unwrap();
        s.lua
            .load(
                r##"
            heard = {}
            registerAnonymousEventHandler("sysSettingChanged", function(_,key,value)
                heard[#heard+1] = key .. "=" .. value .. "/" .. getConfig(key) .. "/" .. mistVisionColors().good
            end)
            assert(getConfig("colorVision")=="off" and mistVisionColors().good=="#4cd07d")
            assert(not setConfig("colorVision","tritan") and getConfig("colorVision")=="off")
            assert(getConfig().colorVision==nil)
        "##,
            )
            .exec()
            .unwrap();
        let mut settings = snapshot(&s);
        settings.interface.color_vision = ColorVision::Protan;
        for strength in [100, 40] {
            settings.interface.color_vision_strength = strength;
            settings.apply(&s).unwrap();
        }
        s.lua
            .load(r##"assert(table.concat(heard,",")=="colorVision=protan/protan/#66e6ff", table.concat(heard,","))"##)
            .exec()
            .unwrap();
    }

    #[test]
    fn the_gauge_of_the_guide_follows_the_player_and_runs_in_mudlet() {
        let guide = include_str!("../../../docs/color-vision.md").replace("\r\n", "\n");
        let example = guide.split("```lua\n").nth(1).unwrap().split("```").next().unwrap();
        let d = tempfile::tempdir().unwrap();
        let s = Session::new("Harbour", d.path()).unwrap();
        register(&s, d.path()).unwrap();
        let run = |code: &str| s.lua.load(code).exec().unwrap();
        run(r#"local set = setBackgroundColor
            function setBackgroundColor(name, r, g, b, a)
                if name == "health_front" then front = ("%02x%02x%02x"):format(r, g, b) end
                return set(name, r, g, b, a)
            end"#);
        run(example);
        run(r#"assert(front == "f05050" and gaugesTable.health.text:find("LOW!"), front)"#);
        let mut settings = snapshot(&s);
        settings.interface.color_vision = ColorVision::Deutan;
        settings.apply(&s).unwrap();
        run(r#"assert(front == "df4020", front) mistVisionColors = nil"#);
        run(example);
        run(r#"assert(front == "f05050", front)"#);
    }

    #[test]
    fn console_switches_follow_lua_and_notify_after_releasing_borrows() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Session::new("Harbour", d.path()).unwrap();
        register(&s, d.path()).unwrap();
        s.connect("localhost", 1234);
        s.lua
            .load(
                r#"
            changed, moved = {}, {}
            registerAnonymousEventHandler("sysSettingChanged", function(_,key,value)
                changed[#changed+1] = key .. "=" .. tostring(getConfig(key))
                if key == "compactInputLine" and not value then
                    setConfig("compactInputLine", true)
                end
            end)
            registerAnonymousEventHandler("sysMainCommandLineMoved", function(_,where)
                moved[#moved+1] = where
            end)
            assert(not pcall(setConfig,"compactInputLine","true"))
            assert(setMainCommandLineGeometry(0,0,180,23))
            assert(setConfig("compactInputLine",false))
            assert(getMainCommandLineGeometry()==0)
            assert(setConfig("compactInputLine",true))
            assert(not getMainCommandLineGeometry())
            assert(table.concat(moved,",")=="placed,footer")
            assert(setConfig("announceIncomingText",false))
            assert(setConfig("alertOnNewData",false))
            assert(setConfig("f3SearchEnabled",true))
            assert(table.concat(changed,",")=="compactInputLine=true,announceIncomingText=false")
        "#,
            )
            .exec()
            .unwrap();
        let before = snapshot(&s);
        assert!(before.interface.compact_input && before.interface.f3_search && !before.interface.announcements);
        let mut after = before.clone();
        after.interface.compact_input = false;
        assert!(!before.interface.activity);
        after.interface.activity = true;
        after.interface.f3_search = false;
        after.interface.announcements = true;
        assert!(Request {
            profile: 0,
            before,
            after,
            persist: false
        }
        .apply(&s, 0));
        let actual = snapshot(&s);
        assert!(actual.interface.compact_input && !actual.interface.f3_search && actual.interface.announcements);
        s.lua
            .load(
                r#"
            assert(getConfig("compactInputLine") and getConfig("announceIncomingText"))
            assert(getConfig("alertOnNewData"))
            assert(not getConfig("f3SearchEnabled"))
            assert(changed[3]=="compactInputLine=false" and changed[4]=="compactInputLine=true")
        "#,
            )
            .exec()
            .unwrap();
    }

    #[test]
    fn choices_older_versions_lack_are_saved_only_when_changed() {
        let session = Session::new("tabs", ".".as_ref()).unwrap();
        let mut settings = snapshot(&session);
        assert!(settings.interface.open_in_tab && settings.interface.split_scroll);
        // Versions before this setting refuse a file that has it.
        let saved = serde_json::to_value(&settings).unwrap();
        assert!(saved["interface"].get("openInTab").is_none());
        assert!(saved["interface"].get("splitScroll").is_none());
        assert!(saved["interface"].get("scrollClick").is_none());
        settings.interface.open_in_tab = false;
        settings.interface.split_scroll = false;
        settings.interface.scroll_click = ScrollClick::CtrlMiddle;
        for name in [
            "chatPanel",
            "chatForeground",
            "chatBackground",
            "colorVision",
            "colorVisionStrength",
            "reader",
        ] {
            assert!(saved["interface"].get(name).is_none(), "{name}");
        }
        settings.interface.chat_panel = chat::Mode::Always;
        settings.interface.color_vision = ColorVision::Deutan;
        settings.interface.color_vision_strength = 60;
        settings.interface.chat_background = serde_json::from_str("\"#102030\"").unwrap();
        let saved = serde_json::to_value(&settings).unwrap();
        assert_eq!(saved["interface"]["openInTab"], false);
        assert_eq!(saved["interface"]["splitScroll"], false);
        assert_eq!(saved["interface"]["scrollClick"], "ctrlMiddle");
        let read: Settings = serde_json::from_value(saved).unwrap();
        assert!(!read.interface.open_in_tab && !read.interface.split_scroll);
        assert_eq!(read.interface.scroll_click, ScrollClick::CtrlMiddle);
        assert_eq!(read.interface.chat_panel, chat::Mode::Always);
        assert_eq!(read.interface.color_vision, ColorVision::Deutan);
        assert_eq!(read.interface.color_vision_strength, 60);
        assert_eq!(read.interface.chat_background, settings.interface.chat_background);
    }

    #[test]
    fn icon_size_and_discord_id_are_checked() {
        let session = Session::new("ranges", ".".as_ref()).unwrap();
        let good = |edit: fn(&mut Interface)| {
            let mut settings = snapshot(&session);
            edit(&mut settings.interface);
            settings.valid()
        };
        assert!(good(|_| {}));
        assert!(good(|i| i.icon_size = 200));
        assert!(!good(|i| i.icon_size = 99));
        assert!(!good(|i| i.icon_size = 201));
        assert!(good(|i| i.color_vision_strength = 10));
        assert!(!good(|i| i.color_vision_strength = 9));
        assert!(!good(|i| i.color_vision_strength = 101));
        assert!(good(|i| i.discord_id = "123456789012345678".into()));
        assert!(!good(|i| i.discord_id = "0".into()));
        assert!(!good(|i| i.discord_id = "my app".into()));
    }

    #[test]
    fn older_settings_that_use_the_reconnect_key_still_load() {
        let read = |keys| serde_json::from_value::<MenuKeys>(keys);
        let old = read(serde_json::json!({"show-map":"Alt+R"})).unwrap();
        assert_eq!(
            serde_json::to_value(old).unwrap(),
            serde_json::json!({"show-map":"Alt+R", "reconnect":""})
        );
        assert!(read(serde_json::json!({"show-map":"Alt+R", "reconnect":"Alt+R"})).is_err());
    }

    #[test]
    fn older_settings_that_use_a_screen_reader_key_still_load() {
        let read = |keys| serde_json::from_value::<MenuKeys>(keys);
        let old = read(serde_json::json!({"show-map":"Alt+W", "notepad-open":"Alt+Shift+R"})).unwrap();
        assert_eq!(
            serde_json::to_value(old).unwrap(),
            serde_json::json!({"show-map":"Alt+W", "notepad-open":"Alt+Shift+R", "reader-place":"", "reader-mode":""})
        );
    }

    #[test]
    fn the_choice_for_all_games_turns_on_what_the_mode_needs() {
        let mut interface = Interface {
            announcements: false,
            ..Default::default()
        };
        interface.follow(false);
        assert!(!interface.announcements && interface.review_key == ReviewKey::Off);
        interface.follow(true);
        assert_eq!(interface.reader.mode, Some(true));
        assert!(interface.announcements && interface.review_key == ReviewKey::F7);
        interface.review_key = ReviewKey::CtrlF7;
        interface.follow(true);
        assert!(interface.review_key == ReviewKey::CtrlF7);
    }

    #[test]
    fn a_key_saved_for_the_old_automation_editor_entry_still_loads() {
        let read = |keys| {
            let keys = serde_json::from_value::<MenuKeys>(keys).unwrap();
            serde_json::to_value(keys).unwrap()
        };
        assert_eq!(
            read(serde_json::json!({"automation-open":"F13"})),
            serde_json::json!({})
        );
        let kept = serde_json::json!({"script-editor":"F14"});
        assert_eq!(
            read(serde_json::json!({"automation-open":"F13", "script-editor":"F14"})),
            kept
        );
        let moved = serde_json::json!({"script-editor":"F13"});
        assert_eq!(
            read(serde_json::json!({"automation-open":"F13", "script-editor":""})),
            moved
        );
    }

    #[test]
    fn reconnect_key_follows_the_settings() {
        let s = Session::new("status", ".".as_ref()).unwrap();
        let home = tempfile::tempdir().unwrap();
        register(&s, home.path()).unwrap();
        assert_eq!(reconnect_key(&s).as_deref(), Some("Alt+R"));
        let set = |keys| {
            let display = s.lua.app_data_ref::<RefCell<Display>>().unwrap();
            display.borrow_mut().interface.menu_keys = serde_json::from_value(keys).unwrap();
        };
        set(serde_json::json!({"reconnect":"Shift+F9"}));
        assert_eq!(reconnect_key(&s).as_deref(), Some("Shift+F9"));
        set(serde_json::json!({"reconnect":""}));
        assert_eq!(reconnect_key(&s), None);
        set(serde_json::json!({}));
        s.lua
            .app_data_ref::<RefCell<Display>>()
            .unwrap()
            .borrow_mut()
            .interface
            .shortcuts = false;
        assert_eq!(reconnect_key(&s), None);
    }

    #[test]
    fn validate_menu_keys() {
        let overrides = serde_json::json!({
            "automation-scripts":"Alt+Z", "highlights-open":"F13", "room-inspect":"Alt+G",
            "show-map":"Ctrl+Alt+J", "quit":"", "mute":"Alt+Shift+J", "compactInput":"Ctrl+Alt+Shift+J",
            "quick-log":"Alt+0", "quick-replay":"Ctrl+Alt+1", "display-open":"Shift+F9", "script-editor":"F24",
        });
        for reserved in ["palette-open", "emergency"] {
            assert!(serde_json::from_value::<MenuKeys>(serde_json::json!({reserved:"Alt+F"})).is_err());
        }
        for chord in [
            "Alt+Shift+J",
            "Ctrl+Alt+Shift+J",
            "Alt+0",
            "Ctrl+Alt+1",
            "Shift+F9",
            "F8",
        ] {
            let duplicate = serde_json::json!({"show-map":chord,"quit":chord});
            assert!(serde_json::from_value::<MenuKeys>(duplicate).is_err());
        }
        let keys = serde_json::from_value::<MenuKeys>(overrides.clone()).unwrap();
        assert_eq!(serde_json::to_value(keys).unwrap(), overrides);
        assert_eq!(
            serde_json::to_value(MenuKeys::default()).unwrap(),
            serde_json::json!({})
        );
        for chord in [
            "Ctrl+Alt+S",
            "Alt+P",
            "Alt+AA",
            "Ctrl+X",
            "Ctrl+Alt+Shift+1",
            "Alt+10",
            "Alt+é",
            "F1",
            "Shift+F2",
            "F3",
            "Alt+F4",
            "F5",
            "F6",
            "F7",
            "F08",
            "F10",
            "F11",
            "F12",
            "F25",
            "Ctrl+F9",
        ] {
            assert!(serde_json::from_value::<MenuKeys>(serde_json::json!({"show-map":chord})).is_err());
        }
        assert!(serde_json::from_value::<MenuKeys>(serde_json::json!({"unknown":"Alt+Z"})).is_err());
    }

    #[test]
    fn saves_only_explicit_current_display_edits() {
        let d = tempfile::tempdir().unwrap();
        let make = || {
            let mut s = Session::new("Harbour", d.path()).unwrap();
            register(&s, d.path()).unwrap();
            s.connect("localhost", 1234);
            s
        };
        let mut s = make();
        let before = snapshot(&s);
        let mut after = before.clone();
        after.interface.family = Family::Local;
        after.interface.local_font = FontName::try_from("JetBrains Mono".to_owned()).unwrap();
        assert!(FontName::try_from("a".repeat(97)).is_err());
        assert!(FontName::try_from("bad\"name".to_owned()).is_err());
        assert!(!before.interface.avoid_map);
        after.interface.avoid_map = true;
        assert!(!before.interface.route_preview);
        after.interface.route_preview = true;
        after.interface.input_size = 24;
        after.interface.input_rows = 4;
        after.interface.input_grow = true;
        after.interface.compact_input = true;
        after.interface.input_console_font = true;
        after.interface.input_foreground = ColorChoice(Some(0xabcdef));
        after.interface.input_background = ColorChoice(Some(0x123456));
        after.interface.input_caret = ColorChoice(Some(0x98abcd));
        after.interface.lua_keyword = ColorChoice(Some(0x324578));
        after.interface.lua_background = ColorChoice(Some(0xfffefe));
        let mut legacy = serde_json::to_value(&after).unwrap();
        legacy["interface"]
            .as_object_mut()
            .unwrap()
            .retain(|key, _| !key.starts_with("lua"));
        let upgraded = serde_json::from_value::<Settings>(legacy.clone()).unwrap();
        assert_eq!(upgraded.interface.lua_background, ColorChoice::default());
        assert_eq!(upgraded.interface.input_caret, after.interface.input_caret);
        legacy["interface"]["luaKeyword"] = serde_json::json!("url(test)");
        assert!(serde_json::from_value::<Settings>(legacy).is_err());
        after.interface.input_selection = ColorChoice(Some(0x5a4042));
        after.interface.input_selected = ColorChoice(Some(0x0a0b0c));
        after.interface.auto_clear = true;
        after.interface.sent_text = CommandEchoMode::Never;
        after.interface.foreground = ColorChoice(Some(0x112233));
        after.interface.mute_game = true;
        after.interface.select_history = false;
        assert!(serde_json::from_str::<ColorChoice>(r##""#abcd""##).is_err());
        after.interface.buffer_lines = 99;
        assert!(!after.valid());
        after.interface.buffer_lines = 2500;
        after.interface.control_pictures = true;
        after.interface.blank_lines = Blanks::Collapse;
        after.interface.columns = Some(96);
        after.interface.log_html = Some(true);
        after.interface.log_template = "game-%Y%m%d".to_string().try_into().unwrap();
        assert_eq!(before.interface.review_key, ReviewKey::Off);
        assert!(!before.interface.speech_captions);
        after.interface.review_key = ReviewKey::CtrlF7;
        after.interface.speech_captions = true;
        after.interface.announcements = false;
        after.interface.password_button = false;
        let mut old = serde_json::to_value(&after).unwrap();
        old.as_object_mut().unwrap().remove("interface");
        assert_eq!(
            serde_json::from_value::<Settings>(old).unwrap().interface,
            Interface::default()
        );
        let mut invalid = after.clone();
        invalid.interface.editor_min = 1;
        assert!(!invalid.valid());
        invalid.interface.editor_min = 3;
        invalid.interface.editor_tab = 0;
        assert!(!invalid.valid());
        after.map.ids = true;
        let mut legacy_map = serde_json::to_value(after.map).unwrap();
        for key in ["above", "below", "camera"] {
            legacy_map.as_object_mut().unwrap().remove(key);
        }
        let legacy = serde_json::from_value::<MapAppearance>(legacy_map).unwrap();
        assert!(legacy.above && legacy.below);
        assert_eq!(legacy.camera, [1., 41., 270., 0.]);
        for (i, value) in [(0, 0.04), (0, 5001.), (1, 0.), (1, 83.), (2, 360.), (3, -1.)] {
            let mut invalid = after.clone();
            invalid.map.camera[i] = value;
            assert!(!invalid.valid());
        }
        after.map.camera = [1.5, 30., 90., 15.];
        after.map.above = false;
        after.map.below = false;
        after.timestamps = true;
        after.font = 17;
        after.width = Width::Wide;
        after.rejoin = Some(72);
        after.encoding = Some(Codec("GBK"));
        assert!(serde_json::from_str::<Codec>(r#""utf-16""#).is_err());
        let edit = |before: &Settings, after: &Settings, persist| Request {
            profile: 1,
            before: before.clone(),
            after: after.clone(),
            persist,
        };
        assert!(!edit(
            &before,
            &Settings {
                rejoin: Some(19),
                ..after.clone()
            },
            true
        )
        .apply(&s, 1));
        assert!(!edit(
            &before,
            &Settings {
                rejoin: Some(501),
                ..after.clone()
            },
            true
        )
        .apply(&s, 1));
        assert!(!edit(&before, &after, true).apply(&s, 0));
        assert!(!edit(
            &before,
            &Settings {
                font: 99,
                ..after.clone()
            },
            true
        )
        .apply(&s, 1));
        assert!(edit(&before, &after, false).apply(&s, 1));
        assert!(!edit(&before, &after, true).apply(&s, 1));
        assert!(!d.path().join("display.json").exists());
        s.lua
            .load("assert(getConfig('undoServerWrap') and getConfig('undoServerWrapWidth') == 72 and getConfig('showRoomIdsOnMap') and timeStampsEnabled() and getConfig('ambiguousEAsianWidthCharacters') == 'wide')")
            .exec()
            .unwrap();
        s.mark_remote_echo(true);
        assert!(!edit(&after, &after, true).apply(&s, 1));
        s.mark_remote_echo(false);
        assert!(edit(&after, &after, true).apply(&s, 1));
        let restored = make();
        assert_eq!(snapshot(&restored), after);
        assert_eq!(
            restored.profile.windows.borrow().log.template,
            after.interface.log_template
        );
        assert_eq!(restored.profile.automation.borrow().wire.encoding, "GBK");
        assert!(edit(&after, &before, false).apply(&restored, 1));
        assert_eq!(restored.profile.automation.borrow().wire.encoding, "UTF-8");
        std::fs::write(d.path().join("display.json"), "changed").unwrap();
        assert!(!edit(&after, &before, true).apply(&s, 1));
        assert_eq!(snapshot(&s), after);
    }
}
