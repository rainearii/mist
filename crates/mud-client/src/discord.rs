//! Discord status, and Mudlet's Lua functions for it.
//! On by default when the connection manager starts the game: M*st, the time, and what the
//! game or its scripts set. The player's choice is one for all games, in a file beside the
//! connection list. Until that file exists, a note says once that Discord shows M*st.
#[cfg_attr(target_os = "emscripten", path = "web/ipc.rs")]
mod ipc;

#[cfg(target_os = "emscripten")]
use crate::web::reqwest;
use crate::Session;
use mlua::Lua;
use mud_client::discord_data;
use mud_lua::{automation::Outgoing, ret, warn, Args, Registrar, Ret};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::watch;

const MUDLET_ID: u64 = 450571881909583884;
/// M*st's own application at Discord, which gives the status its name and picture.
const MIST_ID: Option<u64> = Some(1588926037675483228);
const MIST_IMAGE: &str = "mist-discord-icon";
/// Names the file with the choice for all games.
#[cfg(not(test))]
const FILE: &str = "MIST_DISCORD_FILE";
const MAX_TEXT: usize = 128;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Off,
    /// M*st and the time, nothing about the game.
    App,
    /// Also what the game and its scripts set.
    Game,
}

impl Mode {
    const ALL: [(Self, &str); 3] = [(Self::Off, "off"), (Self::App, "app"), (Self::Game, "game")];

    /// Without the connection manager, a client shows nothing until the player turns it on.
    fn initial() -> Self {
        if file().is_some() {
            Self::Game
        } else {
            Self::Off
        }
    }
}

/// None where there is no Discord program to talk to, and without a connection manager.
pub fn file() -> Option<PathBuf> {
    if cfg!(any(target_os = "android", target_os = "emscripten")) {
        return None;
    }
    #[cfg(test)]
    return tests::FILE_HERE
        .take()
        .inspect(|path| tests::FILE_HERE.set(Some(path.clone())));
    #[cfg(not(test))]
    std::env::var_os(FILE).map(Into::into)
}

/// A choice is there, but not one that this M*st can read.
struct Unreadable;

/// None until the player has chosen, or said yes to the note.
fn shared() -> Result<Option<Mode>, Unreadable> {
    let Some(path) = file() else { return Ok(None) };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Unreadable),
    };
    let known = Mode::ALL.into_iter().find(|(_, name)| *name == text.trim_end());
    known.map(|(mode, _)| Some(mode)).ok_or(Unreadable)
}

#[derive(Clone, Default, PartialEq)]
struct Fields {
    app: Option<u64>,
    details: String,
    state: String,
    large_image: String,
    large_text: String,
    small_image: String,
    small_text: String,
    times: (i32, i32),
    party: (i32, i32),
}

impl Fields {
    /// These fields, and those of `other` where these are not set.
    fn or(&self, other: &Self) -> Self {
        let text = |a: &String, b: &String| if a.is_empty() { b.clone() } else { a.clone() };
        let pair = |a: (i32, i32), b| if a == (0, 0) { b } else { a };
        Self {
            app: self.app.or(other.app),
            details: text(&self.details, &other.details),
            state: text(&self.state, &other.state),
            large_image: text(&self.large_image, &other.large_image),
            large_text: text(&self.large_text, &other.large_text),
            small_image: text(&self.small_image, &other.small_image),
            small_text: text(&self.small_text, &other.small_text),
            times: pair(self.times, other.times),
            party: pair(self.party, other.party),
        }
    }
}

#[derive(Clone, PartialEq)]
struct Activity {
    mode: Mode,
    /// What the file for all games said when it was last read.
    shared: Option<Mode>,
    /// The player chose `mode` for this game only, or it could not be saved.
    /// It holds until the game closes.
    own: bool,
    /// The launch option outranks Preferences for this run.
    launch_id: Option<u64>,
    /// The player's own application ID.
    own_id: Option<u64>,
    mist_id: Option<u64>,
    /// When this connection began, in Unix time.
    since: i32,
    script: Fields,
    /// What the game sent on this connection.
    game: Fields,
    /// Discord has taken the status at least once.
    reached: bool,
}

impl Activity {
    /// Whether the game and its scripts may set anything.
    fn open(&self) -> bool {
        self.launch_id.is_some() || self.mode == Mode::Game
    }

    fn set(&self) -> Fields {
        if self.open() {
            self.script.or(&self.game)
        } else {
            Fields::default()
        }
    }

    /// The application and fields to show. None shows nothing.
    fn card(&self) -> Option<(u64, Fields)> {
        if !self.open() && self.mode == Mode::Off {
            return None;
        }
        let mut card = self.set();
        let id = card.app.or(self.launch_id).or(self.own_id).or(self.mist_id)?;
        if Some(id) == self.mist_id {
            // Picture names belong to an application, and M*st has only its own picture.
            card.large_image = MIST_IMAGE.into();
            card.small_image.clear();
            card.small_text.clear();
        } else if card.large_image.is_empty() && self.game.app == Some(id) {
            card.large_image = "server-icon".into();
        }
        if card.times == (0, 0) {
            card.times.0 = self.since;
        }
        Some((id, card))
    }

    fn choose(&mut self, mode: Mode) {
        self.mode = mode;
        if !self.open() {
            self.clear();
        }
    }

    fn clear(&mut self) {
        self.script = Fields::default();
        self.game = Fields::default();
    }
}

/// Follows the file, which another open game may have changed.
fn follow(activity: &watch::Sender<Activity>) {
    let Ok(now) = shared() else { return };
    change(activity, |data| {
        if now != data.shared {
            data.shared = now;
            if let Some(mode) = now.filter(|_| !data.own) {
                data.choose(mode);
            }
        }
    });
}

fn change(activity: &watch::Sender<Activity>, change: impl FnOnce(&mut Activity)) {
    activity.send_if_modified(|data| {
        let before = data.clone();
        change(data);
        *data != before
    });
}

struct Settings {
    activity: watch::Sender<Activity>,
    invite: Option<(String, String)>,
    /// From the game. A script's invite takes its place.
    game_invite: Option<(String, String)>,
    /// The game was told on this connection that M*st can show what it sends.
    asked: bool,
}
type Shared = Rc<RefCell<Settings>>;

fn state(session: &Session) -> Option<Shared> {
    session.lua.app_data_ref::<Shared>().map(|state| state.clone())
}

pub fn id(raw: &str) -> Option<u64> {
    raw.trim().parse::<u64>().ok().filter(|v| *v > 0)
}

pub fn register(session: &Session, launch_id: Option<u64>) -> mlua::Result<()> {
    let (saved, own_id) = crate::display::discord(session);
    let (mode, shared) = match shared() {
        Ok(shared) => (shared.or(saved).unwrap_or_else(Mode::initial), shared),
        // It may say "nothing".
        Err(Unreadable) => (Mode::Off, None),
    };
    let activity = Activity {
        mode,
        shared,
        own: false,
        launch_id,
        own_id,
        mist_id: MIST_ID,
        since: 0,
        script: Fields::default(),
        game: Fields::default(),
        reached: false,
    };
    let state = Rc::new(RefCell::new(Settings {
        activity: watch::channel(activity).0,
        invite: None,
        game_invite: None,
        asked: false,
    }));
    let r = Registrar::new(&session.lua)?;
    for name in [
        "setDiscordApplicationID",
        "usingMudletsDiscordID",
        "setDiscordGame",
        "setDiscordGameUrl",
        "setDiscordDetail",
        "setDiscordState",
        "getDiscordDetail",
        "getDiscordState",
        "setDiscordLargeIcon",
        "setDiscordSmallIcon",
        "getDiscordLargeIcon",
        "getDiscordSmallIcon",
        "setDiscordLargeIconText",
        "setDiscordSmallIconText",
        "getDiscordLargeIconText",
        "getDiscordSmallIconText",
        "setDiscordParty",
        "getDiscordParty",
        "setDiscordElapsedStartTime",
        "setDiscordRemainingEndTime",
        "getDiscordTimeStamps",
        "resetDiscordData",
    ] {
        r.add(name, &state, api)?;
    }
    session.lua.set_app_data(state);
    Ok(())
}

pub fn mode(session: &Session) -> Option<Mode> {
    Some(state(session)?.borrow().activity.borrow().mode)
}

/// A reloaded profile keeps what the player chose for this game only.
pub fn carry(old: &Session, new: &Session) {
    let (Some(old), Some(new)) = (state(old), state(new)) else {
        return;
    };
    let old = old.borrow();
    let old = old.activity.borrow();
    if old.own {
        change(&new.borrow().activity, |data| {
            data.choose(old.mode);
            data.own = true;
        });
    }
}

/// Applies the Preferences choice at once. Turning it off clears the shown activity.
pub fn configure(session: &Session, mode: Option<Mode>, own_id: Option<u64>) {
    if let Some(state) = state(session) {
        change(&state.borrow().activity, |data| {
            data.own_id = own_id;
            let mode = mode.unwrap_or_else(Mode::initial);
            data.own |= mode != data.mode;
            data.choose(mode);
        });
    }
}

/// Saves the choice for all games, if the player made one. What merely shows here may be a
/// default, or older than what another open game has saved.
pub fn share(session: &Session, mode: Mode) {
    let chosen = state(session).is_some_and(|state| {
        let state = state.borrow();
        let data = state.activity.borrow();
        data.own || mode != data.mode
    });
    // The profile's own choice is older than the file and moves into it.
    if chosen || (mode != Mode::initial() && matches!(shared(), Ok(None))) {
        save(session, mode);
    }
}

fn save(session: &Session, mode: Mode) {
    let (Some(path), Some(state)) = (file(), state(session)) else {
        return;
    };
    let name = Mode::ALL.iter().find(|(m, _)| *m == mode).map_or("", |(_, name)| name);
    match crate::shared_reader::replace(&path, &format!("{name}\n")) {
        Ok(()) => change(&state.borrow().activity, |data| {
            data.shared = Some(mode);
            data.own = false;
            data.choose(mode);
        }),
        Err(error) => crate::attempts::notice(
            session,
            &format!(
                "M*st could not save your choice about Discord. It holds until you close this game.\nFile: {}\nReason: {error}\n",
                path.display()
            ),
        ),
    }
}

/// Whether to say that Discord shows M*st. Not before it really does.
/// None where M*st cannot reach a Discord program.
pub fn note_for_page(session: &Session) -> Option<bool> {
    (!cfg!(any(target_os = "android", target_os = "emscripten"))).then(|| note(session))
}

fn note(session: &Session) -> bool {
    !session.remote_echo
        && file().is_some()
        && state(session).is_some_and(|state| {
            let state = state.borrow();
            let data = state.activity.borrow();
            data.reached && !data.own && data.shared.is_none() && data.launch_id.is_none() && data.mode != Mode::Off
        })
}

pub fn answer(session: &Session, keep: bool) {
    let Some(state) = state(session) else { return };
    if keep {
        // Another open game may have been told "no" since the note came up.
        follow(&state.borrow().activity);
        if !note(session) {
            return;
        }
    } else if file().is_none() {
        return;
    }
    // If it cannot be saved, it holds here, and the note comes back with the next game.
    change(&state.borrow().activity, |data| {
        data.own = true;
        if !keep {
            data.choose(Mode::Off);
        }
    });
    let mode = state.borrow().activity.borrow().mode;
    save(session, mode);
}

/// None during hidden input.
pub fn invite(session: &Session) -> Option<(String, String)> {
    if session.remote_echo {
        return None;
    }
    let state = state(session)?;
    let state = state.borrow();
    state.invite.clone().or_else(|| state.game_invite.clone())
}

/// Clears the activity and invite, so that they do not follow to another server.
pub fn detach(session: &Session) {
    if let Some(state) = state(session) {
        let mut state = state.borrow_mut();
        state.invite = None;
        state.game_invite = None;
        change(&state.activity, Activity::clear);
    }
}

// The game loop owns this task. Closing the local IPC stream also drops
// presence on connection loss, before any backoff or server change.
pub fn start(session: &Session, connected_at: Instant) -> Option<tokio::task::JoinHandle<()>> {
    let state = state(session)?;
    let mut state = state.borrow_mut();
    state.asked = false;
    state.game_invite = None;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    change(&state.activity, |data| {
        data.game = Fields::default();
        data.since = now.saturating_sub(connected_at.elapsed()).as_secs() as i32;
    });
    Some(tokio::spawn(ipc::run(state.activity.clone())))
}

/// Tells the game whether M*st shows what it sends, and takes what it sent.
pub fn update(session: &Session) {
    let sent = session.discord.take();
    let Some(state) = state(session) else { return };
    let mut state = state.borrow_mut();
    let wanted = state.activity.borrow().open();
    let mut automation = session.profile.automation.borrow_mut();
    if automation.connected && automation.gmcp_enabled && wanted != state.asked {
        state.asked = wanted;
        let messages: &[&str] = if wanted {
            &[
                "Core.Supports.Add [\"External.Discord 1\"]",
                "External.Discord.Hello",
                "External.Discord.Get",
            ]
        } else {
            &["Core.Supports.Remove [\"External.Discord\"]"]
        };
        for message in messages {
            let packet = [b"\xff\xfa\xc9", message.as_bytes(), b"\xff\xf0"].concat();
            automation.outbox.push(Outgoing::Gmcp(packet));
        }
    }
    if !wanted {
        state.game_invite = None;
    } else if !sent.is_empty() {
        let (host, port) = automation.server.clone();
        if let Some(url) = sent.get("inviteurl").and_then(Value::as_str) {
            let name = sent.get("game").and_then(words).unwrap_or_default();
            state.game_invite = invitation(url, &name);
        }
        change(&state.activity, |data| take(data, &sent, &host, port));
    }
}

/// A text as Discord takes it. An empty one clears the field.
fn words(value: &Value) -> Option<String> {
    let text = value.as_str().unwrap_or_default().trim();
    if text.chars().any(mud_core::hidden) {
        return None;
    }
    let text = &text[..text.floor_char_boundary(MAX_TEXT)];
    Some(if text.encode_utf16().count() == 1 { "" } else { text }.to_owned())
}

fn take(data: &mut Activity, sent: &discord_data::Fields, host: &str, port: u16) {
    let number = |key: &str| {
        let value = sent.get(key)?;
        let n = value.as_f64().or_else(|| value.as_str()?.trim().parse().ok())?;
        (0.0..=i32::MAX as f64).contains(&n).then_some(n as i32)
    };
    let game = &mut data.game;
    if let Some(value) = sent.get("applicationid") {
        let text = value.as_str().map(str::to_owned).unwrap_or_else(|| value.to_string());
        // Mudlet's own ID means that the game has none.
        game.app = id(&text).filter(|id| *id != MUDLET_ID);
    }
    if let Some(name) = sent.get("game").and_then(words) {
        // With the game's own application, Discord shows that name already.
        let named = game.app.is_none() && !name.is_empty();
        game.details = if named {
            words(&format!("Playing {name}").into()).unwrap_or_default()
        } else {
            String::new()
        };
        // An address of the player's own network is of no use to others.
        // The last part of a name never starts with a digit, that of an IPv4 address always does,
        // also when it is short ("127.1").
        let last = host.trim_end_matches('.').rsplit_once('.').map(|(_, last)| last);
        let public = last.is_some_and(|last| !last.starts_with(|c: char| c.is_ascii_digit()));
        game.large_text = if public && !name.is_empty() {
            words(&format!("{name} at {host}:{port}").into()).unwrap_or_default()
        } else {
            name
        };
    }
    for (key, field) in [
        ("details", &mut game.details),
        ("state", &mut game.state),
        ("largeimage", &mut game.large_image),
        ("largeimagetext", &mut game.large_text),
        ("smallimage", &mut game.small_image),
        ("smallimagetext", &mut game.small_text),
    ] {
        let value = sent.get(key).map(|v| v.get(0).unwrap_or(v));
        if let Some(text) = value.and_then(words) {
            *field = if key.ends_with("image") {
                text.to_lowercase()
            } else {
                text
            };
        }
    }
    if let Some(end) = number("endtime") {
        game.times = (0, end);
    } else if let Some(start) = number("starttime") {
        game.times = (start, 0);
    }
    match (number("partysize"), number("partymax")) {
        (None, None) => {
            if ["partysize", "partymax"]
                .iter()
                .any(|key| sent.get(*key).is_some_and(Value::is_null))
            {
                game.party = (0, 0);
            }
        }
        (size, max) => {
            let size = size.unwrap_or(game.party.0);
            let max = max.unwrap_or(game.party.1).max(size);
            game.party = (size, max);
        }
    }
}

fn invitation(raw: &str, game: &str) -> Option<(String, String)> {
    let url = reqwest::Url::parse(raw.trim()).ok()?;
    if raw.len() > 1024
        || url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let code = match url.host_str()? {
        "discord.gg" => url.path().strip_prefix('/'),
        "discord.com" | "discordapp.com" => url.path().strip_prefix("/invite/"),
        _ => None,
    }?;
    (!code.is_empty()
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')))
    .then(|| (url.to_string(), game.trim().to_owned()))
}

fn api(lua: &Lua, s: &mut Settings, a: &Args) -> Ret {
    // This is a local shortcut, independent of published Rich Presence.
    if a.func() == "setDiscordGameUrl" {
        let raw = if a.is_empty() {
            String::new()
        } else {
            a.string(1, "url")?
        };
        let game = if a.len() > 1 {
            a.string(2, "game name")?
        } else {
            String::new()
        };
        if raw.trim().is_empty() {
            s.invite = None;
        } else {
            if game.len() > 128 {
                return warn(lua, "expected a short game name");
            }
            let Some(invite) = invitation(&raw, &game) else {
                return warn(lua, "expected an HTTPS Discord invite link");
            };
            s.invite = Some(invite);
        }
        return ret(lua, true);
    }
    let (before, shown, id) = {
        let activity = s.activity.borrow();
        if !activity.open() {
            return warn(lua, "Discord is disabled in settings");
        }
        (
            activity.script.clone(),
            activity.set(),
            activity.card().map(|(id, _)| id),
        )
    };
    let mut data = before.clone();
    match a.func() {
        "usingMudletsDiscordID" => return ret(lua, id == Some(MUDLET_ID)),
        "getDiscordParty" => return ret(lua, shown.party),
        "getDiscordTimeStamps" => return ret(lua, shown.times),
        "getDiscordDetail" => return ret(lua, shown.details),
        "getDiscordState" => return ret(lua, shown.state),
        "getDiscordLargeIcon" => return ret(lua, shown.large_image),
        "getDiscordSmallIcon" => return ret(lua, shown.small_image),
        "getDiscordLargeIconText" => return ret(lua, shown.large_text),
        "getDiscordSmallIconText" => return ret(lua, shown.small_text),
        "resetDiscordData" => {
            change(&s.activity, Activity::clear);
            return ret(lua, true);
        }
        "setDiscordApplicationID" => {
            let value = if a.is_empty() {
                String::new()
            } else {
                a.string(1, "Discord application ID")?
            };
            data.app = if value.trim().is_empty() {
                None
            } else if let Some(app) = self::id(&value) {
                Some(app)
            } else {
                return warn(lua, "expected a positive decimal Discord application ID");
            };
        }
        "setDiscordParty" => {
            let size = a.int(1, "current party size")?;
            let max = if a.len() > 1 {
                a.int_optional(2, "party maximum size")?
            } else {
                shown.party.1.max(size)
            };
            if size < 0 || max < 0 {
                return warn(lua, "party size and maximum must be nonnegative");
            }
            data.party = if max == 0 { (0, 0) } else { (size, max.max(size)) };
        }
        "setDiscordElapsedStartTime" | "setDiscordRemainingEndTime" => {
            let value = a.int(1, "epoch time")?;
            if value < 0 {
                return warn(lua, "timestamp must be nonnegative");
            }
            data.times = if a.func() == "setDiscordElapsedStartTime" {
                (value, 0)
            } else {
                (0, value)
            };
        }
        func => {
            let icon = func.ends_with("Icon");
            let game = func == "setDiscordGame";
            let text = a.string(
                1,
                if icon {
                    "key"
                } else if game {
                    "game name"
                } else {
                    "text"
                },
            )?;
            if !icon && !game && text.encode_utf16().count() == 1 {
                return warn(lua, "text of length 1 not allowed by Discord");
            }
            if text.len() > MAX_TEXT
                || text.chars().any(char::is_control)
                || (game && text.len() > 120)
                || ((icon || game) && text.to_lowercase().len() > MAX_TEXT)
            {
                return warn(lua, "invalid or oversized Discord text");
            }
            match func {
                "setDiscordGame" => {
                    data.details = format!("Playing {text}");
                    data.large_image = text.to_lowercase();
                }
                "setDiscordDetail" => data.details = text,
                "setDiscordState" => data.state = text,
                "setDiscordLargeIcon" => data.large_image = text.to_lowercase(),
                "setDiscordSmallIcon" => data.small_image = text.to_lowercase(),
                "setDiscordLargeIconText" => data.large_text = text,
                "setDiscordSmallIconText" => data.small_text = text,
                _ => unreachable!(),
            }
        }
    }
    if data != before {
        change(&s.activity, |activity| activity.script = data);
    }
    ret(lua, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    thread_local! {
        /// Stands in for the variable, which all tests would share.
        pub(super) static FILE_HERE: std::cell::Cell<Option<PathBuf>> = const { std::cell::Cell::new(None) };
    }

    pub(super) fn test_activity(mode: Mode) -> Activity {
        Activity {
            mode,
            shared: None,
            own: false,
            launch_id: None,
            own_id: None,
            mist_id: Some(7),
            since: 50,
            script: Fields::default(),
            game: Fields::default(),
            reached: false,
        }
    }

    fn id_of(s: &Session) -> Option<u64> {
        state(s).unwrap().borrow().activity.borrow().card().map(|(id, _)| id)
    }

    fn sent(text: &str) -> discord_data::Fields {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn mist_and_the_time_show_and_nothing_else_unless_allowed() {
        let mut data = test_activity(Mode::Off);
        data.script.state = "Pier".into();
        data.game.details = "Playing Quay".into();
        data.game.app = Some(9);
        assert!(data.card().is_none());
        data.mode = Mode::App;
        let plain = Fields {
            large_image: MIST_IMAGE.into(),
            times: (50, 0),
            ..Fields::default()
        };
        assert!(data.card() == Some((7, plain.clone())));
        data.choose(Mode::App);
        assert!(data.script == Fields::default() && data.game == Fields::default());
        data.mode = Mode::Game;
        assert!(data.card() == Some((7, plain)));
        data.mist_id = None;
        assert!(data.card().is_none());
    }

    #[test]
    fn a_game_sets_its_fields_and_scripts_outrank_it() {
        let mut data = test_activity(Mode::Game);
        let all = r#"{"game":"Quay","state":"Pier","largeimage":["HARBOUR"],"smallimage":"Gull",
            "starttime":"60","partysize":2,"partymax":4}"#;
        take(&mut data, &sent(all), "quay.example", 4000);
        let (id, card) = data.card().unwrap();
        assert_eq!((id, &*card.details, &*card.state), (7, "Playing Quay", "Pier"));
        // M*st's application has no pictures of games.
        assert_eq!((&*card.large_image, &*card.small_image), (MIST_IMAGE, ""));
        assert_eq!(card.large_text, "Quay at quay.example:4000");
        assert_eq!((card.times, card.party), ((60, 0), (2, 4)));
        data.script.state = "Mole".into();
        assert_eq!(data.card().unwrap().1.state, "Mole");

        take(
            &mut data,
            &sent(r#"{"applicationid":"9","game":"Quay"}"#),
            "10.0.0.2",
            4000,
        );
        let (id, card) = data.card().unwrap();
        assert_eq!((id, &*card.details, &*card.large_text), (9, "", "Quay"));
        assert_eq!((&*card.large_image, &*card.small_image), ("harbour", "gull"));
        take(
            &mut data,
            &sent(r#"{"largeimage":"","partymax":null,"endtime":90}"#),
            "a",
            1,
        );
        let (_, card) = data.card().unwrap();
        assert_eq!(
            (&*card.large_image, card.party, card.times),
            ("server-icon", (0, 0), (0, 90))
        );
        take(&mut data, &sent(&format!(r#"{{"applicationid":{MUDLET_ID}}}"#)), "a", 1);
        assert_eq!(data.card().unwrap().0, 7);
    }

    #[test]
    fn texts_from_a_game_are_cut_or_refused() {
        let mut data = test_activity(Mode::Game);
        take(&mut data, &sent(r#"{"state":"Pier","details":"Fishing"}"#), "a", 1);
        take(
            &mut data,
            &sent(r#"{"state":"a\u202eb","details":"x","starttime":-4,"partysize":-1}"#),
            "a",
            1,
        );
        assert_eq!((&*data.game.state, &*data.game.details), ("Pier", ""));
        assert_eq!((data.game.times, data.game.party), ((0, 0), (0, 0)));
        take(&mut data, &sent(r#"{"state":"a\nb"}"#), "a", 1);
        assert_eq!(data.game.state, "Pier");
        let long = "é".repeat(100);
        take(&mut data, &sent(&json!({"state":long}).to_string()), "a", 1);
        assert_eq!(data.game.state, "é".repeat(64));
    }

    #[test]
    fn the_game_is_asked_once_and_told_when_it_ends() {
        let s = Session::new("demo", ".".as_ref()).unwrap();
        register(&s, None).unwrap();
        {
            let mut automation = s.profile.automation.borrow_mut();
            automation.connected = true;
            automation.gmcp_enabled = true;
        }
        let asked = || {
            update(&s);
            let mut automation = s.profile.automation.borrow_mut();
            let sent = std::mem::take(&mut automation.outbox);
            sent.into_iter()
                .map(|m| match m {
                    Outgoing::Gmcp(data) => String::from_utf8_lossy(&data[3..data.len() - 2]).into_owned(),
                    _ => panic!("not GMCP"),
                })
                .collect::<Vec<_>>()
        };
        let from_game = |text: &str| *s.discord.borrow_mut() = sent(text);
        from_game(r#"{"state":"Pier","inviteurl":"https://discord.gg/abc"}"#);
        assert!(asked().is_empty() && invite(&s).is_none());
        configure(&s, Some(Mode::App), None);
        assert!(asked().is_empty());
        configure(&s, Some(Mode::Game), None);
        let hello = [
            r#"Core.Supports.Add ["External.Discord 1"]"#,
            "External.Discord.Hello",
            "External.Discord.Get",
        ];
        assert_eq!(asked(), hello);
        assert!(asked().is_empty());
        from_game(r#"{"state":"Pier","inviteurl":"https://discord.gg/abc"}"#);
        update(&s);
        assert_eq!(invite(&s), Some(("https://discord.gg/abc".into(), String::new())));
        s.lua.load("assert(getDiscordState() == 'Pier')").exec().unwrap();
        configure(&s, Some(Mode::Off), None);
        assert_eq!(asked(), [r#"Core.Supports.Remove ["External.Discord"]"#]);
        assert!(invite(&s).is_none());
        configure(&s, Some(Mode::Game), None);
        s.lua.load("assert(getDiscordState() == '')").exec().unwrap();
    }

    #[test]
    fn nobody_is_told_twice_and_every_open_game_follows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("discord-status");
        FILE_HERE.set(Some(path.clone()));
        let open = || {
            let s = Session::new("demo", dir.path()).unwrap();
            register(&s, None).unwrap();
            s
        };
        let reach = |s: &Session| {
            state(s)
                .unwrap()
                .borrow()
                .activity
                .send_modify(|data| data.reached = true)
        };
        let look = |s: &Session| follow(&state(s).unwrap().borrow().activity);
        let saved = || shared().ok().unwrap();
        let (mut one, two) = (open(), open());
        assert_eq!(mode(&one), Some(Mode::Game));
        assert!(!note(&one));
        answer(&one, true);
        assert!(!path.exists());
        reach(&one);
        reach(&two);
        one.remote_echo = true;
        assert!(!note(&one));
        one.remote_echo = false;
        assert!(note(&one) && note(&two));
        // An untouched default in Preferences is no answer.
        share(&one, Mode::Game);
        assert!(note(&one));
        answer(&one, true);
        look(&two);
        assert!(!note(&one) && !note(&two));
        assert_eq!(mode(&two), Some(Mode::Game));
        share(&one, Mode::App);
        // A try for this game only, which the same file must not undo.
        configure(&one, Some(Mode::Off), None);
        look(&one);
        look(&two);
        assert_eq!((mode(&one), mode(&two)), (Some(Mode::Off), Some(Mode::App)));
        assert_eq!(mode(&open()), Some(Mode::App));
        std::fs::remove_file(&path).unwrap();
        let three = open();
        reach(&three);
        answer(&three, false);
        assert_eq!((mode(&three), saved()), (Some(Mode::Off), Some(Mode::Off)));
        std::fs::remove_file(&path).unwrap();
        // Someone who starts M*st with --discord has already chosen.
        let chosen = Session::new("demo", dir.path()).unwrap();
        register(&chosen, Some(9)).unwrap();
        reach(&chosen);
        assert!(!note(&chosen));
    }

    fn temporary() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("discord-status");
        FILE_HERE.set(Some(path.clone()));
        (dir, path)
    }

    fn open(dir: &tempfile::TempDir) -> Session {
        let s = Session::new("demo", dir.path()).unwrap();
        register(&s, None).unwrap();
        state(&s)
            .unwrap()
            .borrow()
            .activity
            .send_modify(|data| data.reached = true);
        s
    }

    #[test]
    fn a_game_that_missed_the_choice_does_not_undo_it() {
        let (dir, path) = temporary();
        let says = || std::fs::read_to_string(&path).unwrap();
        let (one, two, three, four) = (open(&dir), open(&dir), open(&dir), open(&dir));
        answer(&one, false);
        // Other settings saved, with the old choice still in the form.
        share(&two, Mode::Game);
        configure(&two, Some(Mode::Game), None);
        assert_eq!(says(), "off\n");
        follow(&state(&two).unwrap().borrow().activity);
        assert_eq!(mode(&two), Some(Mode::Off));
        answer(&three, true);
        assert_eq!((says().as_str(), mode(&three)), ("off\n", Some(Mode::Off)));
        // "Turn it off" counts even when another game has just said yes.
        std::fs::write(&path, "game\n").unwrap();
        follow(&state(&four).unwrap().borrow().activity);
        answer(&four, false);
        assert_eq!((says().as_str(), mode(&four)), ("off\n", Some(Mode::Off)));
        // A choice is saved, also one that was tried for this game first.
        share(&four, Mode::App);
        assert_eq!((says().as_str(), mode(&four)), ("app\n", Some(Mode::App)));
        configure(&four, Some(Mode::Game), None);
        assert_eq!(says(), "app\n");
        share(&four, Mode::Game);
        assert_eq!(says(), "game\n");
        std::fs::write(&path, "off\n").unwrap();
        follow(&state(&four).unwrap().borrow().activity);
        assert_eq!(mode(&four), Some(Mode::Off));
    }

    #[test]
    fn the_profiles_own_choice_moves_to_the_file_for_all() {
        let (dir, path) = temporary();
        let s = open(&dir);
        state(&s)
            .unwrap()
            .borrow()
            .activity
            .send_modify(|data| data.mode = Mode::Off);
        share(&s, Mode::Off);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "off\n");
    }

    #[test]
    fn a_choice_for_one_game_holds_until_it_closes() {
        let (dir, path) = temporary();
        std::fs::write(&path, "game\n").unwrap();
        let s = open(&dir);
        configure(&s, Some(Mode::Off), None);
        std::fs::write(&path, "app\n").unwrap();
        follow(&state(&s).unwrap().borrow().activity);
        assert_eq!(mode(&s), Some(Mode::Off));
        let (reloaded, untouched) = (open(&dir), open(&dir));
        carry(&s, &reloaded);
        carry(&untouched, &untouched);
        follow(&state(&reloaded).unwrap().borrow().activity);
        assert_eq!((mode(&reloaded), mode(&untouched)), (Some(Mode::Off), Some(Mode::App)));
    }

    #[tokio::test]
    async fn a_reloaded_profile_keeps_the_choice_for_this_game() {
        let (dir, _) = temporary();
        let args = ["127.0.0.1", "23", "--web"].map(std::ffi::OsString::from);
        let mut options = crate::parse(args.into_iter()).unwrap().unwrap();
        options.home = dir.path().join("profile");
        let relay = crate::script_io::peers::Relay::new(false);
        let first = crate::prepare(&options, &relay, None).unwrap();
        configure(&first.session, Some(Mode::Off), None);
        let next = crate::prepare(&options, &relay, Some(&first.session)).unwrap();
        assert_eq!(mode(&next.session), Some(Mode::Off));
    }

    #[test]
    fn an_answer_that_cannot_be_saved_holds_here() {
        let (dir, _) = temporary();
        FILE_HERE.set(Some(dir.path().join("gone/discord-status")));
        for (keep, now) in [(true, Mode::Game), (false, Mode::Off)] {
            let s = open(&dir);
            assert!(note(&s));
            answer(&s, keep);
            // The next update reaches Discord.
            state(&s)
                .unwrap()
                .borrow()
                .activity
                .send_modify(|data| data.reached = true);
            assert!(!note(&s));
            assert_eq!(mode(&s), Some(now));
        }
        assert!(note(&open(&dir)));
    }

    #[test]
    fn a_choice_that_cannot_be_read_shows_nothing_and_changes_nothing() {
        let (dir, path) = temporary();
        std::fs::write(&path, "game\n").unwrap();
        let s = open(&dir);
        std::fs::write(&path, "maybe\n").unwrap();
        follow(&state(&s).unwrap().borrow().activity);
        assert_eq!(mode(&s), Some(Mode::Game));
        let late = open(&dir);
        share(&late, Mode::Off);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "maybe\n");
        assert_eq!(mode(&late), Some(Mode::Off));
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert_eq!(mode(&open(&dir)), Some(Mode::Off));
    }

    #[test]
    fn only_the_name_of_a_server_is_shown() {
        for (host, shown) in [
            ("quay.example", true),
            ("quay4.example.", true),
            ("127.1", false),
            ("192.168.257", false),
            ("0x7f.0.0.1", false),
            ("10.0.0.0x2", false),
            ("10.0.0.2.", false),
            ("::ffff:10.0.0.2", false),
            ("fe80::1", false),
            ("quay", false),
        ] {
            let mut data = test_activity(Mode::Game);
            take(&mut data, &sent(r#"{"game":"Quay"}"#), host, 1);
            assert_eq!(data.game.large_text.contains(" at "), shown, "{host}");
        }
    }

    #[test]
    fn disabled_by_default_but_valid_invites_are_local() {
        let mut s = Session::new("demo", ".".as_ref()).unwrap();
        register(&s, None).unwrap();
        assert_eq!(mode(&s), Some(Mode::Off));
        s.lua
            .load(
                r#"
            local ok, err = setDiscordApplicationID("123")
            assert(ok == nil and err:find("disabled"))
            assert(setDiscordGame("demo") == nil and getDiscordDetail() == nil)
            assert(setDiscordGameUrl("https://discord.gg/abc-1", "Demo"))
            assert(setDiscordGameUrl("https://discord.gg.evil.example/abc") == nil)
            assert(setDiscordGameUrl("https://discord.gg/@bad") == nil)
            assert(setDiscordGameUrl("http://discord.gg/abc") == nil)
        "#,
            )
            .exec()
            .unwrap();
        assert_eq!(invite(&s), Some(("https://discord.gg/abc-1".into(), "Demo".into())));
        s.mark_remote_echo(true);
        assert_eq!(invite(&s), None);
        s.mark_remote_echo(false);
        s.lua.load("assert(setDiscordGameUrl())").exec().unwrap();
        assert_eq!(invite(&s), None);
    }

    #[test]
    fn presence_round_trip_without_starting_ipc() {
        let s = Session::new("demo", ".".as_ref()).unwrap();
        register(&s, Some(123)).unwrap();
        s.lua
            .load(
                r#"
            assert(not usingMudletsDiscordID())
            assert(setDiscordApplicationID("450571881909583884") and usingMudletsDiscordID())
            assert(setDiscordApplicationID("0") == nil and usingMudletsDiscordID())
            assert(setDiscordApplicationID() and not usingMudletsDiscordID())
            assert(setDiscordGame("Demo"))
            assert(getDiscordDetail() == "Playing Demo" and getDiscordLargeIcon() == "demo")
            assert(setDiscordDetail("Fishing") and setDiscordState("Afternoon"))
            assert(setDiscordDetail("a") == nil and setDiscordState(string.rep("!",129)) == nil)
            assert(getDiscordDetail() == "Fishing" and getDiscordState() == "Afternoon")
            assert(setDiscordSmallIcon("LOOP") and getDiscordSmallIcon() == "loop")
            assert(setDiscordLargeIcon("Main") and getDiscordLargeIcon() == "main")
            assert(setDiscordSmallIconText("Help") and getDiscordSmallIconText() == "Help")
            assert(setDiscordLargeIconText("Home") and getDiscordLargeIconText() == "Home")
            assert(setDiscordParty(3, 2))
            local n,m = getDiscordParty()
            assert(n == 3 and m == 3 and setDiscordParty(-1) == nil)
            assert(setDiscordParty(1))
            n,m = getDiscordParty()
            assert(n == 1 and m == 3)
            assert(setDiscordElapsedStartTime(123) and getDiscordTimeStamps() == 123)
            assert(setDiscordRemainingEndTime(456))
            local a,b = getDiscordTimeStamps()
            assert(a == 0 and b == 456)
            assert(resetDiscordData() and getDiscordState() == "" and getDiscordParty() == 0)
            assert(setDiscordGameUrl("https://discord.com/invite/demo") and setDiscordGame("Demo"))
        "#,
            )
            .exec()
            .unwrap();
        detach(&s);
        assert!(invite(&s).is_none());
        s.lua.load("assert(getDiscordDetail() == '')").exec().unwrap();
        assert_eq!(id_of(&s), Some(123));
    }

    #[test]
    fn preferences_switch_presence_while_connected() {
        let s = Session::new("demo", ".".as_ref()).unwrap();
        register(&s, None).unwrap();
        let run = |code: &str| s.lua.load(code).exec().unwrap();
        run("assert(setDiscordGame('Demo') == nil)");
        configure(&s, Some(Mode::Game), None);
        // A script can bring its own ID, so none is needed in Preferences.
        run("assert(setDiscordGame('Demo') and not usingMudletsDiscordID())");
        assert_eq!(id_of(&s), MIST_ID);
        run("assert(setDiscordApplicationID('77'))");
        assert_eq!(id_of(&s), Some(77));
        run("assert(setDiscordApplicationID())");
        configure(&s, Some(Mode::Game), Some(55));
        assert_eq!(id_of(&s), Some(55));
        run("assert(getDiscordDetail() == 'Playing Demo')");
        configure(&s, Some(Mode::Off), Some(55));
        run("assert(getDiscordDetail() == nil)");
        configure(&s, Some(Mode::Game), None);
        run("assert(getDiscordDetail() == '')");
    }

    #[test]
    fn launch_option_outranks_preferences() {
        let s = Session::new("demo", ".".as_ref()).unwrap();
        register(&s, Some(123)).unwrap();
        configure(&s, Some(Mode::Off), Some(55));
        s.lua.load("assert(setDiscordGame('Demo'))").exec().unwrap();
        assert_eq!(id_of(&s), Some(123));
    }
}
