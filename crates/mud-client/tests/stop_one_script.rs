//! "Stop this script" ends one call, names it and switches only its item off.
//! The press comes from another thread, as it does from the console server.
use mud_client::Session;
use mud_lua::{
    automation::{self, buttons::Button},
    interrupt::{Interrupt, Running, STOPPED, STOPPED_ONE},
};
use std::{sync::mpsc, thread, time::Duration};

/// Runs `test` on a thread of its own, so Lua that never ends fails the test.
fn within<T: Send + 'static>(what: &str, test: impl FnOnce() -> T + Send + 'static) -> T {
    let (done, wait) = mpsc::channel();
    thread::spawn(move || done.send(test()));
    wait.recv_timeout(Duration::from_secs(30))
        .unwrap_or_else(|_| panic!("{what}: still running, or failed above"))
}

fn session(setup: &str) -> (Session, Interrupt, tempfile::TempDir) {
    let home = tempfile::tempdir().unwrap();
    let mut session = Session::new("test", home.path()).unwrap();
    let interrupt = Interrupt::default();
    session.watch(&interrupt).unwrap();
    session.connect("example.invalid", 4000);
    run(&session, "ran, others, busy = 0, 0, true");
    run(&session, "tempTrigger('ping', function() others = others + 1 end)");
    // Counts, and is stuck for as long as `busy` is set.
    run(&session, "function spin() ran = ran + 1 while busy do end end");
    run(&session, setup);
    session.take_stop();
    (session, interrupt, home)
}

fn run(session: &Session, code: &str) {
    session.lua.load(code).set_name("=setup").exec().unwrap();
}

fn number(session: &Session, name: &str) -> i32 {
    session.lua.globals().get(name).unwrap()
}

/// Waits until a call is named, as the page does. None after `limit`.
fn named(interrupt: &Interrupt, limit: Duration) -> Option<Running> {
    let end = std::time::Instant::now() + limit;
    while std::time::Instant::now() < end {
        if let Some(running) = interrupt.running() {
            return Some(running);
        }
        thread::sleep(Duration::from_millis(5));
    }
    None
}

/// Stops the first call that is named. Emergency stop ends a hopeless test.
fn stop_named(interrupt: &Interrupt) -> thread::JoinHandle<Option<Running>> {
    let interrupt = interrupt.clone();
    thread::spawn(move || {
        let running = named(&interrupt, Duration::from_secs(5));
        if !running.as_ref().is_some_and(|running| interrupt.stop(running.call)) {
            interrupt.raise();
        }
        running
    })
}

fn errors(session: &Session) -> String {
    session.profile.automation.borrow_mut().errors.split_off(0).join("\n")
}

fn held(session: &Session) -> Vec<Running> {
    session.profile.automation.borrow().held_items()
}

fn hit(session: &mut Session) {
    session.receive(b"hit\r\n").unwrap();
}

fn key(session: &mut Session) {
    let shared = session.profile.automation.clone();
    let [(id, code, mask)] = shared.borrow().key_bindings()[..] else {
        panic!("one key")
    };
    automation::dispatch_key(&session.lua, &shared, id, code, mask).unwrap();
}

/// Scripts of buttons come from packages, so there is no Lua call to add one.
fn button(session: &mut Session) {
    let shared = session.profile.automation.clone();
    let found: Option<i32> = session.lua.globals().get("button").unwrap();
    let id = found.unwrap_or_else(|| {
        let mut bar = Button::default();
        bar.settings.group = true;
        let lua = &session.lua;
        let script = lua.load("spin()").into_function().unwrap();
        let mut state = shared.borrow_mut();
        let bar = state.install_button(lua, None, "tools", bar, None).unwrap();
        let id = state
            .install_button(lua, Some(bar), "Run", Button::default(), Some(&script))
            .unwrap();
        lua.globals().set("button", id).unwrap();
        id
    });
    automation::buttons::activate(&session.lua, &shared, id).unwrap();
}

#[test]
fn one_item_is_named_stopped_and_switched_off() {
    type Act = fn(&mut Session);
    let cases: [(&str, &str, &str, Act); 6] = [
        (
            "trigger",
            "spinner",
            "permSubstringTrigger('spinner','',{'hit'},'spin()')",
            hit,
        ),
        ("alias", "spinner", "permAlias('spinner','','^spin$','spin()')", |s| {
            s.input("spin").unwrap()
        }),
        (
            "key",
            "spinner",
            "permKey('spinner','',-1,'')permKey('spinner','',0,65,'spin()')",
            key,
        ),
        ("button", "Run", "", button),
        (
            "timer",
            "spinner",
            "permTimer('spinner','',0.01,'spin()') enableTimer('spinner')",
            |s| {
                thread::sleep(Duration::from_millis(30));
                s.tick();
            },
        ),
        // Waiting is not Lua that the hook sees.
        (
            "trigger",
            "waiter",
            "permSubstringTrigger('waiter','',{'hit'},'ran = ran + 1 while busy do wait(500) end')",
            hit,
        ),
    ];
    for (kind, name, setup, act) in cases {
        within(kind, move || {
            let (mut s, interrupt, _home) = session(setup);
            let press = stop_named(&interrupt);
            act(&mut s);
            let running = press.join().unwrap().expect("a name");
            assert_eq!((running.kind, &*running.name, &*running.package), (kind, name, ""));
            assert_ne!(running.call, 0);
            let errors = errors(&s);
            assert!(errors.contains(STOPPED_ONE) && !errors.contains(STOPPED), "{errors}");

            // Only that item is off. Nothing is paused.
            assert!(!s.take_stop(), "{kind}");
            assert_eq!(interrupt.running(), None);
            assert!(!s.profile.automation.borrow().paused);
            assert_eq!(
                held(&s),
                [running.clone()].map(|r| Running {
                    place: String::new(),
                    ..r
                })
            );
            s.receive(b"ping\r\n").unwrap();
            assert_eq!(number(&s, "others"), 1, "{kind}: the rest still runs");
            run(&s, "busy = false");
            if kind != "key" {
                act(&mut s);
            }
            assert_eq!(number(&s, "ran"), 1, "{kind}: it does not start again");

            // On again when the player says so, once.
            let release = |call| automation::release(&s.lua, &s.profile.automation, call);
            assert!(!release(running.call + 1));
            assert!(release(running.call));
            assert!(!release(running.call));
            assert!(held(&s).is_empty());
            act(&mut s);
            assert_eq!(number(&s, "ran"), 2, "{kind}: it is on again");
        });
    }
}

/// A timer inside another one follows each firing of the outer one.
#[test]
fn a_timer_switched_on_again_does_not_run_what_was_due_before() {
    within("inner timer", || {
        let (mut s, interrupt, _home) = session(
            "inner = 0
             permTimer('spinner','',0.2,'spin()')
             permTimer('inner','spinner',0.01,'inner = inner + 1')
             enableTimer('spinner') enableTimer('inner')",
        );
        let press = stop_named(&interrupt);
        thread::sleep(Duration::from_millis(230));
        s.tick();
        let running = press.join().unwrap().expect("a name");
        assert_eq!(&*running.name, "spinner");
        // enableTimer had started the inner one once.
        run(&s, "busy, inner = false, 0");
        assert!(automation::release(&s.lua, &s.profile.automation, running.call));
        s.tick();
        assert_eq!((number(&s, "ran"), number(&s, "inner")), (1, 0));
        // It still follows the next firing.
        // Look often: after a long pause the outer timer is due again first, and starts the inner one anew.
        for _ in 0..2000 {
            s.tick();
            if number(&s, "inner") > 0 {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(number(&s, "inner"), 1);
    });
}

#[test]
fn switching_off_is_not_saved_and_a_script_can_undo_it() {
    within("saved", || {
        let (mut s, interrupt, _home) = session("permSubstringTrigger('spinner','',{'hit'},'spin()')");
        let saved = |s: &Session| s.profile.automation.borrow().export_named().unwrap();
        let before = saved(&s);
        let press = stop_named(&interrupt);
        hit(&mut s);
        press.join().unwrap().expect("a name");
        assert_eq!(held(&s).len(), 1);
        assert_eq!(saved(&s), before);
        // An ordinary switch replaces it, and that is saved.
        run(&s, "disableTrigger('spinner')");
        assert!(held(&s).is_empty());
        assert_ne!(saved(&s), before);
    });
}

#[test]
fn a_late_click_does_not_reach_the_next_script() {
    within("late", || {
        let (mut s, interrupt, _home) =
            session("tempTrigger('first', function() spin() end) tempTrigger('second', function() spin() end)");
        let press = stop_named(&interrupt);
        s.receive(b"first\r\n").unwrap();
        let first = press.join().unwrap().expect("a name");
        errors(&s);
        assert!(!interrupt.stop(first.call), "nothing runs");
        let press = thread::spawn({
            let interrupt = interrupt.clone();
            move || {
                let second = named(&interrupt, Duration::from_secs(5));
                let late = interrupt.stop(first.call);
                // Long enough for a wrong stop to end the loop.
                thread::sleep(Duration::from_millis(200));
                let runs = interrupt.running() == second;
                let ended = second.as_ref().is_some_and(|second| interrupt.stop(second.call));
                if !ended {
                    interrupt.raise();
                }
                (late, runs, ended)
            }
        });
        s.receive(b"second\r\n").unwrap();
        assert_eq!(press.join().unwrap(), (false, true, true));
        assert_eq!(held(&s).len(), 2);
    });
}

#[test]
fn the_innermost_long_call_is_the_one_stopped() {
    within("nested", || {
        let (mut s, interrupt, _home) = session(
            "permAlias('inner','','^inner$','spin()')
             permSubstringTrigger('outer','',{'hit'},[[expandAlias('inner') after = (after or 0) + 1]])",
        );
        let press = stop_named(&interrupt);
        hit(&mut s);
        let running = press.join().unwrap().expect("a name");
        assert_eq!((running.kind, &*running.name), ("alias", "inner"));
        assert_eq!(held(&s).len(), 1);
        assert_eq!(number(&s, "after"), 1, "the trigger goes on");
        run(&s, "busy = false");
        hit(&mut s);
        assert_eq!((number(&s, "after"), number(&s, "ran")), (2, 1));
    });
}

#[test]
fn many_short_scripts_have_no_single_culprit() {
    within("short", || {
        let (mut s, interrupt, _home) = session(
            "for i = 1, 60 do tempTrigger('hit', function()
                 local stop = getEpoch() + 0.04
                 while getEpoch() < stop do end
             end) end",
        );
        let watch = thread::spawn({
            let interrupt = interrupt.clone();
            move || named(&interrupt, Duration::from_millis(2300))
        });
        hit(&mut s);
        assert!(interrupt.busy_for() > Duration::from_millis(2300));
        assert_eq!(watch.join().unwrap(), None);
    });
}

/// Code between calls counts from the last one, so a turn of many parts has no
/// culprit either.
#[test]
fn a_loose_script_counts_from_the_last_call() {
    within("between", || {
        let (s, interrupt, _home) = session(
            "registerAnonymousEventHandler('go', function() end)
             function work() local stop = getEpoch() + 0.7 while getEpoch() < stop do end end",
        );
        let watch = thread::spawn({
            let interrupt = interrupt.clone();
            move || named(&interrupt, Duration::from_millis(1350))
        });
        run(&s, "work() raiseEvent('go') work()");
        assert!(interrupt.busy_for() > Duration::from_millis(1350));
        assert_eq!(watch.join().unwrap(), None);
    });
}

#[test]
fn a_loose_script_is_located_but_cannot_be_stopped_alone() {
    within("loose", || {
        let (s, interrupt, _home) = session("");
        let shared = s.profile.automation.clone();
        shared.borrow_mut().package_source("Travel", "=travel.lua".into());
        let press = thread::spawn(move || {
            let running = named(&interrupt, Duration::from_secs(5));
            let stopped = running.as_ref().is_some_and(|running| interrupt.stop(running.call));
            interrupt.raise();
            (running, stopped)
        });
        let error = s
            .lua
            .load("\nwhile true do end")
            .set_name("=travel.lua")
            .exec()
            .unwrap_err();
        assert!(error.to_string().contains(STOPPED));
        let expected = Running {
            package: "Travel".into(),
            place: "travel.lua:2".into(),
            ..Default::default()
        };
        assert_eq!(press.join().unwrap(), (Some(expected), false));
    });
}

#[test]
fn a_package_is_named_and_what_is_no_item_only_ends() {
    within("package", || {
        let (mut s, interrupt, _home) = session("");
        let shared = s.profile.automation.clone();
        let rules = {
            let (other, _, _home) = session("permSubstringTrigger('spinner','',{'hit'},'spin()')");
            let saved = other.profile.automation.borrow().export_named().unwrap();
            saved
        };
        shared
            .borrow_mut()
            .import_actions("Travel", |state| state.import_named(&s.lua, &rules))
            .unwrap();
        let press = stop_named(&interrupt);
        hit(&mut s);
        let running = press.join().unwrap().expect("a name");
        assert_eq!(
            (running.kind, &*running.name, &*running.package),
            ("trigger", "spinner", "Travel")
        );
    });
    for (what, handler) in [("by name", "'spin'"), ("anonymous", "function() spin() end")] {
        within(what, move || {
            let (s, interrupt, _home) = session(&format!("registerAnonymousEventHandler('go', {handler})"));
            let press = stop_named(&interrupt);
            // The chunk that raised it goes on.
            run(&s, "raiseEvent('go') after = 1");
            let running = press.join().unwrap().expect("a name");
            assert_eq!((running.kind, &*running.name), ("event handler", "go"));
            assert_eq!(running.place, "setup:1");
            assert!(errors(&s).contains(STOPPED_ONE));
            assert_eq!(number(&s, "after"), 1);
            assert!(held(&s).is_empty());
            run(&s, "busy = false raiseEvent('go')");
            assert_eq!(number(&s, "ran"), 2, "{what}: it can start again");
        });
    }
}

#[test]
fn a_temporary_item_is_named_by_its_place() {
    within("temporary", || {
        let (mut s, interrupt, _home) = session("tempTimer(0, function() spin() end)");
        let press = stop_named(&interrupt);
        s.tick();
        let running = press.join().unwrap().expect("a name");
        assert_eq!((running.kind, &*running.place), ("timer", "setup:1"));
        // A one-shot timer is gone anyway.
        assert!(held(&s).is_empty());
    });
}

#[test]
fn a_script_item_is_named_while_its_body_runs() {
    within("script", || {
        let (s, interrupt, _home) = session("");
        let lua = &s.lua;
        let shared = s.profile.automation.clone();
        run(
            &s,
            "busy = false permScript('spinner','','spin()') enableScript('spinner')",
        );
        let rules = shared.borrow().export_named().unwrap();
        run(&s, "busy, ran = true, 0");
        shared
            .borrow_mut()
            .import_actions("Travel", |state| state.import_named(lua, &rules))
            .unwrap();
        let press = stop_named(&interrupt);
        automation::run_saved_scripts(lua, &shared);
        let running = press.join().unwrap().expect("a name");
        assert_eq!((running.kind, &*running.name), ("script", "spinner"));
        assert_eq!(held(&s).len(), 1);
    });
}

/// Neither `pcall` nor a coroutine carries on, and Emergency stop still wins.
#[test]
fn a_stopped_script_cannot_catch_it() {
    for body in [
        "while true do pcall(function() while true do end end) end",
        "while true do coroutine.wrap(function() while true do end end)() end",
        "while true do pcall(wait, 1000) end",
    ] {
        within(body, move || {
            let (mut s, interrupt, _home) = session(&format!("tempTrigger('hit', function() {body} end)"));
            let press = stop_named(&interrupt);
            hit(&mut s);
            assert!(press.join().unwrap().is_some());
            assert!(!s.take_stop(), "{body}");
            assert_eq!(held(&s).len(), 1);
            // Other Lua runs for as long as it likes, in coroutines too.
            run(
                &s,
                "for i = 1, 100000 do end coroutine.wrap(function() for i = 1, 100000 do end end)()",
            );
        });
    }
}
