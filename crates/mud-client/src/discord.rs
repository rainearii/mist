//! Mudlet TLuaInterpreterDiscord and Discord. Off until the
//! player turns it on in Preferences or passes an application ID at launch.
//! No game data is published automatically.
#[cfg_attr(target_os = "emscripten", path = "web/ipc.rs")]
mod ipc;

#[cfg(target_os = "emscripten")]
use crate::web::reqwest;
use crate::Session;
use mlua::Lua;
use mud_lua::{ret, warn, Args, Registrar, Ret};
use std::{cell::RefCell, rc::Rc};
use tokio::sync::watch;

const MUDLET_ID: u64 = 450571881909583884;

#[derive(Clone, Default, PartialEq)]
struct Activity {
    /// Off means nothing is published, whatever the other fields hold.
    enabled: bool,
    /// The player's application ID. A script's `app` takes its place.
    default_id: Option<u64>,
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

impl Activity {
    fn id(&self) -> Option<u64> {
        self.app.or(self.default_id)
    }

    /// Everything scripts set is dropped. The player's own choice stays.
    fn cleared(&self) -> Self {
        Self {
            enabled: self.enabled,
            default_id: self.default_id,
            ..Self::default()
        }
    }
}

struct Settings {
    /// From the launch option, which outranks Preferences for this run.
    launch_id: Option<u64>,
    activity: watch::Sender<Activity>,
    invite: Option<(String, String)>,
}
type Shared = Rc<RefCell<Settings>>;

pub fn id(raw: &str) -> Option<u64> {
    raw.trim().parse::<u64>().ok().filter(|v| *v > 0)
}

pub fn register(session: &Session, launch_id: Option<u64>) -> mlua::Result<()> {
    let (enabled, own_id) = crate::display::discord(session);
    let activity = Activity {
        enabled: enabled || launch_id.is_some(),
        default_id: launch_id.or(own_id),
        ..Activity::default()
    };
    let state = Rc::new(RefCell::new(Settings {
        launch_id,
        activity: watch::channel(activity).0,
        invite: None,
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

/// Applies the Preferences choice at once. Turning it off clears the shown activity.
pub fn configure(session: &Session, enabled: bool, own_id: Option<u64>) {
    if let Some(shared) = session.lua.app_data_ref::<Shared>() {
        let settings = shared.borrow();
        let launch_id = settings.launch_id;
        settings.activity.send_if_modified(|data| {
            let before = data.clone();
            data.enabled = enabled || launch_id.is_some();
            data.default_id = launch_id.or(own_id);
            if !data.enabled {
                *data = data.cleared();
            }
            *data != before
        });
    }
}

/// None during hidden input.
pub fn invite(session: &Session) -> Option<(String, String)> {
    if session.remote_echo {
        return None;
    }
    session.lua.app_data_ref::<Shared>()?.borrow().invite.clone()
}

/// Clears the activity and invite, so that they do not follow to another server.
pub fn detach(session: &Session) {
    if let Some(shared) = session.lua.app_data_ref::<Shared>() {
        let mut settings = shared.borrow_mut();
        settings.invite = None;
        settings.activity.send_modify(|data| *data = data.cleared());
    }
}

// The game loop owns this task. Closing the local IPC stream also drops
// presence on connection loss, before any backoff or server change. It idles
// without opening a socket until presence is on and a script sets something.
pub fn start(session: &Session) -> Option<tokio::task::JoinHandle<()>> {
    let shared = session.lua.app_data_ref::<Shared>()?;
    let settings = shared.borrow();
    Some(tokio::spawn(ipc::run(settings.activity.subscribe())))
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
            let Ok(url) = reqwest::Url::parse(raw.trim()) else {
                return warn(lua, "expected a Discord invite URL");
            };
            if raw.len() > 1024
                || game.len() > 128
                || url.scheme() != "https"
                || !url.username().is_empty()
                || url.password().is_some()
                || url.port().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
            {
                return warn(lua, "expected an HTTPS Discord invite URL and a short game name");
            }
            let code = match url.host_str() {
                Some("discord.gg") => url.path().strip_prefix('/'),
                Some("discord.com" | "discordapp.com") => url.path().strip_prefix("/invite/"),
                _ => None,
            };
            if !code.is_some_and(|c| {
                !c.is_empty() && c.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            }) {
                return warn(lua, "expected a Discord invite link");
            }
            s.invite = Some((url.to_string(), game.trim().to_owned()));
        }
        return ret(lua, true);
    }
    let mut data = s.activity.borrow().clone();
    if !data.enabled {
        return warn(lua, "Discord is disabled in settings");
    }
    match a.func() {
        "usingMudletsDiscordID" => return ret(lua, data.id() == Some(MUDLET_ID)),
        "getDiscordParty" => return ret(lua, data.party),
        "getDiscordTimeStamps" => return ret(lua, data.times),
        "getDiscordDetail" => return ret(lua, data.details),
        "getDiscordState" => return ret(lua, data.state),
        "getDiscordLargeIcon" => return ret(lua, data.large_image),
        "getDiscordSmallIcon" => return ret(lua, data.small_image),
        "getDiscordLargeIconText" => return ret(lua, data.large_text),
        "getDiscordSmallIconText" => return ret(lua, data.small_text),
        "resetDiscordData" => data = data.cleared(),
        "setDiscordApplicationID" => {
            let value = if a.is_empty() {
                String::new()
            } else {
                a.string(1, "Discord application ID")?
            };
            data.app = if value.trim().is_empty() {
                None
            } else if let Some(app) = id(&value) {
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
                data.party.1.max(size)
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
            if text.len() > 128
                || text.chars().any(char::is_control)
                || (game && text.len() > 120)
                || ((icon || game) && text.to_lowercase().len() > 128)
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
    if *s.activity.borrow() != data {
        s.activity.send_replace(data);
    }
    ret(lua, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_by_default_but_valid_invites_are_local() {
        let mut s = Session::new("demo", ".".as_ref()).unwrap();
        register(&s, None).unwrap();
        assert!(
            !s.lua
                .app_data_ref::<Shared>()
                .unwrap()
                .borrow()
                .activity
                .borrow()
                .enabled
        );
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
        let shared = s.lua.app_data_ref::<Shared>().unwrap().clone();
        let kept = Activity {
            enabled: true,
            default_id: Some(123),
            ..Activity::default()
        };
        assert!(*shared.borrow().activity.borrow() == kept);
    }

    #[test]
    fn preferences_switch_presence_while_connected() {
        let s = Session::new("demo", ".".as_ref()).unwrap();
        register(&s, None).unwrap();
        let shared = s.lua.app_data_ref::<Shared>().unwrap().clone();
        let run = |code: &str| s.lua.load(code).exec().unwrap();
        run("assert(setDiscordGame('Demo') == nil)");
        configure(&s, true, None);
        // A script can bring its own ID, so none is needed in Preferences.
        run("assert(setDiscordGame('Demo') and not usingMudletsDiscordID())");
        assert_eq!(shared.borrow().activity.borrow().id(), None);
        run("assert(setDiscordApplicationID('77'))");
        assert_eq!(shared.borrow().activity.borrow().id(), Some(77));
        run("assert(setDiscordApplicationID())");
        configure(&s, true, Some(55));
        assert_eq!(shared.borrow().activity.borrow().id(), Some(55));
        assert_eq!(shared.borrow().activity.borrow().details, "Playing Demo");
        configure(&s, false, Some(55));
        assert_eq!(shared.borrow().activity.borrow().details, "");
        run("assert(getDiscordDetail() == nil)");
    }

    #[test]
    fn launch_option_outranks_preferences() {
        let s = Session::new("demo", ".".as_ref()).unwrap();
        register(&s, Some(123)).unwrap();
        configure(&s, false, Some(55));
        s.lua.load("assert(setDiscordGame('Demo'))").exec().unwrap();
        let shared = s.lua.app_data_ref::<Shared>().unwrap().clone();
        assert_eq!(shared.borrow().activity.borrow().id(), Some(123));
    }
}
