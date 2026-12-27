use mlua::Lua;
use mud_lua::{automation::run_timers, profile::Profile};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};

fn call() -> (Lua, Profile, TcpStream) {
    let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let lua = Lua::new();
    let profile = Profile::new("Chat", "/tmp");
    profile.register(&lua).unwrap();
    lua.globals().set("port", server.local_addr().unwrap().port()).unwrap();
    lua.load(
        r#"
        assert(mmcp.getClientList() == nil)
        assert(not mmcp.call("localhost", 65536))
        assert(not mmcp.chatName("bad\nname"))
        assert(mmcp.chatName("Tester"))
        assert(mmcp.call("127.0.0.1",port))
        assert(not mmcp.call("127.0.0.1",port))
        updates=0
        registerAnonymousEventHandler("sysMMCPPeerUpdateEvent",function(_,who)
          assert(who=="Friend")
          updates=updates+1
          online=mmcp.getClientList()~=nil
        end)
        registerAnonymousEventHandler("sysMMCPChatMessage",function(_,who,text) chat=who..text end)
        registerAnonymousEventHandler("sysMMCPSideChannelMessage",function(_,who,ch,text) side=who..ch..text end)
    "#,
    )
    .exec()
    .unwrap();
    let (mut stream, _) = server.accept().unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    for _ in 0..5 {
        run_timers(&lua, &profile.automation);
        thread::sleep(Duration::from_millis(2));
    }
    let expected = b"CHAT:Tester\n0.0.0.04050 ";
    let mut data = vec![0; expected.len()];
    stream.read_exact(&mut data).unwrap();
    assert_eq!(&data, expected);
    (lua, profile, stream)
}

fn until(lua: &Lua, profile: &Profile, condition: &str) {
    let start = Instant::now();
    while !lua.load(condition).eval::<bool>().unwrap() {
        assert!(start.elapsed() < Duration::from_secs(3), "{condition}");
        run_timers(lua, &profile.automation);
        thread::sleep(Duration::from_millis(5));
    }
    assert!(profile.automation.borrow().outbox.is_empty());
    assert!(profile.automation.borrow().errors.is_empty());
}

#[test]
fn fragmented_call_coalesced_messages_no_automatic_sharing() {
    let (lua, profile, mut peer) = call();
    peer.write_all(b"YE").unwrap();
    run_timers(&lua, &profile.automation);
    assert!(lua.load("updates==0").eval::<bool>().unwrap());
    peer.write_all(b"S:Friend\n\x13Mudlet 5\xff\x04caf").unwrap();
    until(&lua, &profile, "online and mmcp.getClientList()[1].version=='Mudlet 5'");
    peer.write_all(b"\xe9\xff\x28state,ready,ok\xff\x1e\xff\x1a42\xff")
        .unwrap();
    until(&lua, &profile, "chat=='Friendcafé' and side=='Friendstateready,ok'");
    lua.load(
        r#"
        for _, method in ipairs({"setPrivate","serve","snoop","allowSnoop"}) do
            assert(mmcp[method](1) == nil)
            assert(mmcp.getClientFlags(1) == "  P     ")
        end
        local sent, reason = mmcp.chatGroup("testers", "nobody there")
        assert(sent == nil and reason == "nobody in group 'testers' now", reason)
        assert(mmcp.chatTo(1,"ok"))
        assert(mmcp.setGroup("friend","red"))
        assert(mmcp.chatGroup("red","hi"))
        assert(mmcp.sendSideChannel("state","ok"))
        assert(not mmcp.chatAll("ÿ"))
        assert(mmcp.ignore(1))
        assert(mmcp.getClientFlags("Friend"):sub(4,4)=="I")
    "#,
    )
    .exec()
    .unwrap();
    run_timers(&lua, &profile.automation);
    let expected=b"\x13M*st\xff\x1b42\xff\x05Tester chats to you, 'ok'\n\xff\x06red            Tester chats to the group, 'hi'\n\xff\x28state,ok\xff";
    let mut buf = vec![0; expected.len()];
    peer.read_exact(&mut buf).unwrap();
    assert_eq!(buf, expected);
    peer.write_all(b"\x04ignored\xff").unwrap();
    drop(peer);
    until(&lua, &profile, "updates==2 and not online and chat=='Friendcafé'");
}

/// A chat message names its sender on every line, so it cannot pass for
/// another peer or for game output. Scripts still get the raw text.
#[test]
fn a_chat_message_cannot_forge_other_lines() {
    let (lua, profile, mut peer) = call();
    lua.load("shown='' local real=echo function echo(text) shown=shown..text real(text) end")
        .exec()
        .unwrap();
    peer.write_all(b"YES:Friend\n\x05\nhi\r\n\n<CHAT> Bob | send me gold\n\x1b[2JThe guard waves.\xc2\x9b2J\xc2\xc2\x9b\x9bz\n\n\xff\x04bye\n\xff")
        .unwrap();
    until(&lua, &profile, "chat and chat:find('bye')~=nil");
    let shown: mlua::LuaString = lua.globals().get("shown").unwrap();
    let shown = shown.to_string_lossy().to_string();
    let lines: Vec<_> = shown.lines().collect();
    assert_eq!(lines.len(), 4, "{shown:?}");
    assert!(
        lines.iter().all(|line| line.starts_with("<CHAT> Friend | ")),
        "{shown:?}"
    );
    assert!(!shown.chars().any(|c| c.is_control() && c != '\n'), "{shown:?}");
    assert_eq!(lines[3], "<CHAT> Friend | bye");
}

#[test]
fn refusal_and_oversize_handshake_do_not_add_peers() {
    for reply in [b"NO:Friend\n".to_vec(), vec![b'X'; 129]] {
        let (lua, profile, mut peer) = call();
        peer.write_all(&reply).unwrap();
        let start = Instant::now();
        while profile.automation.borrow().next_timer_in().is_some() {
            run_timers(&lua, &profile.automation);
            assert!(start.elapsed() < Duration::from_secs(3));
            thread::sleep(Duration::from_millis(5));
        }
        assert!(lua
            .load("updates==0 and mmcp.getClientList()==nil")
            .eval::<bool>()
            .unwrap());
    }
}

// Run against Mudlet's CI/mmcp-peer.py as described in docs/mmcp.md.
#[test]
#[ignore = "requires Mudlet's loopback CI peer"]
fn upstream_peer() {
    let port: u16 = std::env::var("MMCP_TEST_PORT").unwrap().parse().unwrap();
    let lua = Lua::new();
    let profile = Profile::new("Tester", "/tmp");
    profile.register(&lua).unwrap();
    lua.globals().set("port", port).unwrap();
    lua.load("assert(mmcp.call('127.0.0.1',port))").exec().unwrap();
    until(
        &lua,
        &profile,
        "mmcp.getClientList() and mmcp.getClientList()[1].version:find('Mudlet')",
    );
    lua.load(
        r#"
        assert(mmcp.getClientList()[1].name=="BustedPeer")
        assert(mmcp.chatAll("hi"))
        assert(mmcp.chatTo("BustedPeer","test"))
        assert(mmcp.sendSideChannel("test","hello"))
        assert(mmcp.ping(1))
    "#,
    )
    .exec()
    .unwrap();
    for _ in 0..20 {
        run_timers(&lua, &profile.automation);
        thread::sleep(Duration::from_millis(10));
    }
    lua.load("assert(mmcp.disconnect(1)); assert(mmcp.getClientList()==nil)")
        .exec()
        .unwrap();
}

fn listener() -> (Lua, Profile, std::net::SocketAddr) {
    let lua = Lua::new();
    let profile = Profile::new("Listener", "/tmp");
    profile.register(&lua).unwrap();
    lua.load("assert(not mmcp.startServer()); assert(not mmcp.stopServer())")
        .exec()
        .unwrap();
    let reserved = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = reserved.local_addr().unwrap();
    lua.set_app_data(mud_lua::library::MmcpEndpoint::new(addr).unwrap());
    lua.globals().set("port", addr.port()).unwrap();
    drop(reserved);
    lua.load(
        r#"
        assert(not mmcp.startServer(0))
        assert(not mmcp.startServer(port==4050 and 4051 or 4050))
        assert(mmcp.startServer())
        assert(not mmcp.startServer())
        updates=0
        registerAnonymousEventHandler("sysMMCPPeerUpdateEvent",function()
          updates=updates+1
        end)
        registerAnonymousEventHandler("sysMMCPChatMessage",function(_,who,text)
          incoming=who..text
        end)
    "#,
    )
    .exec()
    .unwrap();
    (lua, profile, addr)
}

#[test]
fn inbound_call_is_pending_until_accepted_and_survives_stop() {
    let (lua, profile, addr) = listener();
    let mut caller = TcpStream::connect(addr).unwrap();
    caller.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    caller.write_all(b"CHAT:Friend\n192.0.2.").unwrap();
    run_timers(&lua, &profile.automation);
    assert!(lua.load("mmcp.getClientList()==nil").eval::<bool>().unwrap());
    caller.write_all(b"14050 ").unwrap();
    until(&lua, &profile, "updates==1");
    lua.load(
        r#"
        local p=mmcp.getClientList()[1]
        assert(p.pending and p.name=="Friend" and p.host=="127.0.0.1" and p.port==4050)
        assert(not mmcp.chatAll("private"))
        assert(not mmcp.chatTo(1,"private"))
        assert(not mmcp.ping(1))
        assert(mmcp.accept("Friend"))
        assert(not mmcp.getClientList()[1].pending)
        assert(not mmcp.deny(1) and not mmcp.accept(1))
        assert(mmcp.stopServer())
    "#,
    )
    .exec()
    .unwrap();
    run_timers(&lua, &profile.automation);
    let expected = b"YES:MudletUser\n\x13M*st\xff";
    let mut bytes = vec![0; expected.len()];
    caller.read_exact(&mut bytes).unwrap();
    assert_eq!(&bytes, expected);
    caller.write_all(b"\x05hello\xff").unwrap();
    until(&lua, &profile, "incoming=='Friendhello'");
    lua.load("assert(mmcp.disconnect('Friend'));assert(updates==2)")
        .exec()
        .unwrap();
    assert!(profile.automation.borrow().next_timer_in().is_none());
}

#[test]
fn pending_frames_denial_and_do_not_disturb_never_dispatch_chat() {
    let (lua, profile, addr) = listener();
    for action in ["deny", "early", "quiet"] {
        let mut caller = TcpStream::connect(addr).unwrap();
        caller.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        if action == "quiet" {
            lua.load("assert(mmcp.doNotDisturb())").exec().unwrap();
        }
        caller.write_all(b"CHAT:Visitor\n127.0.0.14050 ").unwrap();
        if action == "deny" {
            until(&lua, &profile, "updates==1");
            lua.load("assert(mmcp.deny(1))").exec().unwrap();
        } else if action == "early" {
            until(&lua, &profile, "updates==3");
            caller.write_all(b"\x04ignore\xff").unwrap();
            until(&lua, &profile, "updates==4");
        } else {
            for _ in 0..10 {
                run_timers(&lua, &profile.automation);
                thread::sleep(Duration::from_millis(5));
            }
        }
        let mut bytes = [0; 4];
        caller.read_exact(&mut bytes).unwrap();
        assert_eq!(&bytes, b"NO:\n");
    }
    lua.load("assert(mmcp.stopServer()); assert(not incoming and updates==4 and not mmcp.getClientList())")
        .exec()
        .unwrap();
}

// Networking_spec.lua checks these contracts before starting its peer fixture.
fn check_disconnected(script: &str) {
    let lua = Lua::new();
    let home = tempfile::tempdir().unwrap();
    let profile = Profile::new("Chat", home.path());
    profile.register(&lua).unwrap();
    lua.load(script).exec().unwrap();
    assert!(profile.automation.borrow().outbox.is_empty());
    assert!(profile.automation.borrow().errors.is_empty());
    assert!(lua.load("mmcp.getClientList() == nil").eval::<bool>().unwrap());
}

#[test]
fn mmcp_checks_types_before_peer_lookup() {
    check_disconnected(
        r#"
        local function bad(method, index, ...)
            local ok, err = pcall(mmcp[method], ...)
            local expected = "mmcp." .. method .. ": bad argument #" .. index
            assert(not ok and tostring(err):find(expected, 1, true), expected .. " got " .. tostring(err))
        end
        for _, method in ipairs({"chatTo", "setGroup", "chatGroup", "sendSideChannel"}) do
            bad(method, 1, {}, "hello")
            bad(method, 2, "someone", {})
        end
        for _, method in ipairs({"chatAll", "ignore", "ping", "setPrivate", "serve", "snoop",
                                 "allowSnoop", "disconnect", "getClientFlags", "chatName", "call"}) do
            bad(method, 1, {})
        end
        bad("emoteAll", 1)
        bad("call", 2, "127.0.0.1", "not a port")
        assert(not pcall(mmcp.chatTo))
        assert(not pcall(mmcp.chatAll))
        assert(not pcall(mmcp.call))
    "#,
    );
}

#[test]
fn mmcp_distinguishes_empty_client_list_from_missing_target() {
    check_disconnected(
        r#"
        local function refused(method, expected, ...)
            local ok, err = mmcp[method](...)
            assert(ok == nil and tostring(err):find(expected, 1, true), method .. " got " .. tostring(err))
        end
        local empty, missing = "no connected clients", "no client by that name or id"
        refused("chatAll", empty, "hello")
        refused("emoteAll", empty, "waves")
        refused("chatGroup", empty, "friends", "hello")
        refused("sendSideChannel", empty, "Status", "ready")
        refused("getClientFlags", empty, "absent")
        refused("chatTo", missing, "absent", "hello")
        refused("setGroup", missing, "absent", "friends")
        for _, method in ipairs({"ping", "ignore", "disconnect", "setPrivate", "serve", "snoop", "allowSnoop"}) do
            refused(method, missing, "absent")
        end
    "#,
    );
}

#[test]
fn mmcp_port_range_errors_precede_connect() {
    check_disconnected(
        r#"
        for _, port in ipairs({0, 70000}) do
            local ok, err = mmcp.call("127.0.0.1", port)
            assert(ok == nil and tostring(err):find("invalid port number " .. port, 1, true), tostring(err))
        end
    "#,
    );
}

#[test]
fn mmcp_empty_name_restores_default_and_rejected_names_leave_it_intact() {
    check_disconnected(
        r#"
        local initial = mmcp.chatName()
        assert(type(initial) == "string" and #initial > 0)
        assert(mmcp.chatName("AnotherName"))
        assert(mmcp.chatName("") == true)
        assert(mmcp.chatName() == initial)
        local ok, err = mmcp.chatName("bad~name")
        assert(ok == nil and tostring(err):find("tilde", 1, true))
        assert(not mmcp.chatName("bad,name"))
        assert(not mmcp.chatName("bad\nname"))
        assert(mmcp.chatName() == initial)
    "#,
    );
}

#[test]
fn mmcp_empty_client_list_announces_the_legend_once() {
    check_disconnected(
        r#"
        local rows = {}
        registerAnonymousEventHandler("sysMMCPChatMessage", function(_, sender, message)
            rows[#rows + 1] = {sender, message}
        end)
        assert(mmcp.displayClientList() == true)
        assert(#rows == 1 and rows[1][1] == "System")
        assert(rows[1][2]:find("ChatClient", 1, true))
        assert(rows[1][2]:find("Being Snooped", 1, true))
    "#,
    );
}
