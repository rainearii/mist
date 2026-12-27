//! A stop also reaches a script that waits inside one call of a library.
use mlua::Lua;
use mud_lua::{
    interrupt::{Interrupt, STOPPED},
    profile::Profile,
};
use std::{net::TcpListener, sync::mpsc, thread, time::Duration};

/// Runs `script` and asks it to stop. Each would wait for ever, or for a minute.
fn stopped(script: &'static str, port: u16) {
    let interrupt = Interrupt::default();
    let (done, ended) = mpsc::channel();
    thread::spawn({
        let interrupt = interrupt.clone();
        move || {
            let home = tempfile::tempdir().unwrap();
            let lua = Lua::new();
            let profile = Profile::new("Waits", home.path());
            profile.register(&lua).unwrap();
            interrupt.watch(&lua, &profile.automation).unwrap();
            lua.globals().set("port", port).unwrap();
            let result = lua.load(script).exec();
            done.send(result.map_err(|error| error.to_string())).unwrap();
        }
    });
    let early = ended.recv_timeout(Duration::from_millis(500));
    assert!(early.is_err(), "it did not wait: {early:?}");
    interrupt.raise();
    let error = ended
        .recv_timeout(Duration::from_secs(10))
        .expect("the stop ends the wait")
        .expect_err("the stop is an error");
    assert!(error.contains(STOPPED), "{error}");
}

#[test]
fn a_stop_ends_an_endless_database_query() {
    stopped(
        r#"
        local connection = require("luasql.sqlite3").sqlite3():connect(":memory:")
        pcall(function()
            local rows = connection:execute(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n) SELECT count(*) FROM n")
            rows:fetch()
        end)
        while true do end
        "#,
        0,
    );
}

#[test]
fn a_stop_ends_waiting_for_a_socket() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    for script in [
        r#"local c = require("socket").tcp() assert(c:connect("127.0.0.1", port)) c:receive()"#,
        r#"local c = require("socket").connect("127.0.0.1", port) c:settimeout(60) c:receive("*a")"#,
        r#"local c = require("socket").connect("127.0.0.1", port) c:send(string.rep("x", 100000000))"#,
        r#"local c = require("socket").connect("127.0.0.1", port) require("socket").select({c}, nil, 60)"#,
    ] {
        stopped(script, port);
    }
}

/// Linux leaves a connection unanswered once the queue of the listener is full.
#[cfg(target_os = "linux")]
#[test]
fn a_stop_ends_waiting_for_a_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let mut queued = Vec::new();
    while let Ok(peer) = std::net::TcpStream::connect_timeout(&address, Duration::from_millis(200)) {
        queued.push(peer);
    }
    for script in [
        r#"require("socket").tcp():connect("127.0.0.1", port)"#,
        r#"require("socket").connect("127.0.0.1", port)"#,
    ] {
        stopped(script, address.port());
    }
}
