//! Emergency stop pressed while the session is busy. The press comes from
//! another thread, as it does from the console server.
use mud_client::Session;
use mud_lua::interrupt::{Interrupt, STOPPED};
use std::{sync::mpsc, thread, time::Duration};

/// Runs `test` on a thread of its own, so Lua that never ends fails the test.
fn within<T: Send + 'static>(what: &str, test: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, wait) = mpsc::channel();
    thread::spawn(move || done.send(test()));
    wait.recv_timeout(Duration::from_secs(20))
        .unwrap_or_else(|_| panic!("{what}: still running, or failed above"))
}

/// Loads `setup`, lets `act` get stuck and presses stop. Returns the errors.
fn stuck(what: &'static str, setup: &'static str, act: fn(&mut Session)) -> String {
    within(what, move || {
        let home = tempfile::tempdir().unwrap();
        let mut session = Session::new("test", home.path()).unwrap();
        let interrupt = Interrupt::default();
        session.watch(&interrupt).unwrap();
        session.connect("example.invalid", 4000);
        session.lua.load("ran = 0").exec().unwrap();
        session.lua.load(setup).set_name("=setup").exec().unwrap();
        session.take_stop();
        let press = thread::spawn({
            let interrupt = interrupt.clone();
            move || {
                while interrupt.busy_for().is_zero() {
                    thread::sleep(Duration::from_millis(1));
                }
                thread::sleep(Duration::from_millis(100));
                interrupt.raise();
            }
        });
        act(&mut session);
        press.join().unwrap();
        let errors = session.profile.automation.borrow_mut().errors.split_off(0).join("\n");

        // Everything is stopped, exactly as with a stop between lines.
        assert!(session.take_stop(), "{what}: the stop came in time");
        assert!(session.profile.automation.borrow().paused);
        session
            .lua
            .load("tempTrigger('ping', function() ran = ran + 1 end)")
            .exec()
            .unwrap();
        session.receive(b"ping\r\n").unwrap();
        assert_eq!(session.lua.globals().get::<i32>("ran").unwrap(), 0, "{what}");
        let shown = |session: &Session| {
            let windows = session.profile.windows.borrow();
            windows.main.buffer.lines.iter().any(|row| row.text_string() == "ping")
        };
        assert!(shown(&session), "{what}: text still arrives");

        // Resume, and Lua works for as long as it likes.
        session.profile.automation.borrow_mut().paused = false;
        session.receive(b"ping\r\n").unwrap();
        session
            .lua
            .load("for i = 1, 100000 do end coroutine.wrap(function() for i = 1, 100000 do end end)()")
            .exec()
            .unwrap();
        assert_eq!(session.lua.globals().get::<i32>("ran").unwrap(), 1, "{what}");
        errors
    })
}

fn hit(session: &mut Session) {
    session.receive(b"hit\r\n").unwrap();
}

#[test]
fn a_stop_ends_a_loop_wherever_it_runs() {
    for (what, setup, act) in [
        (
            "trigger",
            "tempTrigger('hit', function() while true do end end)",
            hit as fn(&mut Session),
        ),
        (
            "alias",
            "tempAlias('^spin$', function() while true do end end)",
            |session| session.input("spin").unwrap(),
        ),
        ("timer", "tempTimer(0, function() while true do end end)", |session| {
            session.tick()
        }),
        (
            "wait",
            "tempTrigger('hit', function() while true do wait(1000) end end)",
            hit,
        ),
        ("long wait", "tempTrigger('hit', function() wait(3600000) end)", hit),
        (
            "event",
            "function spin() while true do end end registerAnonymousEventHandler('go', 'spin')",
            // The chunk that raised it is stopped as well.
            |session| {
                session
                    .lua
                    .load("raiseEvent('go')")
                    .exec()
                    .unwrap_err()
                    .to_string()
                    .clear()
            },
        ),
    ] {
        let errors = stuck(what, setup, act);
        assert!(errors.contains(STOPPED), "{what}: {errors:?}");
    }
}

#[test]
fn the_error_says_where_the_loop_was() {
    let errors = stuck(
        "place",
        "tempTrigger('hit', function()\n local n = 0\n while true do n = n + 1 end\nend)",
        hit,
    );
    assert!(errors.contains(&format!("setup:3: {STOPPED}")), "{errors:?}");
}

#[test]
fn a_stop_ends_a_script_while_it_loads() {
    let errors = stuck("load", "", |session| {
        let error = session
            .lua
            .load("while true do end")
            .set_name("=Start.lua")
            .exec()
            .unwrap_err();
        assert!(
            error.to_string().contains(&format!("Start.lua:1: {STOPPED}")),
            "{error}"
        );
        let file = br#"{"version":1,"aliases":[],"timers":[],"triggers":[],"scripts":[
            {"name":"later","source":"ran = ran + 10","enabled":true,"data":null}
        ]}"#;
        let state = &session.profile.automation;
        // The flag is still up, so a script that is next in line does not start.
        mud_lua::automation::replace_named(&session.lua, state, file, || Ok(())).unwrap();
    });
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn pcall_cannot_outlive_a_stop() {
    stuck(
        "pcall",
        "tempTrigger('hit', function() while true do pcall(function() while true do end end) end end)",
        hit,
    );
    stuck(
        "xpcall",
        "tempTrigger('hit', function() while true do xpcall(function() while true do end end, tostring) end end)",
        hit,
    );
}

#[test]
fn coroutines_cannot_outlive_a_stop() {
    // Made before the loop starts, during it, and one that catches its own errors.
    stuck(
        "coroutine",
        "local spin = coroutine.create(function() while true do end end)
         tempTrigger('hit', function() coroutine.resume(spin) end)",
        hit,
    );
    stuck(
        "coroutines",
        "local function spin() while true do pcall(function() while true do end end) end end
         tempTrigger('hit', function() while true do coroutine.resume(coroutine.create(spin)) end end)",
        hit,
    );
}

#[test]
fn a_stop_in_a_burst_shows_the_rest_without_triggers() {
    let home = tempfile::tempdir().unwrap();
    let mut session = Session::new("test", home.path()).unwrap();
    let interrupt = Interrupt::default();
    session.watch(&interrupt).unwrap();
    session.connect("example.invalid", 4000);
    let press = session
        .lua
        .create_function(move |_, ()| {
            interrupt.raise();
            Ok(())
        })
        .unwrap();
    session.lua.globals().set("press", press).unwrap();
    session
        .lua
        .load(
            "first, second = 0, 0
             tempTrigger('orc', function() first = first + 1 if first == 50 then press() end end)
             tempTrigger('orc', function() second = second + 1 end)",
        )
        .exec()
        .unwrap();
    let burst: String = (1..=2000).map(|n| format!("orc {n}\r\n")).collect();
    session.receive(burst.as_bytes()).unwrap();
    let count = |name| session.lua.globals().get::<i32>(name).unwrap();
    // The press also ends the line being matched.
    assert_eq!((count("first"), count("second")), (50, 49));
    {
        let windows = session.profile.windows.borrow();
        let shown = windows.main.buffer.lines.iter().map(|row| row.text_string());
        assert_eq!(shown.filter(|text| text.starts_with("orc ")).count(), 2000);
    }
    assert!(session.take_stop() && !session.take_stop());
    session.receive(b"orc again\r\n").unwrap();
    assert_eq!(session.lua.globals().get::<i32>("first").unwrap(), 50);
}
