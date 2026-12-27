//! Mudlet TLuaInterpreterUI focus and alerts, TLuaInterpreter notifications.
//! Keep message bodies inside the authenticated view, off desktop lock screens.
use crate::Session;
use mud_lua::{ret, warn, Registrar};
use serde::Serialize;
use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[derive(Default, Clone, Serialize)]
pub struct View {
    alert: Option<u64>,
    unread: bool,
    notices: Vec<(u64, String, String, u64)>,
}

struct Attention {
    graphical: bool,
    focused: bool,
    next: u64,
    revision: u64,
    view: View,
    lost: bool,
    /// Lost, and Mist waited to try again, so the player may be elsewhere.
    away: bool,
    /// When a returned game has held for long enough to tell the player.
    back: Option<u64>,
    /// The player has not looked at Mist since the last such alert.
    told: bool,
}
type Shared = Rc<RefCell<Attention>>;

impl Attention {
    fn notify(&mut self, title: String, message: String, expiry: u64) {
        if self.view.notices.len() == 4 {
            self.view.notices.remove(0);
        }
        self.view.notices.push((self.next, title, message, expiry));
        self.next += 1;
    }
}

pub fn register(s: &Session, graphical: bool) -> mlua::Result<()> {
    s.profile.windows.borrow_mut().headless = !graphical;
    let shared = Rc::new(RefCell::new(Attention {
        graphical,
        focused: false,
        next: 1,
        revision: s.incoming_revision,
        view: View::default(),
        lost: false,
        away: false,
        back: None,
        told: false,
    }));
    let r = Registrar::new(&s.lua)?;
    r.add("hasFocus", &shared, |lua, state, _| ret(lua, state.focused))?;
    r.add("alert", &shared, |lua, state, a| {
        let seconds = if a.is_empty() {
            0.0
        } else {
            a.number(1, "alert duration in seconds")?
        };
        if !seconds.is_finite() || seconds < 0.0 {
            return Err(a.raise("duration, in seconds, is optional but if given must be zero or greater."));
        }
        if state.graphical && !state.focused {
            let duration = (seconds.min(86400.) * 1000.).round() as u64;
            state.view.alert = Some(if duration == 0 { 0 } else { now() + duration });
        }
        ret(lua, ())
    })?;
    r.add("showNotification", &shared, |lua, state, a| {
        let title = a.string(1, "title")?;
        let message = if a.len() >= 2 {
            a.string(2, "message")?
        } else {
            title.clone()
        };
        let seconds = if a.len() >= 3 {
            a.number(3, "expiration time in seconds")?
        } else {
            5.0
        };
        if !seconds.is_finite() || title.len() > 512 || message.len() > 4096 {
            return warn(lua, "invalid duration or oversized notification");
        }
        if !state.graphical {
            return warn(lua, "the profile has no main window");
        }
        let expiry = now() + (seconds.clamp(1., 86400.) * 1000.).round() as u64;
        state.notify(title, message, expiry);
        ret(lua, true)
    })?;
    s.lua.set_app_data(shared);
    Ok(())
}

pub fn focus(s: &Session, focused: bool) {
    if let Some(shared) = s.lua.app_data_ref::<Shared>() {
        let mut state = shared.borrow_mut();
        state.focused = focused;
        if focused {
            state.told = false;
            state.view.alert = None;
            state.view.unread = false;
            state.revision = s.incoming_revision;
        }
    }
}

/// A server that drops again at once must not alert each time. This is as long
/// as a connection has to last to earn new retries.
const HELD: u64 = 5000;
/// The card waits for the player to come back.
const CARD: u64 = 600_000;

/// The connection is over. `lost` when nobody here asked for that.
pub fn ended(s: &Session, lost: bool) {
    if let Some(shared) = s.lua.app_data_ref::<Shared>() {
        let mut state = shared.borrow_mut();
        (state.lost, state.away, state.back) = (lost, false, None);
    }
}

/// Mist waits to dial a lost game again by itself, or the player has asked for
/// it just now and so is looking.
pub fn retrying(s: &Session, by_itself: bool) {
    if let Some(shared) = s.lua.app_data_ref::<Shared>() {
        let mut state = shared.borrow_mut();
        state.away = state.lost && by_itself;
    }
}

pub fn returned(s: &Session) {
    if let Some(shared) = s.lua.app_data_ref::<Shared>() {
        let mut state = shared.borrow_mut();
        state.back = std::mem::take(&mut state.away).then(|| now() + HELD);
    }
}

/// Until the alert is due. A quiet game gives no other reason to publish.
pub fn wait(s: &Session) -> Option<Duration> {
    let back = s.lua.app_data_ref::<Shared>()?.borrow().back?;
    Some(Duration::from_millis(back.saturating_sub(now())))
}

pub fn snapshot(s: &Session) -> Option<View> {
    let shared = s.lua.app_data_ref::<Shared>()?;
    let mut state = shared.borrow_mut();
    let changed = state.revision != s.incoming_revision;
    state.revision = s.incoming_revision;
    if state.focused || s.remote_echo || s.profile.config.borrow().switch("alertOnNewData") != Some(true) {
        state.view.unread = false;
    } else if changed {
        state.view.unread = true;
    }
    let time = now();
    if state.back.is_some_and(|due| due <= time) {
        state.back = None;
        if !state.focused && !state.told {
            state.told = true;
            state.view.alert = Some(0);
            state.notify("Connected again".into(), "The game is back.".into(), time + CARD);
        }
    }
    state.view.notices.retain(|entry| entry.3 > time);
    if state.view.alert.is_some_and(|expiry| expiry != 0 && expiry <= time) {
        state.view.alert = None;
    }
    Some(state.view.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn virtual_canvas_does_not_imply_a_main_window() {
        let dir = tempfile::tempdir().unwrap();
        let s = Session::new("test", dir.path()).unwrap();
        s.profile.windows.borrow_mut().main_window_size = Some((1024, 768));
        register(&s, false).unwrap();
        s.lua
            .load(
                r#"
            local x, reason = getMousePosition()
            assert(x==nil and reason=="the profile has no main window")
            assert(not showNotification("demo"))
        "#,
            )
            .exec()
            .unwrap();
        assert!(!s.profile.windows.borrow().mouse_requested);
    }

    #[test]
    fn graphical_canvas_reports_initial_and_live_pointer_positions() {
        let dir = tempfile::tempdir().unwrap();
        let s = Session::new("test", dir.path()).unwrap();
        s.profile.windows.borrow_mut().main_window_size = Some((1024, 768));
        register(&s, true).unwrap();
        s.lua
            .load("local x,y=getMousePosition(); assert(x==0 and y==0)")
            .exec()
            .unwrap();
        assert!(s.profile.windows.borrow().mouse_requested);
        s.profile.windows.borrow_mut().mouse_position = Some((-1, 42));
        s.lua
            .load(
                r#"
            local x,y=getMousePosition()
            assert(x==-1 and y==42)
            assert(showNotification("title"))
            assert(showNotification("title","body"))
            assert(showNotification("title","body",1))
        "#,
            )
            .exec()
            .unwrap();
        assert_eq!(snapshot(&s).unwrap().notices.len(), 3);
    }

    #[test]
    fn focus_clears_alert_and_notification_history_is_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let s = Session::new("test", dir.path()).unwrap();
        register(&s, true).unwrap();
        s.lua
            .load(
                r#"
            assert(not hasFocus())
            assert(not pcall(alert,-1))
            assert(not pcall(alert,0/0))
            assert(not showNotification(string.rep("a",513)))
            assert(not showNotification("title","body",math.huge))
            alert()
            for n=1,8 do assert(showNotification("title"..n)) end
        "#,
            )
            .exec()
            .unwrap();
        let view = snapshot(&s).unwrap();
        assert_eq!(view.alert, Some(0));
        assert_eq!(view.notices.len(), 4);
        assert_eq!(view.notices[0].2, "title5");
        focus(&s, true);
        s.lua.load("assert(hasFocus());alert(2)").exec().unwrap();
        assert_eq!(snapshot(&s).unwrap().alert, None);
        focus(&s, false);
        s.lua.load("assert(not hasFocus());alert(1)").exec().unwrap();
        assert!(snapshot(&s).unwrap().alert.unwrap() > now());
        register(&s, false).unwrap();
        s.lua
            .load("assert(not hasFocus()); assert(not showNotification('title'))")
            .exec()
            .unwrap();
    }

    /// Skips the wait for a connection to hold and counts all cards so far.
    fn cards(s: &Session) -> usize {
        let shared = s.lua.app_data_ref::<Shared>().unwrap().clone();
        if shared.borrow().back.is_some() {
            shared.borrow_mut().back = Some(0);
        }
        snapshot(s).unwrap().notices.len()
    }

    #[test]
    fn only_a_game_that_came_back_by_itself_alerts_and_only_once() {
        let dir = tempfile::tempdir().unwrap();
        let s = &Session::new("test", dir.path()).unwrap();
        register(s, true).unwrap();
        focus(s, false);

        // The first connection, also after some failed attempts.
        retrying(s, true);
        returned(s);
        assert_eq!(cards(s), 0);
        // Closed by the player or a script, then opened again.
        ended(s, false);
        retrying(s, true);
        returned(s);
        assert_eq!(cards(s), 0);
        // Lost, and the player pressed Try now before leaving.
        ended(s, true);
        retrying(s, true);
        retrying(s, false);
        returned(s);
        assert_eq!(cards(s), 0);
        // Back, but not for long enough.
        ended(s, true);
        retrying(s, true);
        returned(s);
        assert!(wait(s).unwrap() > Duration::from_secs(4));
        assert_eq!(snapshot(s).unwrap().notices.len(), 0);
        ended(s, true);
        assert_eq!(cards(s), 0);
        // Back for good. The next outage is silent until the player looked.
        for look in [false, true] {
            retrying(s, true);
            returned(s);
            assert_eq!(cards(s), 1 + usize::from(look));
            assert_eq!(snapshot(s).unwrap().alert, Some(0));
            ended(s, true);
            retrying(s, true);
            returned(s);
            assert_eq!(cards(s), 1 + usize::from(look));
            focus(s, true);
            assert_eq!(snapshot(s).unwrap().alert, None);
            // Looking at the page is enough.
            ended(s, true);
            retrying(s, true);
            returned(s);
            assert_eq!(cards(s), 1 + usize::from(look));
            focus(s, false);
            ended(s, true);
        }
    }
}
