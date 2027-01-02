//! Lua requests target the game surface. Only a native parent can resize its
//! enclosing window. The browser still reports the resulting layout normally.
use crate::Session;
use mlua::{Function, IntoLuaMulti, Lua};
use mud_lua::{
    automation::{self, SharedAutomation},
    console::SharedWindows,
    ret, warn, Registrar,
};
use std::{
    cell::RefCell,
    collections::HashSet,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Desktop {
    key: String,
    measured: bool,
    tabbed: bool,
    tab_state: Option<(bool, bool, u64)>,
    pending: Option<Request>,
    /// The pages of this game with texts that are not saved.
    unsaved: HashSet<u64>,
}

type Size = (i32, i32);

struct Request {
    target: Size,
    from: Option<Size>,
    attempts: u8,
    last: Instant,
}

enum Surface {
    Terminal,
    Browser,
    Native(Desktop),
}

struct Layout {
    windows: SharedWindows,
    automation: SharedAutomation,
    surface: Surface,
    resizing: bool,
}

type Shared = Rc<RefCell<Layout>>;

/// Only a window of the desktop app can be resized.
pub fn register(session: &Session, web: bool) -> mlua::Result<()> {
    let key = std::env::var("MUD_DESKTOP_RESIZE_KEY")
        .ok()
        .filter(|key| key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()));
    let surface = if !web {
        Surface::Terminal
    } else if let Some(key) = key {
        Surface::Native(Desktop {
            key,
            tabbed: std::env::var_os("MUD_DESKTOP_TAB").is_some(),
            ..Default::default()
        })
    } else {
        Surface::Browser
    };
    install(session, surface)
}

fn install(session: &Session, surface: Surface) -> mlua::Result<()> {
    let layout = Rc::new(RefCell::new(Layout {
        windows: session.profile.windows.clone(),
        automation: session.profile.automation.clone(),
        surface,
        resizing: false,
    }));
    let lua = &session.lua;
    if lua
        .globals()
        .raw_get::<mlua::Value>("handleWindowResizeEvent")?
        .is_nil()
    {
        lua.globals()
            .set("handleWindowResizeEvent", lua.create_function(|_, ()| Ok(()))?)?;
    }
    Registrar::new(lua)?.add_shared("setMainWindowSize", &layout, |lua, layout, args| {
        let width = args.int(1, "mainWidth")?;
        let height = args.int(2, "mainHeight")?;
        if !(1..=16384).contains(&width) || !(1..=16384).contains(&height) {
            return warn(lua, "width and height must each be in 1..16384 pixels");
        }
        let size = (width, height);
        let mut state = layout.borrow_mut();
        let current = state.windows.borrow().main_window_size;
        match &mut state.surface {
            Surface::Browser => return warn(lua, "only the desktop client can resize a graphical window"),
            Surface::Native(desktop) => {
                if desktop.pending.as_ref().is_none_or(|r| r.target != size) {
                    desktop.pending = (!desktop.measured || current != Some(size)).then(|| Request {
                        target: size,
                        from: None,
                        attempts: 0,
                        last: Instant::now(),
                    });
                }
            }
            Surface::Terminal if current != Some(size) => {
                if state.resizing {
                    return warn(lua, "cannot nest virtual window resizes");
                }
                let changed = state.windows.borrow_mut().update_viewport(size, Default::default());
                let automation = state.automation.clone();
                let windows = state.windows.clone();
                state.resizing = true;
                drop(state);
                let result = mud_lua::geyser::relayout_docks(lua, &windows)
                    .and_then(|()| notify(lua, &automation, size, true, changed));
                layout.borrow_mut().resizing = false;
                result?;
            }
            Surface::Terminal => {}
        }
        ret(lua, true)
    })?;
    lua.set_app_data(layout);
    Ok(())
}

pub fn measured(session: &Session) {
    if let Some(layout) = session.lua.app_data_ref::<Shared>() {
        if let Surface::Native(native) = &mut layout.borrow_mut().surface {
            native.measured = true;
        }
    }
}

// Coalesce startup calls until the webview has reported actual surface pixels.
// Send only deltas so the window manager accounts for surrounding panels.
pub fn flush(session: &Session) {
    let Some(layout) = session.lua.app_data_ref::<Shared>() else {
        return;
    };
    let Some(size) = session.profile.windows.borrow().main_window_size else {
        return;
    };
    if let Surface::Native(native) = &mut layout.borrow_mut().surface {
        if let Some((x, y)) = native.take_delta(size) {
            eprintln!("MudWindow: {} {x} {y}", native.key);
        }
    };
}

/// The desktop window asks before it closes a game with texts that are not saved.
/// False without one: then the page has to ask.
pub fn unsaved(session: &Session, page: u64, unsaved: bool) -> bool {
    let Some(layout) = session.lua.app_data_ref::<Shared>() else {
        return false;
    };
    let mut layout = layout.borrow_mut();
    let Surface::Native(native) = &mut layout.surface else {
        return false;
    };
    if unsaved {
        native.unsaved.insert(page);
    } else {
        native.unsaved.remove(&page);
    }
    eprintln!("MudUnsaved: {} {}", native.key, u8::from(!native.unsaved.is_empty()));
    true
}

// Only three flags leave the host. The output revision is local and lets
// multiple lines in a single screen update produce one notification.
pub fn tab_status(session: &Session, connected: bool, alert: bool) {
    let Some(layout) = session.lua.app_data_ref::<Shared>() else {
        return;
    };
    let mut state = layout.borrow_mut();
    let Surface::Native(native) = &mut state.surface else {
        return;
    };
    if native.tabbed {
        let activity = session.profile.config.borrow().switch("alertOnNewData") == Some(true);
        if let Some(flags) = native.tab_flags(
            connected,
            alert,
            session.remote_echo,
            session.incoming_revision,
            activity,
        ) {
            eprintln!("MudTab: {} {flags}", native.key);
        }
    }
}

impl Desktop {
    fn tab_flags(&mut self, connected: bool, alert: bool, secret: bool, revision: u64, notify: bool) -> Option<u8> {
        let alert = connected && !secret && alert;
        let previous = self.tab_state.replace((connected, alert, revision));
        let activity =
            notify && connected && !secret && previous.is_some_and(|(online, _, old)| online && old != revision);
        if !activity && previous.is_some_and(|(c, a, _)| (c, a) == (connected, alert)) {
            return None;
        }
        Some(u8::from(connected) | (u8::from(activity) << 1) | (u8::from(alert) << 2))
    }

    fn take_delta(&mut self, size: (i32, i32)) -> Option<(i32, i32)> {
        if !self.measured {
            return None;
        }
        let mut request = self.pending.take()?;
        let target = request.target;
        if target == size {
            return None;
        }
        // Side panels can change width when the outer window resizes. Correct
        // only prompt measurements approaching the target, never oscillate.
        if let Some(from) = request.from {
            if request.last.elapsed() > Duration::from_secs(4) {
                return None;
            }
            if from == size {
                self.pending = Some(request);
                return None;
            }
            let distance = |p: Size| p.0.abs_diff(target.0) + p.1.abs_diff(target.1);
            if distance(size) >= distance(from) {
                return None;
            }
        }
        request.attempts += 1;
        if request.attempts < 4 {
            request.from = Some(size);
            request.last = Instant::now();
            self.pending = Some(request);
        }
        Some((target.0 - size.0, target.1 - size.1))
    }
}

pub fn notify(
    lua: &Lua,
    shared: &SharedAutomation,
    (width, height): (i32, i32),
    resized: bool,
    changed: bool,
) -> mlua::Result<()> {
    if resized {
        if let Err(error) = lua
            .globals()
            .raw_get::<Option<Function>>("handleWindowResizeEvent")
            .and_then(|hook| {
                if let Some(f) = hook {
                    f.call::<()>(())?;
                }
                Ok(())
            })
        {
            shared
                .borrow_mut()
                .errors
                .push(format!("handleWindowResizeEvent: {error}"));
        }
    }
    automation::raise_event(
        lua,
        shared,
        "sysWindowResizeEvent",
        &(width, height, "main").into_lua_multi(lua)?,
    );
    if changed {
        automation::raise_event(lua, shared, "sysMainWindowClassChanged", &Default::default());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_flags_skip_private_output_and_repeated_frames() {
        let mut d = Desktop::default();
        assert_eq!(d.tab_flags(true, false, false, 1, true), Some(1));
        assert_eq!(d.tab_flags(true, true, true, 2, true), None);
        assert_eq!(d.tab_flags(true, false, false, 2, true), None);
        assert_eq!(d.tab_flags(true, true, false, 3, true), Some(7));
        assert_eq!(d.tab_flags(true, true, false, 3, true), None);
        assert_eq!(d.tab_flags(true, true, false, 4, false), None);
        assert_eq!(d.tab_flags(true, true, false, 4, true), None);
        assert_eq!(d.tab_flags(false, true, false, 4, true), Some(0));
    }

    fn session(surface: Surface) -> Session {
        let s = Session::new("demo", ".".as_ref()).unwrap();
        s.profile.windows.borrow_mut().main_window_size = Some((1024, 768));
        install(&s, surface).unwrap();
        s
    }

    #[test]
    fn terminal_size_limit_is_in_pixels_and_rejections_preserve_the_surface() {
        let s = session(Surface::Terminal);
        s.lua
            .load(
                r#"
            assert(setMainWindowSize(16384, 600))
            for _, size in ipairs({{0, 0}, {16385, 600}, {20000, 600}, {800, 16385}}) do
                local ok, why = setMainWindowSize(unpack(size))
                assert(ok == nil and why == "width and height must each be in 1..16384 pixels")
                local w, h = getMainWindowSize()
                assert(w == 16384 and h == 600)
            end
        "#,
            )
            .exec()
            .unwrap();
    }

    #[test]
    fn virtual_resizes_update_geometry_before_callbacks_and_prevent_recursion() {
        let s = session(Surface::Terminal);
        s.lua
            .load(
                r#"
            local calls={}
            assert(type(handleWindowResizeEvent)=="function")
            function handleWindowResizeEvent()
                table.insert(calls,"hook")
                local w,h=getMainWindowSize()
                assert(w==480 and h==610)
                assert(setMainWindowSize(w,h))
                assert(not setMainWindowSize(600,400))
            end
            registerAnonymousEventHandler("sysWindowResizeEvent",function(_,w,h,name)
                local _,_,gw,gh=getWindowGeometry(name)
                assert(name=="main" and gw==w and gh==h)
                table.insert(calls,"event")
            end)
            registerAnonymousEventHandler("sysMainWindowClassChanged",function()
                table.insert(calls,getMainWindowInfo().orientation)
            end)
            assert(not setMainWindowSize(-1,500))
            assert(not setMainWindowSize(300,16385))
            assert(not pcall(setMainWindowSize, 3, {}))
            assert(setMainWindowSize(480,610))
            assert(setMainWindowSize(480,610))
            assert(table.concat(calls,",")=="hook,event,portrait")
        "#,
            )
            .exec()
            .unwrap();
        assert!(s.profile.automation.borrow().errors.is_empty());
    }

    #[test]
    fn browser_only_reports_actual_changes_and_a_hook_failure_does_not_break_events() {
        let mut s = session(Surface::Browser);
        s.lua
            .load(
                r#"
            local ok,err=setMainWindowSize(480,610)
            assert(ok==nil and err:find("desktop"))
            assert(getMainWindowSize()==1024)
            hooks=0
            events=0
            function handleWindowResizeEvent()
                hooks=hooks+1
                error("bad hook")
            end
            registerAnonymousEventHandler("sysWindowResizeEvent",function() events=events+1 end)
        "#,
            )
            .exec()
            .unwrap();
        for cols in [70, 71] {
            crate::screen::resize(&mut s, cols, 24, 780, 610, Default::default()).unwrap();
        }
        s.lua
            .load("assert(hooks==1 and events==2 and getMainWindowSize()==780)")
            .exec()
            .unwrap();
        assert!(s.profile.automation.borrow().errors[0].contains("bad hook"));
    }

    #[test]
    fn native_requests_wait_for_measurement_and_coalesce() {
        let mut s = session(Surface::Native(Desktop::default()));
        s.lua
            .load("assert(setMainWindowSize(500,500));assert(setMainWindowSize(720,510))")
            .exec()
            .unwrap();
        flush(&s);
        s.lua.load("assert(getMainWindowSize()==1024)").exec().unwrap();
        crate::screen::resize(&mut s, 80, 24, 800, 410, Default::default()).unwrap();
        let layout = s.lua.app_data_ref::<Shared>().unwrap();
        let mut state = layout.borrow_mut();
        let Surface::Native(native) = &mut state.surface else {
            panic!()
        };
        assert_eq!(native.take_delta((800, 410)), Some((-80, 100)));
        assert_eq!(native.take_delta((800, 410)), None);
        assert_eq!(native.take_delta((740, 510)), Some((-20, 0)));
        assert_eq!(native.take_delta((720, 510)), None);
        assert_eq!(native.take_delta((900, 610)), None);
    }

    #[test]
    fn texts_are_unsaved_until_the_last_page_has_saved_its_own() {
        let s = session(Surface::Native(Desktop::default()));
        let left = || {
            let layout = s.lua.app_data_ref::<Shared>().unwrap();
            let layout = layout.borrow();
            let Surface::Native(native) = &layout.surface else {
                panic!()
            };
            native.unsaved.len()
        };
        assert!(unsaved(&s, 1, true) && unsaved(&s, 2, true) && unsaved(&s, 2, true));
        unsaved(&s, 1, false);
        assert_eq!(left(), 1);
        unsaved(&s, 2, false);
        assert_eq!(left(), 0);
        assert!(!unsaved(&session(Surface::Browser), 1, true), "a browser asks itself");
    }
}
