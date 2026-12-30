use mud_client::Session;
use std::path::Path;

fn session() -> Session {
    let mut s = Session::new("test", Path::new(".")).unwrap();
    s.connect("example.invalid", 4000);
    s
}

#[test]
fn text_prompts_and_scripts_are_independent_of_tcp_read_boundaries() {
    let wire = b"\x1b[31mcaf\xc3\xa9\x1b[0m\r\nHP> \xff\xf9next\r\n";
    for n in [1, 2, 5, wire.len()] {
        let mut s = session();
        s.lua
            .load(
                r#"
            tempExactMatchTrigger("café", function()
                assert(getCurrentLine() == "café")
                send("first",false)
            end)
            tempPromptTrigger(function() send("prompt",false) end)
            tempTrigger("next", function() echo("done\n") end)
        "#,
            )
            .exec()
            .unwrap();
        let mut text = String::new();
        for part in wire.chunks(n) {
            s.receive(part).unwrap();
            text.push_str(&s.take_display());
        }
        assert_eq!(text, "café\nHP> nextdone\n", "chunk {n}");
        assert_eq!(s.take_output(), b"first\r\nprompt\r\n");
        assert!(s.profile.automation.borrow().errors.is_empty());
    }
}

#[test]
fn literal_iac_in_a_legacy_encoding_is_not_a_prompt() {
    let mut s = session();
    s.profile
        .windows
        .borrow_mut()
        .main
        .buffer
        .set_decoder(mud_core::TextDecoder::Latin1);
    s.receive(b"a\xff\xffhello\r\n").unwrap();
    assert_eq!(s.take_display(), "aÿhello\n");
    assert!(!s.profile.windows.borrow().main.buffer.lines[0].prompt);
}

#[test]
fn private_login_frames_never_reach_script_hooks() {
    let mut s = session();
    s.receive(b"\xff\xfb\xc9").unwrap();
    s.take_output();
    s.lua
        .load(
            r#"
        local decode = json_to_value
        decoded, events = 0, 0
        json_to_value = function(bytes) decoded=decoded+1; return decode(bytes) end
        registerAnonymousEventHandler("gmcp.Mist",function() events=events+1 end)
        assert(not sendGMCP("Mist.OIDC.Ticket","private"))
        assert(not sendGMCP("  mIST.oidc private"))
        assert(not sendGMCP("Mist.OIDC"..string.char(0).."ignored"))
    "#,
        )
        .exec()
        .unwrap();
    for packet in [
        b"\xff\xfa\xc9Mist.OIDC.Challenge {\"value\":\"private\"}\xff\xf0".as_slice(),
        b"\xff\xfa\xc9\xef\xbb\xbfmIst.OIdc.Ticket invalid-json\xff\xf0",
        b"\xff\xfa\xc9Mist.OIDC.Accepted\xff\xf0",
    ] {
        for byte in packet {
            s.receive(&[*byte]).unwrap();
        }
    }
    assert!(s.take_output().is_empty());
    assert!(s.profile.automation.borrow().errors.is_empty());
    s.lua
        .load("assert(decoded==0 and events==0 and gmcp.Mist==nil)")
        .exec()
        .unwrap();
    s.receive(b"\xff\xfa\xc9Mist.OIDCStats 42\xff\xf0").unwrap();
    s.lua
        .load("assert(gmcp.Mist.OIDCStats==42 and decoded==1 and events==1)")
        .exec()
        .unwrap();
}

#[test]
fn gmcp_subscription_and_script_commands_preserve_order() {
    let mut s = session();
    s.lua
        .load(
            r#"
        gmod.enableModule("test","Char.Vitals")
        registerAnonymousEventHandler("gmcp.Char",function(e, path)
            assert(path == "gmcp.Char.Vitals" and gmcp.Char.Vitals.hp == 17)
            send("heal",false)
        end)
        registerAnonymousEventHandler("gmcp.Char.Vitals",function() sendGMCP("Core.Ping") end)
    "#,
        )
        .exec()
        .unwrap();
    s.receive(b"\xff\xfb\xc9\xff\xfa\xc9Char.Vitals {\"hp\":17}\xff\xf0")
        .unwrap();
    let out = s.take_output();
    assert!(out.starts_with(b"\xff\xfd\xc9\xff\xfa\xc9Core.Hello {\"client\":\"Mist\","));
    assert!(
        out.ends_with(
            b"\xff\xfa\xc9Core.Supports.Add [\"Char.Vitals 1\"]\xff\xf0heal\r\n\xff\xfa\xc9Core.Ping\xff\xf0"
        ),
        "{out:?}"
    );
    assert!(s.profile.automation.borrow().errors.is_empty());
    s.receive(b"\xff\xfc\xc9").unwrap();
    assert!(!s.profile.automation.borrow().gmcp_enabled);
    s.lua.load("assert(next(gmcp) == nil)").exec().unwrap();
}

#[test]
fn aliases_timers_preferences_and_connection_reset() {
    let mut s = session();
    s.lua
        .load(
            r#"
        setConfig("inputLineStrictUnixEndings",true)
        setConfig("enableGMCP",false)
        tempAlias("^n$",function() send("north",false) end)
        tempTimer(0,function() send("tick",false) end)
    "#,
        )
        .exec()
        .unwrap();
    s.receive(b"\xff\xfb\xc9").unwrap();
    s.input("n;;look").unwrap();
    s.tick();
    assert_eq!(s.take_output(), b"\xff\xfe\xc9north\nlook\ntick\n");
    s.receive(b"\xff\xfb\x01").unwrap();
    s.input("n").unwrap();
    assert_eq!(s.take_output(), b"\xff\xfd\x01n\n");
    s.receive(b"unfinished\x1b[").unwrap();
    s.disconnect();
    s.connect("new.example", 1234);
    s.receive(b"connected\r\n").unwrap();
    assert!(!s.remote_echo);
    assert_eq!(s.take_display(), "connected\n");
}

#[test]
fn gmcp_drives_a_real_geyser_gauge() {
    let mut s = session();
    s.profile.windows.borrow_mut().main_window_size = Some((800, 400));
    s.lua
        .load(
            r#"
        health = Geyser.Gauge:new{name="health", x=0,y=0,width="50%",height=20}
        registerAnonymousEventHandler("gmcp.Char.Vitals", function()
            local v = gmcp.Char.Vitals
            health:setValue(v.hp, v.maxhp)
        end)
    "#,
        )
        .exec()
        .unwrap();
    s.receive(b"\xff\xfb\xc9\xff\xfa\xc9Char.Vitals {\"hp\":3,\"maxhp\":4}\xff\xf0")
        .unwrap();
    let front = s.lua.load("return health.front.name").eval::<String>().unwrap();
    assert_eq!(s.profile.windows.borrow().widgets.items[&front].size, (300, 20));
    assert!(s.profile.automation.borrow().errors.is_empty());
}

#[test]
fn an_unfinished_unicode_prompt_is_shown_only_once() {
    let mut s = session();
    s.receive("test 🎲".as_bytes()).unwrap();
    assert_eq!(s.take_display(), "test 🎲");
    s.receive(b"\x07> \xff\xf9").unwrap();
    assert_eq!(s.take_display(), "> ");
    s.receive(b"\x1b]0;ignored\x07hello\n").unwrap();
    assert_eq!(s.take_display(), "hello\n");
}

#[test]
fn nested_send_denials_are_local_to_the_request() {
    let mut s = session();
    s.lua
        .load(
            r##"
        local ok, message = denyCurrentSend()
        assert(ok == nil and message == "no command is being sent, call it from a sysDataSendRequest event handler")
        registerAnonymousEventHandler("sysDataSendRequest",function(_,cmd)
            if cmd == "outer" then
                assert(select("#", denyCurrentSend()) == 0)
                send("replacement",false)
            elseif cmd == "allow" then
                send("block",false)
            elseif cmd == "block" then
                denyCurrentSend()
            end
        end)
        send("outer;;allow;;last")
    "##,
        )
        .exec()
        .unwrap();
    assert_eq!(s.take_output(), b"replacement\r\nallow\r\nlast\r\n");
    assert!(s.profile.automation.borrow().errors.is_empty());
}

#[test]
fn naws_dimensions_survive_reconnect_but_negotiation_does_not() {
    let mut s = Session::new("test", Path::new(".")).unwrap();
    s.set_window_size(255, 30);
    for host in ["one", "two"] {
        s.connect(host, 4000);
        assert!(s.take_output().is_empty());
        s.receive(b"\xff\xfd\x1f").unwrap();
        assert_eq!(s.take_output(), b"\xff\xfb\x1f\xff\xfa\x1f\x00\xff\xff\x00\x1e\xff\xf0");
        s.disconnect();
    }
}

#[test]
fn reconnect_preserves_profile_and_discards_old_protocol_state() {
    let mut s = Session::new("test", Path::new(".")).unwrap();
    s.lua.load(r#"
        events = {}
        gmod.enableModule("test","Char.Status")
        for _, name in ipairs({"sysConnectionEvent","sysProtocolEnabled","sysProtocolDisabled","sysDisconnectionEvent"}) do
            registerAnonymousEventHandler(name,function(event, protocol)
                local host, _, connected = getConnectionInfo()
                table.insert(events, event .. ":" .. (protocol or host) .. ":" .. tostring(connected))
                if event == "sysConnectionEvent" then
                    assert(not gmcp.Char)
                    send("hello", false)
                elseif event == "sysDisconnectionEvent" then
                    assert(gmcp.Char.Status.old)
                    send("stale")
                    error("disconnect failed")
                end
            end)
        end
    "#).exec().unwrap();
    s.profile.automation.borrow_mut().errors.push("startup".into());
    s.connect("one", 4000);
    assert_eq!(s.profile.automation.borrow().errors, ["startup"]);
    s.receive(b"\xff\xfb\xc9\xff\xfa\xc9Char.Status {\"old\":true}\xff\xf0\xff\xfb\x01\xff\xfd\x1f")
        .unwrap();
    s.input("secret").unwrap();
    s.disconnect();
    s.disconnect();
    assert!(!s.remote_echo);
    assert!(s
        .profile
        .automation
        .borrow()
        .errors
        .last()
        .unwrap()
        .contains("disconnect failed"));
    assert!(s.profile.automation.borrow().peer.is_none());
    s.set_window_size(120, 40);
    assert!(s.take_output().is_empty());
    assert!(s.take_display().is_empty());
    assert_eq!(s.receive(b"late").unwrap_err().kind(), std::io::ErrorKind::NotConnected);
    s.connect("two", 4001);
    assert_eq!(s.take_output(), b"hello\r\n");
    s.receive(b"\xff\xfb\xc9\xff\xfa\xc9Char.Status {\"new\":true}\xff\xf0")
        .unwrap();
    assert!(s
        .take_output()
        .ends_with(b"\xff\xfa\xc9Core.Supports.Add [\"Char.Status 1\"]\xff\xf0"));
    assert!(s.profile.automation.borrow().errors.is_empty());
    s.lua
        .load(
            r#"
        assert(gmcp.Char.Status.new and not gmcp.Char.Status.old)
        assert(table.concat(events, ",") ==
            "sysConnectionEvent:one:true,sysProtocolEnabled:GMCP:true,sysProtocolEnabled:NAWS:true,sysProtocolDisabled:GMCP:false," ..
            "sysDisconnectionEvent::false,sysConnectionEvent:two:true,sysProtocolEnabled:GMCP:true")
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn replacing_a_live_connection_abandons_partial_telnet_and_game_lines() {
    let mut s = session();
    s.lua
        .load(
            r#"
        registerAnonymousEventHandler("sysDisconnectionEvent", function() echo("closed\n") end)
        registerAnonymousEventHandler("sysConnectionEvent", function() echo("opened\n") end)
    "#,
        )
        .exec()
        .unwrap();
    s.receive(b"partial\xff\xfb").unwrap();
    s.connect("two", 4001);
    s.receive(b"ready\n").unwrap();
    assert_eq!(s.take_display(), "closed\nopened\nready\n");
    assert!(s.take_output().is_empty());
}

#[test]
fn capture_selection_uses_utf16_positions_and_survives_nested_aliases() {
    let mut s = session();
    s.lua
        .load(
            r#"
        assert(selectCaptureGroup(1) == -1)
        assert(not pcall(selectCaptureGroup, {}))
        tempAlias("^nested$", function()
            assert(selectCaptureGroup(1) == -1)
        end)
        tempRegexTrigger("(?<first>猫) (?<second>猫) (?<face>😀)", function()
            assert(selectCaptureGroup("second") == 1)
            local text, pos, length = getSelection()
            assert(text == "猫" and pos == 6 and length == 1)
            expandAlias("nested", false)
            assert(selectCaptureGroup("4") == 1)
            text, pos, length = getSelection()
            assert(text == "😀" and pos == 8 and length == 2)
            assert(selectCaptureGroup(1) == 1 and getSelection() == "猫 猫 😀")
            assert(selectCaptureGroup(0) == -1 and selectCaptureGroup("missing") == -1)
            checked = true
        end)
    "#,
        )
        .exec()
        .unwrap();
    s.receive("😀: 猫 猫 😀\r\n".as_bytes()).unwrap();
    assert!(
        s.profile.automation.borrow().errors.is_empty(),
        "{:?}",
        s.profile.automation.borrow().errors
    );
    s.lua
        .load("assert(checked and selectCaptureGroup(1) == -1)")
        .exec()
        .unwrap();
}

#[test]
fn msdp_subscriptions_nested_values_and_lifecycle_survive_fragmented_frames() {
    let mut s = Session::new("test", Path::new(".")).unwrap();
    s.lua
        .load(
            r#"
        assert(not sendMSDP("LIST", "COMMANDS"))
        assert(not pcall(sendMSDP))
        assert(not pcall(sendMSDP, "REPORT", {}))
        setConfig("enableMSDP", true)
        log = {}
        registerAnonymousEventHandler("sysConnectionEvent", function()
            assert(next(msdp) == nil)
            assert(sendMSDP("REPORT", "ROOM", "HP"))
        end)
        registerAnonymousEventHandler("sysProtocolEnabled", function(_, protocol)
            if protocol == "MSDP" then assert(sendMSDP("REPORT", "MANA")) end
        end)
        registerAnonymousEventHandler("msdp.Char", function(event, name)
            assert(name=="msdp.Char.HP")
            table.insert(log, msdp.Char.HP)
        end)
        registerAnonymousEventHandler("msdp.Char.HP", function(event, name)
            assert(event == name and type(msdp.Char.HP)=="string")
            send("hp "..msdp.Char.HP,false)
        end)
        registerAnonymousEventHandler("sysProtocolDisabled", function(_, protocol)
            if protocol=="MSDP" then table.insert(log, "off"..msdp.Char.HP) end
        end)
    "#,
        )
        .exec()
        .unwrap();
    s.connect("local", 23);
    let report = b"\xff\xfa\x45\x01REPORT\x02ROOM\x02HP\xff\xf0";
    assert_eq!(s.take_output(), report);
    for byte in b"\xff\xfb\x45\xff\xfa\x45\x01Char.HP\x0207\x01ROOM\x02\x03\x01EXITS\x02\x05\x02n\x02w\x06\x04\x01Char.HP\x028\xff\xf0" {
        s.receive(&[*byte]).unwrap();
    }
    let out = s.take_output();
    assert!(out.starts_with(b"\xff\xfd\x45\xff\xfa\x45\x01LIST\x02COMMANDS\xff\xf0"));
    assert!(out.ends_with(b"\xff\xfa\x45\x01REPORT\x02MANA\xff\xf0hp 07\r\nhp 8\r\n"));
    s.lua
        .load("assert(msdp.ROOM.EXITS[2]=='w' and gmcp.Char==nil)")
        .exec()
        .unwrap();
    s.receive(b"\xff\xfc\x45").unwrap();
    s.lua
        .load("assert(next(msdp)==nil and table.concat(log,',')=='07,8,off8')")
        .exec()
        .unwrap();
    s.receive(b"\xff\xfb\x45\xff\xfa\x45\x01Char.HP\x029\xff\xf0").unwrap();
    s.disconnect();
    s.lua
        .load("assert(next(msdp)==nil and table.concat(log,',')=='07,8,off8,9,off9')")
        .exec()
        .unwrap();
    assert!(s.profile.automation.borrow().errors.is_empty());
    s.connect("other", 23);
    assert_eq!(s.take_output(), report);
    assert!(s.profile.automation.borrow().errors.is_empty());
}

#[test]
fn malformed_msdp_is_atomic_and_does_not_interrupt_game_text() {
    let mut s = session();
    s.receive(b"\xff\xfb\x45").unwrap();
    assert_eq!(s.take_output(), b"\xff\xfe\x45");
    s.lua.load("setConfig('enableMSDP', true)").exec().unwrap();
    s.receive(b"\xff\xfb\x45\xff\xfa\x45\x01HP\x021\xff\xf0").unwrap();
    s.receive(b"\xff\xfa\x45\x01HP\x022\x01ROOM\x02\x03\xff\xf0ok\r\n")
        .unwrap();
    s.receive(b"\xff\xfa\x45\x01HP\x023\x01bad..name\x02x\xff\xf0").unwrap();
    assert_eq!(s.take_display(), "ok\n");
    assert_eq!(s.profile.automation.borrow().errors.len(), 2);
    s.lua.load("assert(msdp.HP=='1' and msdp.ROOM==nil)").exec().unwrap();
}

#[test]
fn atcp_follows_gmcp_preference_and_updates_rooms_after_lua() {
    let mut s = session();
    s.receive(b"\xff\xfb\xc8\xff\xfa\xc8Room.Num 3\xff\xf0").unwrap();
    assert_eq!(s.take_output(), b"\xff\xfe\xc8");
    assert!(s.profile.map.borrow().player_room.is_none());
    s.lua
        .load(
            r#"
        assert(not sendATCP("hello"))
        setConfig("enableGMCP",false)
        log = {}
        registerAnonymousEventHandler("sysProtocolEnabled",function(_,name)
            if name=="ATCP" then assert(sendATCP("request", "room")) end
        end)
        registerAnonymousEventHandler("RoomNum",function(event,arg)
            assert(event=="RoomNum" and atcp.RoomNum==arg)
            table.insert(log,arg)
        end)
        registerAnonymousEventHandler("sysProtocolDisabled",function(_,name)
            if name=="ATCP" then table.insert(log,atcp.RoomNum) end
        end)
    "#,
        )
        .exec()
        .unwrap();
    for byte in b"\xff\xfb\xc8\xff\xfb\xc8\xff\xfa\xc8Room.Num 42\xff\xf0\xff\xfa\xc8Room.Brief The\nOld\n Mill\xff\xf0"
    {
        s.receive(&[*byte]).unwrap();
    }
    let bytes = s.take_output();
    assert!(bytes.starts_with(b"\xff\xfd\xc8\xff\xfa\xc8hello Mist "));
    assert!(bytes.ends_with(b"\xff\xf0\xff\xfa\xc8request room\xff\xf0"));
    assert_eq!(s.profile.map.borrow().player_room, Some(42));
    s.lua
        .load("assert(atcp.RoomBrief=='The Old Mill' and table.concat(log)== '42')")
        .exec()
        .unwrap();
    s.receive(b"\xff\xfd\xc8\xff\xfc\xc8").unwrap();
    assert_eq!(s.take_output(), b"\xff\xfb\xc8\xff\xfe\xc8");
    s.lua.load("assert(sendATCP('ping', 2))").exec().unwrap();
    assert_eq!(s.take_output(), b"\xff\xfa\xc8ping 2\xff\xf0");
    s.receive(b"\xff\xfe\xc8").unwrap();
    s.lua
        .load("assert(not sendATCP('ping') and next(atcp)==nil and table.concat(log)== '4242')")
        .exec()
        .unwrap();
    assert!(s.profile.automation.borrow().errors.is_empty());
}

#[test]
fn atcp_cannot_raise_local_lifecycle_events_or_leak_across_sessions() {
    let mut s = session();
    s.lua.load("setConfig('enableGMCP',false); n=0; registerAnonymousEventHandler('sysConnectionEvent',function() n=n+1 end)").exec().unwrap();
    s.receive(b"\xff\xfb\xc8\xff\xfa\xc8sys.ConnectionEvent bad\xff\xf0\xff\xfa\xc8Char.Vitals hp:37\xff\xf0")
        .unwrap();
    s.lua.load("assert(n==0 and atcp.CharVitals=='hp:37')").exec().unwrap();
    assert_eq!(s.profile.automation.borrow().errors.len(), 1);
    s.disconnect();
    s.connect("other", 23);
    s.lua
        .load("assert(n==1 and next(atcp)==nil and not sendATCP('ping'))")
        .exec()
        .unwrap();
}

#[test]
fn colour_triggers_capture_runs_with_utf16_columns_and_expire_per_line() {
    let mut s = session();
    s.lua
        .load(
            r#"
        assert(not tempAnsiColorTrigger(-1,-1,""))
        assert(not tempAnsiColorTrigger(256,""))
        tempAnsiColorTrigger(1,function()
            assert(#matches==2 and matches[1]=='one' and matches[2]=='two')
            assert(selectCaptureGroup(2)==1)
            local value,column=getSelection()
            assert(value=='two' and column==6)
            send('ansi',false)
        end,1)
        tempColorTrigger(4,-1,"send('legacy',false)",1)
        tempAnsiColorTrigger(-1,4,"send('blue',false)",1)
        tempAnsiColorTrigger(196,-2,"send('bright',false)",1)
    "#,
        )
        .exec()
        .unwrap();
    for chunk in "😀\x1b[31mone\x1b[0m-\x1b[31;44mtwo\x1b[0m\r\n".as_bytes().chunks(2) {
        s.receive(chunk).unwrap();
    }
    assert_eq!(s.take_output(), b"ansi\r\nlegacy\r\nblue\r\n");
    s.receive(b"\x1b[31mmiss\x1b[38;5;196mhit\x1b[0m\r\n").unwrap();
    assert_eq!(s.take_output(), b"bright\r\n");
    assert!(!s.profile.automation.borrow().needs_line_styles());
    assert!(s.profile.automation.borrow().errors.is_empty());
}

#[test]
fn session_log_tracks_committed_rows_and_omits_hidden_input() {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::new("logging", home.path()).unwrap();
    s.connect("localhost", 4000);
    s.set_window_size(103, 37);
    s.lua
        .load(
            r#"
        assert(getColumnCount()==103 and getRowCount()==37)
        appendLog("ignored")
        local ok, _, path, code=startLogging(true)
        assert(ok and code==1)
        logfile=path
        local again, _, same, status=startLogging(true)
        assert(not again and same==path and status==-1)
        tempExactMatchTrigger("café",function()
            assert(not isPrompt())
            appendLog("matched\n")
            echo("echoed\n")
        end)
        tempPromptTrigger(function()
            assert(isPrompt())
            appendLog("prompt\n")
        end)
    "#,
        )
        .exec()
        .unwrap();
    for b in b"\x1b[31mcaf\xc3\xa9\x1b[0m\r\nHP> \xff\xf9" {
        s.receive(&[*b]).unwrap();
    }
    s.receive(b"\xff\xfb\x01").unwrap();
    s.input("private").unwrap();
    s.receive(b"private\r\n\xff\xfc\x01").unwrap();
    s.receive(b"a\x1b[8mhide\x1b[0mb\n").unwrap();
    s.lua
        .load(
            r#"
        local ok,_,path,code=startLogging(false)
        assert(ok and path==logfile and code==0)
        local second,_,nothing,status=startLogging(false)
        assert(not second and nothing==nil and status==-2)
        appendLog("after")
    "#,
        )
        .exec()
        .unwrap();
    assert!(s.profile.automation.borrow().errors.is_empty());
    let log = s.lua.globals().get::<String>("logfile").unwrap();
    assert!(Path::new(&log).starts_with(home.path().join("logs")));
    assert_eq!(
        std::fs::read_to_string(log).unwrap(),
        "cafématched\nechoed\nHP> prompt\na    b\n"
    );
}

#[test]
fn negotiated_charset_applies_to_text_in_the_same_packet() {
    let mut s = session();
    s.receive(b"before\n\xff\xfb\x2a\xff\xfa\x2a\x01;CP437\xff\xf0\xe3\n")
        .unwrap();
    assert_eq!(s.take_output(), b"\xff\xfd\x2a\xff\xfa\x2a\x02CP437\xff\xf0");
    assert_eq!(s.take_display(), "before\nπ\n");
}

#[test]
fn server_encoding_controls_charset_commands_text_and_reconnects() {
    let mut s = session();
    s.lua
        .load(
            r#"
        assert(getServerEncoding()=="UTF-8" and getServerEncodingsList()[1]=="ASCII")
        assert(setServerEncoding("latin1"))
        assert(not setServerEncoding("utf-16"))
        assert(getServerEncoding()=="ISO-8859-1")
        tempExactMatchTrigger("caféÿ",function()
            send("ÿ",false)
            assert(setServerEncoding("Shift_JIS"))
            send("あ",false)
        end)
    "#,
        )
        .exec()
        .unwrap();
    s.receive(b"\xff\xfb\x2a\xff\xfa\x2a\x01;UTF-8;iso-8859-1\xff\xf0")
        .unwrap();
    assert_eq!(s.take_output(), b"\xff\xfd\x2a\xff\xfa\x2a\x02iso-8859-1\xff\xf0");
    s.receive(b"caf\xe9\xff\xff\n").unwrap();
    s.receive(b"\x82").unwrap();
    s.receive(b"\xa0\n").unwrap();
    assert_eq!(s.take_display(), "caféÿ\nあ\n");
    assert_eq!(s.take_output(), b"\xff\xff\r\n\x82\xa0\r\n");
    s.disconnect();
    s.connect("example.invalid", 4000);
    s.receive(b"\x82\xa0\n").unwrap();
    assert_eq!(s.take_display(), "あ\n");
}

#[test]
fn password_input_uses_selected_encoding_without_exposing_rejected_text() {
    let mut s = session();
    s.lua.load("assert(setServerEncoding('latin1'))").exec().unwrap();
    s.receive(b"\xff\xfb\x01").unwrap();
    s.take_output();
    s.input("ÿ").unwrap();
    s.input("sensitive🙂").unwrap();
    assert_eq!(s.take_output(), b"\xff\xff\r\n");
    let state = s.profile.automation.borrow();
    assert_eq!(state.errors.len(), 1);
    assert!(!state.errors[0].contains("sensitive"));
    assert!(state.command_echoes.is_empty());
}

#[test]
fn telnet_protocol_channel102_preserves_last_values_until_disconnect() {
    let mut s = session();
    s.lua
        .load(
            r#"
            local ok, msg = sendTelnetChannel102("ab")
            assert(not ok and msg:find("102 subchannel support has not been enabled", 1, true))
            messages = 0
            registerAnonymousEventHandler("channel102Message",function(_, key, value)
                assert(key == 5 and value == 3 and channel102[key] == value)
                messages = messages + 1
            end)
        "#,
        )
        .exec()
        .unwrap();
    s.receive(b"\xff\xfd\x66").unwrap();
    for replacement in ["nil", "'broken'", "{[9]=1}"] {
        s.lua
            .load(format!("channel102 = {replacement}; held = channel102"))
            .exec()
            .unwrap();
        s.receive(b"\xff\xfa\x66\x05\x03\xff\xf0").unwrap();
        s.lua.load("assert(channel102[5] == 3)").exec().unwrap();
    }
    s.receive(b"\xff\xfe\x66\xff\xfa\x66\x05\x04\xff\xf0").unwrap();
    s.lua
        .load(
            r#"
            assert(messages == 3 and held == channel102 and held[9] == 1 and held[5] == 3)
            assert(not sendTelnetChannel102("ab"))
        "#,
        )
        .exec()
        .unwrap();
    assert_eq!(s.take_output(), b"\xff\xfb\x66\xff\xfc\x66");
    s.disconnect();
    s.lua.load("assert(next(channel102) == nil)").exec().unwrap();
    assert!(s.profile.automation.borrow().errors.is_empty());
}

#[test]
fn telnet_protocol_line_mode_refusals_and_terminal_notifications() {
    let mut s = session();
    s.lua
        .load(
            r#"
            seen = {}
            for _, event in ipairs({"sysProtocolEnabled","sysProtocolDisabled","sysProtocolRejected"}) do
                registerAnonymousEventHandler(event, function(name, protocol)
                    table.insert(seen, name .. ":" .. protocol)
                end)
            end
            setConfig("enableNAWS", false)
        "#,
        )
        .exec()
        .unwrap();
    s.receive(b"\xff\xfd\x22\xff\xfb\x22\xff\xfb\x03\xff\xfd\x1f").unwrap();
    assert_eq!(s.take_output(), b"\xff\xfc\x22\xff\xfe\x22\xff\xfe\x03\xff\xfc\x1f");
    s.lua.load("setConfig('enableNAWS', true)").exec().unwrap();
    s.receive(b"\xff\xfd\x1f\xff\xfd\x1f").unwrap();
    assert!(s.take_output().starts_with(b"\xff\xfb\x1f\xff\xfa\x1f"));
    s.lua
        .load(
            r#"
            assert(table.concat(seen, ",") ==
                "sysProtocolRejected:LINEMODE,sysProtocolRejected:LINEMODE," ..
                "sysProtocolRejected:SUPPRESS_GO_AHEAD,sysProtocolDisabled:NAWS,sysProtocolEnabled:NAWS")
        "#,
        )
        .exec()
        .unwrap();
    assert!(s.profile.automation.borrow().errors.is_empty());
}

#[test]
fn telnet_protocol_offers_respect_profile_changes_in_both_directions() {
    let s = Session::new("test", Path::new(".")).unwrap();
    s.lua
        .load(
            r#"
            local seen = {}
            for _, event in ipairs({"sysProtocolEnabled","sysProtocolDisabled"}) do
                registerAnonymousEventHandler(event, function(name, protocol)
                    table.insert(seen, name .. ":" .. protocol)
                end)
            end
            local function expect(verb, option, expected)
                seen = {}
                assert(feedTelnet(string.char(255, verb, option)))
                assert(table.concat(seen, ",") == expected, option .. " " .. table.concat(seen, ","))
            end
            for _, row in ipairs({
                {251,201,"GMCP"}, {251,42,"CHARSET"}, {253,39,"NEW_ENVIRON","enableNEWENVIRON"},
                {251,70,"MSSP"}, {253,70,"MSSP"}, {251,69,"MSDP"}, {253,69,"MSDP"},
                {251,90,"MSP"}, {253,90,"MSP"}, {251,91,"MXP"}, {253,91,"MXP"},
            }) do
                local verb, option, name = row[1], row[2], row[3]
                local setting = row[4] or "enable" .. name
                setConfig(setting, true)
                expect(verb, option, "sysProtocolEnabled:" .. name)
                expect(verb, option, "")
                setConfig(setting, false)
                expect(verb, option, "sysProtocolDisabled:" .. name)
                expect(verb, option, "")
                setConfig(setting, true)
            end
            for _, row in ipairs({{253,201,"GMCP"}, {253,42,"CHARSET"}, {251,39,"NEW_ENVIRON"}}) do
                expect(row[1], row[2], "sysProtocolEnabled:" .. row[3])
                expect(row[1] == 253 and 252 or 254, row[2], "sysProtocolDisabled:" .. row[3])
            end
            for _, verb in ipairs({251,253}) do
                setConfig("enableGMCP", false)
                expect(verb, 200, "sysProtocolEnabled:ATCP")
                expect(verb == 251 and 254 or 252, 200, "sysProtocolDisabled:ATCP")
                expect(verb, 200, "sysProtocolEnabled:ATCP")
                setConfig("enableGMCP", true)
                expect(verb, 200, "sysProtocolDisabled:ATCP")
                expect(verb, 200, "")
            end
        "#,
        )
        .exec()
        .unwrap();
    assert!(s.profile.automation.borrow().errors.is_empty());
}

#[test]
fn telnet_protocol_disabled_reoffer_blocks_pipelined_data() {
    let mut s = session();
    s.receive(b"\xff\xfb\xc9").unwrap();
    s.take_output();
    s.lua.load("setConfig('enableGMCP', false)").exec().unwrap();
    s.receive(b"\xff\xfb\xc9\xff\xfa\xc9Room.Info {\"id\":1}\xff\xf0")
        .unwrap();
    assert_eq!(s.take_output(), b"\xff\xfe\xc9");
    s.lua
        .load("assert(gmcp.Room == nil and not sendGMCP('ping'))")
        .exec()
        .unwrap();
}

#[test]
fn channel102_is_binary_bidirectional_and_limited_to_its_connection() {
    let mut s = session();
    s.lua
        .load(
            r#"
        assert(not sendTelnetChannel102("aa"))
        enabled,disabled=0,0
        registerAnonymousEventHandler("sysProtocolEnabled",function(_,name)
            if name=="channel102" then enabled=enabled+1 end
        end)
        registerAnonymousEventHandler("sysProtocolDisabled",function(_,name)
            if name=="channel102" then disabled=disabled+1 end
        end)
        registerAnonymousEventHandler("channel102Message",function(_,key,value)
            assert(channel102[key]==value and key==255 and value==0)
            assert(not sendTelnetChannel102("abc"))
            assert(sendTelnetChannel102(string.char(value,key)))
        end)
    "#,
        )
        .exec()
        .unwrap();
    for byte in b"\xff\xfb\x66\xff\xfd\x66\xff\xfc\x66\xff\xfa\x66\xff\xff\0\xff\xf0" {
        s.receive(&[*byte]).unwrap();
    }
    assert_eq!(
        s.take_output(),
        b"\xff\xfd\x66\xff\xfb\x66\xff\xfe\x66\xff\xfa\x66\0\xff\xff\xff\xf0"
    );
    s.disconnect();
    s.lua
        .load("assert(enabled==1 and disabled==1 and next(channel102)==nil and not sendTelnetChannel102('aa'))")
        .exec()
        .unwrap();
    assert!(s.profile.automation.borrow().errors.is_empty());
}

#[test]
fn extra_telnet_options_deliver_unescaped_binary_subnegotiations() {
    let mut s = session();
    s.lua
        .load(
            r#"
        assert(not addSupportedTelnetOption(256))
        addSupportedTelnetOption(150)
        registerAnonymousEventHandler("sysTelnetEvent",function(_,verb,opt,data)
            if verb==250 then packet={verb,opt,data} else offer=data end
        end)
    "#,
        )
        .exec()
        .unwrap();
    s.receive(b"\xff\xfb\x96\xff\xfa\x96\0\xff\xff\xff\xf0").unwrap();
    assert_eq!(s.take_output(), b"\xff\xfd\x96");
    s.lua
        .load("assert(offer==string.char(255,251,150) and packet[1]==250 and packet[2]==150 and packet[3]==string.char(0,255))")
        .exec()
        .unwrap();
}

#[test]
fn offline_gmcp_merges_without_negotiating_or_relaxing_live_checks() {
    let mut s = Session::new("test", Path::new(".")).unwrap();
    s.lua
        .load(
            r#"
        setMergeTables("MergeSpec.Status")
        local function feed(payload)
            assert(feedTelnet("<T_IAC><T_SB><O_GMCP>MergeSpec.Status "..payload.."<T_IAC><T_SE>"))
        end
        feed('{"hp":1}')
        assert(gmcp.MergeSpec.Status.hp == 1)
        feed('"dead"')
        assert(gmcp.MergeSpec.Status == "dead" and gmcp.MergeSpec.__needMerge == nil)
        feed('{"hp":2}')
        assert(gmcp.MergeSpec.Status.hp == 2)
        assert(feedTelnet('<T_IAC><T_SB><O_GMCP>Mist.OIDC.Token "private"<T_IAC><T_SE>'))
        assert(gmcp.Mist == nil)
        setConfig("enableGMCP", false)
        feed('{"hp":3}')
        assert(gmcp.MergeSpec.Status.hp == 2)
        setConfig("enableGMCP", true)
    "#,
        )
        .exec()
        .unwrap();
    assert!(!s.profile.automation.borrow().gmcp_enabled);
    assert!(s.take_output().is_empty());
    s.connect("example.invalid", 4000);
    s.receive(b"\xff\xfa\xc9MergeSpec.Status 7\xff\xf0").unwrap();
    s.lua.load("assert(gmcp.MergeSpec == nil)").exec().unwrap();
}

#[test]
fn offline_telnet_runs_real_protocol_handlers_and_never_sends_replies() {
    let mut s = Session::new("test", Path::new(".")).unwrap();
    s.lua
        .load(
            r#"
        assert(not sendSocket("offline"))
        assert(select(2,feedTelnet("")):match("version 2"))
        assert(feedTelnet("<T_IAC><T_WILL>"))
        assert(feedTelnet("<O_GMCP><T_IAC><T_SB><O_GMCP>Char.Vitals {\"hp\":14}<T_IAC><T_SE>"))
        assert(gmcp.Char.Vitals.hp==14)
        assert(feedTelnet("offline<LF>partial<T_IAC>"))
    "#,
        )
        .exec()
        .unwrap();
    assert_eq!(s.take_display(), "offline\npartial");
    assert!(s.take_output().is_empty());
    s.connect("example.invalid", 4000);
    s.lua
        .load("assert(not feedTelnet('oops') and gmcp.Char==nil)")
        .exec()
        .unwrap();
    s.receive(b"real\n").unwrap();
    assert_eq!(s.take_display(), "real\n");
    assert!(s.take_output().is_empty());
}

#[test]
fn fed_text_is_synchronous_encoded_and_preserves_outer_captures() {
    let mut s = session();
    s.lua
        .load(
            r#"
        assert(setServerEncoding("latin1"))
        assert(not feedTriggers("🙂"))
        assert(not pcall(feedTriggers,"x","yes"))
        assert(select('#',feedTriggers(""))==1)
        tempRegexTrigger("^outer (.*)$",function()
            send("start",false)
            assert(feedTriggers("caf"))
            assert(feedTriggers(string.char(233,0,13,10),false))
            assert(inner and matches[2]=="ok" and getCurrentLine()=="outer ok")
            send("end",false)
        end)
        tempExactMatchTrigger("café",function() inner=true;send("inside",false) end)
    "#,
        )
        .exec()
        .unwrap();
    s.receive(b"outer ok\n").unwrap();
    assert_eq!(s.take_output(), b"start\r\ninside\r\nend\r\n");
    assert_eq!(s.take_display(), "outer ok\ncafé\n");
    assert!(s.profile.automation.borrow().errors.is_empty());
}

#[test]
fn recursive_feeds_stop_and_subsequent_feeds_still_work() {
    let mut s = session();
    s.lua
        .load(
            r#"
        tempExactMatchTrigger("loop",function() feedTriggers("loop\n") end)
        assert(feedTriggers("loop\n"))
        assert(feedTriggers("done\n"))
    "#,
        )
        .exec()
        .unwrap();
    assert!(s.take_display().ends_with("done\n"));
    assert!(s
        .profile
        .automation
        .borrow()
        .errors
        .iter()
        .any(|e| e.contains("recursive game data")));
}

#[test]
fn raw_socket_sends_are_ordered_and_latency_resets() {
    let mut s = session();
    s.lua
        .load(
            r#"
        assert(getNetworkLatency()==0)
        send("look",false)
        assert(sendSocket("<T_IAC><T_NOP><NUL>",true))
        assert(sendSocket("<LF>"..string.char(255)))
    "#,
        )
        .exec()
        .unwrap();
    assert_eq!(s.take_output(), b"look\r\n\xff\xf1\0<LF>\xff");
    s.receive(b"reply\n").unwrap();
    s.lua.load("assert(getNetworkLatency()>0)").exec().unwrap();
    s.disconnect();
    s.lua.load("assert(getNetworkLatency()==0)").exec().unwrap();
}

#[test]
fn complex_trigger_colors_regex_subgroups_and_ansi_runs() {
    let mut s = session();
    s.lua
        .load(
            r##"
        assert(tempComplexRegexTrigger("mark","x(y)","",0,0,0,0,1,"#123456","transparent",0,0,0))
        assert(tempComplexRegexTrigger("ansi","ANSI_COLORS_F{001}_B{IGNORE}","",0,"","",0,0,0,"#654321",0,0,0))
    "##,
        )
        .exec()
        .unwrap();
    s.receive(b"xyxy\x1b[31mred\x1b[0m\n").unwrap();
    let windows = s.profile.windows.borrow();
    let line = &windows.main.buffer.lines[0].format;
    let fg = mud_core::Color::rgb(0x12, 0x34, 0x56);
    let bg = mud_core::Color::rgb(0x65, 0x43, 0x21);
    assert_ne!(line[0].fg, fg);
    assert_eq!(line[1].fg, fg);
    assert_eq!(line[3].fg, fg);
    assert_ne!(line[3].bg, bg);
    assert!(line[4..7].iter().all(|cell| cell.bg == bg));
}

#[test]
fn local_audio_resumes_replaces_and_rejects_stale_events() {
    let mut s = session();
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("profile");
    std::fs::create_dir_all(root.join("media")).unwrap();
    for path in ["profile/media/test.wav", "outside.wav"] {
        std::fs::write(temp.path().join(path), b"RIFF....WAVE").unwrap();
    }
    s.profile.automation.borrow_mut().media.home = Some(root);
    s.lua
        .load(
            r#"
        assert(not playSoundFile("../../outside.wav"))
        assert(playMusicFile("test.wav",25))
        assert(pauseMusic() and #getPausedMusic()==1 and #getPlayingMusic()==0)
        assert(playMusicFile("test.wav") and getPlayingMusic()[1].volume==25)
        assert(updateMusic{name="test.wav",volume=85} and getPlayingMusic()[1].volume==85)
        assert(playSoundFile{name="test.wav",key="bell"})
        assert(playSoundFile{name="test.wav",key="bell"})
        assert(#getPlayingSounds()==1 and stopMusic())
    "#,
        )
        .exec()
        .unwrap();
    mud_lua::automation::media::report(&s.lua, &s.profile.automation, 2, "end");
    s.lua
        .load(
            r#"
        assert(#getPlayingSounds()==1 and stopSounds{key="bell"})
        assert(tempComplexRegexTrigger("alarm","^alert$",function() end,0,0,0,0,0,0,0,"test.wav",0,0,1))
    "#,
        )
        .exec()
        .unwrap();
    s.receive(b"alert\n").unwrap();
    s.lua
        .load("assert(#getPlayingSounds()==1 and stopSounds() and purgeMediaCache())")
        .exec()
        .unwrap();
    assert!(s.profile.automation.borrow().media.active().is_empty());
}

#[test]
fn local_video_targets_and_audio_use_separate_channels() {
    let s = session();
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("media");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("intro.mp4"), b"\0\0\0\x20ftypisom").unwrap();
    std::fs::write(dir.join("bell.wav"), b"RIFF....WAVE").unwrap();
    s.profile.automation.borrow_mut().media.home = Some(home.path().to_owned());
    s.lua
        .load(
            r#"
        assert(loadVideoFile{name="intro.mp4"})
        assert(not playSoundFile("intro.mp4"))
        assert(not playVideoFile{name="intro.mp4",key="one",stream=true})
        assert(playSoundFile{name="bell.wav",key="one"})
        assert(playVideoFile{name="intro.mp4",key="one",tag="cutscene"})
        assert(playVideoFile{name="intro.mp4",key="two"})
        assert(playVideoFile{name="intro.mp4",key="two",["continue"]=false})
        assert(#getPlayingVideos()==2)
        assert(pauseVideos{tag="cutscene"} and #getPausedVideos()==1)
        assert(stopVideos{key="two"} and #getPlayingVideos()==0)
        assert(playVideoFile{name="intro.mp4",key="one"})
        assert(#getPausedVideos()==0 and getPlayingVideos()[1].tag=="cutscene")
        assert(#getPlayingSounds()==1)
    "#,
        )
        .exec()
        .unwrap();
    let media = s.profile.automation.borrow().media.active();
    assert_eq!(media.len(), 2);
    assert_eq!(media[&2].mime, "video/mp4");
}

#[test]
fn session_log_formats_are_selected_per_file_and_html_is_inert() {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::new("logging", home.path()).unwrap();
    s.connect("localhost", 4000);
    s.lua
        .load(
            r#"
        setConfig("logInHTML", true)
        setConfig("logTimestamps", true)
        local ok, _, path = startLogging(true)
        assert(ok and path:match("%.html$"))
        htmlpath = path
        setConfig("logInHTML", false)
        appendLog("<img src=x> &\n")
        echo("</body>\n")
    "#,
        )
        .exec()
        .unwrap();
    for b in "\x1b[3;38;2;10;50;90m<script>🌊&\x1b[0m\x1b[8msecret\x1b[0m\nHP> ".as_bytes() {
        s.receive(&[*b]).unwrap();
    }
    s.receive(b"\xff\xf9").unwrap();
    s.lua
        .load(
            r#"
        appendLog("after prompt")
        assert(startLogging(false))
        local ok, _, path = startLogging(true)
        assert(ok and path:match("%.txt$"))
        txtpath = path
    "#,
        )
        .exec()
        .unwrap();
    s.receive(b"next\n").unwrap();
    s.lua.load("assert(startLogging(false))").exec().unwrap();
    let read = |key| std::fs::read_to_string(s.lua.globals().get::<String>(key).unwrap()).unwrap();
    let html = read("htmlpath");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = s.lua.globals().get::<String>("htmlpath").unwrap();
        assert_eq!(std::fs::metadata(path).unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert!(html.starts_with("<!doctype html>"));
    assert!(html.contains("default-src 'none'"));
    assert!(html.contains("&lt;img src=x&gt; &amp;\n&lt;/body&gt;\n"));
    assert!(html.contains("color: rgb(10,50,90)") && html.contains("font-style: italic;"));
    assert!(html.contains("&lt;script&gt;🌊&amp;"));
    assert!(!html.contains("secret") && !html.contains("<script>"));
    assert!(html.contains("<html>") && html.contains("<title>MUD session — logging</title>"));
    assert!(html.contains("font-family: '") && html.contains("</span><br>"));
    assert!(html.ends_with("HP&gt; </span>after prompt</div></body></html>\n"));
    assert_eq!(html.matches("rgb(200,150,0)").count(), 2);
    let text = read("txtpath");
    assert_eq!(&text[13..], "next\n");
    assert_eq!(&text[2..3], ":");
    assert_eq!(&text[8..9], ".");
}

#[test]
fn inferred_password_is_one_shot_and_telnet_echo_takes_precedence() {
    let mut s = session();
    s.lua
        .load(r#"tempAlias(".*",function() intercepted=true end)"#)
        .exec()
        .unwrap();
    s.receive(b"Account Pass").unwrap();
    s.receive(b"word: ").unwrap();
    assert!(s.remote_echo);
    s.input("canary").unwrap();
    assert!(!s.remote_echo);
    s.input("connect player canary").unwrap();
    assert_eq!(s.take_output(), b"canary\r\nconnect player canary\r\n");
    s.receive(b"\r\nPassword:\xff\xf9\xff\xfb\x01").unwrap();
    s.input("canary").unwrap();
    assert!(s.remote_echo);
    s.receive(b"canary\xff\xfc\x01\r\nWelcome!\r\n").unwrap();
    let output = s.take_display();
    assert!(!output.contains("canary"));
    assert!(output.contains("Welcome!"));
    assert!(!s.remote_echo);
    s.lua.load("assert(not intercepted)").exec().unwrap();
    s.input("look").unwrap();
    s.lua.load("assert(intercepted)").exec().unwrap();
}

#[test]
fn chat_about_passwords_does_not_hide_typing() {
    for line in [
        "Bob says: what is the password?",
        "[gossip] Bob: pin?",
        "Bob tells you: password:",
        "Bob: Password:",
        "Bob says 'password>",
    ] {
        let wire = format!("{line}\r\nHP: 10\r\n");
        for chunk in [1, 5, wire.len()] {
            let mut s = session();
            s.lua
                .load(r#"tempAlias("^look$",function() intercepted=true end)"#)
                .exec()
                .unwrap();
            for part in wire.as_bytes().chunks(chunk) {
                s.receive(part).unwrap();
            }
            assert!(!s.remote_echo, "{line} in {chunk}");
            s.input("look").unwrap();
            s.lua.load("assert(intercepted)").exec().unwrap();
        }
    }
    for wire in [
        "Password:\r\n",
        "Password: ",
        "Account Password: ",
        "Game password: ",
        "\r\nPlease enter your password:\r\n",
        "What is your password?\r\n",
        "Enter the PIN>\r\n\r\n",
        "[Hero] password: \u{0}",
    ] {
        for chunk in [1, 5, wire.len()] {
            let mut s = session();
            for part in wire.as_bytes().chunks(chunk) {
                s.receive(part).unwrap();
            }
            assert!(s.remote_echo, "{wire:?} in {chunk}");
        }
    }
    // The game's own word for it outranks the text.
    let mut s = session();
    s.receive(b"\xff\xfb\x01Bob tells you: password:\r\nHP: 10\r\n")
        .unwrap();
    assert!(s.remote_echo);
}

#[test]
fn a_password_echoed_after_an_inferred_prompt_is_not_shown() {
    for wire in [
        "canary\r\nWelcome back, canary!\r\n",
        "\r\ncanary\r\nWelcome back, canary!\r\n",
    ] {
        for chunk in [1, 4, wire.len()] {
            let mut s = session();
            s.receive(b"Password: ").unwrap();
            s.input("canary").unwrap();
            assert!(!s.remote_echo);
            let mut shown = String::new();
            for part in wire.as_bytes().chunks(chunk) {
                s.receive(part).unwrap();
                shown += &s.take_display();
            }
            // Only the line where an echo can be is filtered.
            assert_eq!(shown.matches("canary").count(), 1, "{chunk}: {shown}");
            assert!(shown.contains("Welcome back, canary!"), "{chunk}: {shown}");
        }
    }
    // Nothing that looks like the start of an echo is lost.
    let mut s = session();
    s.receive(b"Password: ").unwrap();
    s.input("canary").unwrap();
    s.receive(b"\r\ncan").unwrap();
    s.input("look").unwrap();
    s.receive(b" you\r\n").unwrap();
    let shown = s.take_display();
    assert!(shown.contains("can you"), "{shown}");
}

#[test]
fn a_compressed_burst_is_handled_in_steps() {
    use std::io::Write;
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    z.write_all(&b"\n".repeat(1 << 20)).unwrap();
    z.write_all(b"the end\r\n").unwrap();
    let wire = [b"\xff\xfb\x56\xff\xfa\x56\xff\xf0".as_slice(), &z.finish().unwrap()].concat();
    let mut s = session();
    let (mut steps, mut seen) = (1, 0);
    s.receive_step(&wire, |bytes| seen += bytes.len()).unwrap();
    assert!(s.receiving() && seen < 200 * 1024, "{seen}");
    while s.receiving() {
        // The player is served in between.
        s.input("look").unwrap();
        assert!(s.take_output().ends_with(b"look\r\n"));
        s.receive_step(&[], |bytes| seen += bytes.len()).unwrap();
        steps += 1;
    }
    assert!(steps > 5 && seen > 1 << 20, "{steps} {seen}");
    assert!(s.take_display().contains("the end"));
    // A connection that ends in the middle leaves nothing behind.
    s.disconnect();
    s.connect("example.invalid", 4000);
    s.receive_step(&wire, |_| {}).unwrap();
    assert!(s.receiving());
    s.disconnect();
    assert!(!s.receiving());
}

#[test]
fn text_before_the_echo_returns_is_shown_without_the_password() {
    // Tsunami sends its character menu, then turns echo back on for the prompt.
    let wire = b"\r\n\r\n [ Characters ]\r\n   (1) Pilot can carry\r\ncanary\r\n\xff\xfc\x01-- [ Select ] --> \xff\xf9";
    for chunk in [1, 3, 7, wire.len()] {
        let mut s = session();
        s.receive(b"\xff\xfb\x01Account Password: \xff\xf9").unwrap();
        s.input("canary").unwrap();
        for part in wire.chunks(chunk) {
            s.receive(part).unwrap();
        }
        let shown = s.take_display();
        assert!(
            shown.contains("(1) Pilot can carry") && shown.contains("Select"),
            "{chunk}: {shown}"
        );
        assert!(!shown.contains("canary") && !s.remote_echo, "{chunk}: {shown}");
    }
    // A refused password is explained and asked again with echo still off.
    let mut s = session();
    s.receive(b"\xff\xfb\x01Password: \xff\xf9").unwrap();
    s.input("canary").unwrap();
    s.receive(b"\r\nWrong password.\r\nPassword again: c\xff\xf9").unwrap();
    let shown = s.take_display();
    assert!(
        shown.contains("Wrong password.") && shown.contains("Password again: c"),
        "{shown}"
    );
    assert!(s.remote_echo);
    // Echo returning settles the same doubt.
    s.input("canary").unwrap();
    s.receive(b"\r\nYou can\xff\xfc\x01 play\r\n").unwrap();
    assert!(s.take_display().contains("You can play"));
}

#[test]
fn bursts_preserve_trigger_snapshots_and_order() {
    let wire = format!(
        "{}\x1b]8;;send:n\x07north\x1b]8;;\x07\npartial",
        "\x1b[31mred\x1b[0m\n".repeat(32)
    );
    let run = |chunk| {
        let mut s = session();
        s.lua
            .load(
                r#"
            tempExactMatchTrigger("red", function()
                selectString("red",1)
                setFgColor(0,255,0)
            end)
            tempAnsiColorTrigger(1,function()
                assert(matches[1]=="red")
                send("original",false)
            end)
        "#,
            )
            .exec()
            .unwrap();
        for block in wire.as_bytes().chunks(chunk) {
            s.receive(block).unwrap();
        }
        assert!(s.profile.automation.borrow().errors.is_empty());
        let output = s.take_output();
        assert_eq!(output, b"original\r\n".repeat(32));
        let display = s.take_display();
        let windows = s.profile.windows.borrow();
        let buffer = &windows.main.buffer;
        assert_eq!(buffer.pending_line(), "partial");
        // Link handles are unique across sessions. Compare the resolved target.
        let id = buffer.lines[32].format[0].uri_hint;
        assert_eq!(buffer.link_hint(id).unwrap().commands[0].command, "n");
        assert!(buffer.lines[32].format.iter().all(|cell| cell.uri_hint == id));
        (
            output,
            display,
            buffer
                .lines
                .iter()
                .take(32)
                .map(|l| (l.text.clone(), l.format.clone()))
                .collect::<Vec<_>>(),
        )
    };
    assert_eq!(run(wire.len()), run(3));
}

#[test]
fn failed_offline_stream_does_not_poison_the_next_recording() {
    let mut s = Session::new("test", Path::new(".")).unwrap();
    s.lua
        .load(
            r#"
        assert(not pcall(feedTelnet, string.char(255,251,86,255,250,86,255,240).."invalid"))
        assert(feedTelnet("next<LF>"))
    "#,
        )
        .exec()
        .unwrap();
    assert_eq!(s.take_display(), "next\n");
}

#[test]
fn capture_tables_exist_before_dispatch_and_are_fresh_for_each_fire() {
    let s = Session::new("test", Path::new(".")).unwrap();
    s.lua
        .load(
            r#"
        assert(next(matches)==nil and next(multimatches)==nil)
        local kept={}
        tempTrigger("first",function() multimatches="assigned by trigger" end)
        tempTrigger("first",function() kept[#kept+1]=multimatches end)
        assert(feedTriggers("first\nfirst\n"))
        assert(#kept==2 and next(kept[1])==nil and kept[1]~=kept[2])
        assert(next(matches)==nil and next(multimatches)==nil)
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn bursts_match_short_reads_across_line_kinds() {
    let kinds = [
        "see http://example.com/a?b=1 now\r\n",
        "see http://example.com/a?b=1 now\n",
        "tab\there\n",
        "\x1b[38;5;196mhot\x1b[0m www.example.org\n",
        "caf\u{e9} \u{1F600} wide\n",
        "\x1b[1;4munder\x1b[2Kerase\x1b[5Cmove\n",
        "bell\x07 back\x08space\n",
        "\x1b[31mcarry\nover mailto:a@example.com\n",
        "\x1b[0m\x1b[7mrev\x1b[27m\n",
        "\n",
        "bad \u{fffd} utf\n",
        "\x1b[48;2;1;2;3mtrue\x1b[38:2::9:8:7mcolon\n",
    ];
    let mut groups: Vec<Vec<u8>> = kinds.iter().map(|k| k.repeat(20).into_bytes()).collect();
    groups.push(b"raw \xff\xfe bytes\n".repeat(20));
    let wire = groups.concat();
    let run = |blocks: Vec<&[u8]>| {
        let mut s = session();
        for block in blocks {
            s.receive(block).unwrap();
        }
        let display = s.take_display();
        let windows = s.profile.windows.borrow();
        let b = &windows.main.buffer;
        let rows = b
            .lines
            .iter()
            .map(|l| {
                (
                    l.text.clone(),
                    l.format
                        .iter()
                        .map(|c| {
                            let mut c = *c;
                            let hint = c.uri_hint;
                            c.uri_hint = 0;
                            (
                                c,
                                b.link_hint(hint).map(|h| h.commands.first().map(|c| c.command.clone())),
                            )
                        })
                        .collect::<Vec<_>>(),
                )
            })
            .collect::<Vec<_>>();
        (display, rows)
    };
    let whole = run(groups.iter().map(|g| g.as_slice()).collect());
    let small = run(wire.chunks(3).collect());
    assert_eq!(whole.1.len(), small.1.len(), "row count");
    for (i, (a, b)) in whole.1.iter().zip(&small.1).enumerate() {
        assert_eq!(a, b, "row {i}");
    }
    assert_eq!(whole.0, small.0, "display");
}

#[test]
fn disabling_naws_stops_unsolicited_size_updates() {
    let mut s = session();
    s.receive(b"\xff\xfd\x1f").unwrap();
    assert!(!s.take_output().is_empty());
    s.lua.load("setConfig('enableNAWS',false)").exec().unwrap();
    s.set_window_size(137, 71);
    assert!(s.take_output().is_empty());
}

#[test]
fn html_transcript_closes_on_drop_and_escapes_profile_title() {
    let home = tempfile::tempdir().unwrap();
    let s = Session::new("A & B", home.path()).unwrap();
    s.lua
        .load(
            r#"
        assert(setConfig("logInHTML", true))
        _,_,path = startLogging(true)
        appendLog("<em>text</em>")
    "#,
        )
        .exec()
        .unwrap();
    let path = s.lua.globals().get::<String>("path").unwrap();
    drop(s);
    let text = std::fs::read_to_string(path).unwrap();
    assert!(text.contains("<title>MUD session — A &amp; B</title>"));
    assert!(text.ends_with("&lt;em&gt;text&lt;/em&gt;</div></body></html>\n"));
}

#[test]
fn transcript_omits_only_the_deleted_input_and_keeps_nested_writes() {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::new("test", home.path()).unwrap();
    s.connect("localhost", 4000);
    s.lua
        .load(
            r#"
        _,_,path = startLogging(true)
        tempExactMatchTrigger("gagged", function()
            deleteLine()
            appendLog("replacement\n")
            feedTriggers("nested\n")
        end)
        tempExactMatchTrigger("after", function()
            moveCursor(0, 0)
            deleteLine()
        end)
    "#,
        )
        .exec()
        .unwrap();
    s.receive(b"before\ngagged\nafter\n").unwrap();
    s.lua.load("assert(startLogging(false))").exec().unwrap();
    let path = s.lua.globals().get::<String>("path").unwrap();
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "before\nreplacement\nnested\nafter\n"
    );
}

#[test]
fn a_prompt_for_hidden_input_keeps_the_command_line_and_takes_no_script_text() {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::new("hidden", home.path()).unwrap();
    s.connect("localhost", 4000);
    s.lua
        .load(
            r#"
        printCmdLine("main", "left over")
        createCommandLine("sub", 0, 0, 200, 30)
        printCmdLine("sub", "sub text")
    "#,
        )
        .exec()
        .unwrap();
    s.receive(b"\xff\xfb\x01").unwrap();
    s.lua
        .load(
            r#"
        assert(getCmdLine("main") == "left over", getCmdLine("main"))
        assert(getCmdLine("sub") == "sub text", getCmdLine("sub"))
        clearCmdLine("main")
        printCmdLine("main", "secret")
        appendCmdLine("main", "more")
        assert(getCmdLine("main") == "", getCmdLine("main"))
        printCmdLine("sub", "still writable")
        assert(getCmdLine("sub") == "still writable")
    "#,
        )
        .exec()
        .unwrap();
    s.receive(b"\xff\xfc\x01").unwrap();
    s.lua
        .load(
            r#"
        assert(getCmdLine("main") == "", getCmdLine("main"))
        printCmdLine("main", "after")
        assert(getCmdLine("main") == "after")
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn pending_reconnect_blocks_telnet_until_cancelled() {
    let mut s = Session::new("test", Path::new(".")).unwrap();
    s.profile.automation.borrow_mut().server = ("example.invalid".into(), 4000);
    s.profile.automation.borrow_mut().wire.startup_connect = true;
    s.lua
        .load(
            r#"
        reconnect()
        reconnect()
        local ok, msg = feedTelnet("denied<LF>")
        assert(ok == nil and msg:find("refused",1,true))
        assert(not feedTelnet(""))
        assert(feedTriggers("permitted\n"))
        disconnect()
        disconnect()
        assert(feedTelnet("accepted<LF>"))
        reconnect()
    "#,
        )
        .exec()
        .unwrap();
    assert_eq!(s.take_display(), "permitted\naccepted\n");
    assert!(s.take_output().is_empty());
    s.disconnect();
    s.lua.load("assert(feedTelnet('')); reconnect()").exec().unwrap();
    s.connect("example.invalid", 4000);
    assert!(s.profile.automation.borrow().wire.request.is_none());
    s.disconnect();
    s.profile.automation.borrow_mut().wire.startup_connect = true;
    s.profile.automation.borrow_mut().wire.interactive_login = true;
    s.lua
        .load("local ok,msg=reconnect(); assert(not ok and msg:find('non-interactive',1,true)); assert(feedTelnet(''))")
        .exec()
        .unwrap();
    assert!(s.profile.automation.borrow().wire.request.is_none());
}

#[test]
fn refused_events_and_removed_automation_release_their_lua_values() {
    let s = Session::new("test", Path::new(".")).unwrap();
    s.lua
        .load(
            r#"
        weak = setmetatable({}, {__mode="v"})
        local id = 0
        local function track(value)
            id = id + 1
            weak[id] = value
            return value
        end
        for i = 1, 20 do
            local ok, why = pcall(raiseEvent, "refused", coroutine.create(function() end),
                track({}), track(function() return i end))
            assert(not ok and why:find("raiseEvent: bad argument #2 type", 1, true))
        end
        local function new() return track(function() end) end
        killTrigger(tempTrigger("never", new()))
        tempComplexRegexTrigger("complex", "^never$", new(), 0, 0, 0, 0, 0, "blue", "transparent", 0, 0, 0)
        killTrigger("complex")
        killAlias(tempAlias("^unused$", new()))
        killKey(tempKey(mudlet.keymodifier.Control, mudlet.key.F11, new()))
        tempTrigger("expiring", new(), 1)
        feedTriggers("expiring\n")
    "#,
        )
        .exec()
        .unwrap();
    s.lua.gc_collect().unwrap();
    s.lua.gc_collect().unwrap();
    s.lua
        .load(
            r#"
        assert(next(weak) == nil)
        local seen = {}
        for i = 1, 32 do
            tempTrigger("live", function() seen[i] = (seen[i] or 0) + 1 end)
        end
        feedTriggers("live\n")
        for i = 1, 32 do assert(seen[i] == 1) end
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn gmcp_invokes_the_selected_decoder_once_and_preserves_data_on_error() {
    let s = Session::new("test", Path::new(".")).unwrap();
    s.lua
        .load(
            r#"
        local stock, calls, events = json_to_value, 0, 0
        local function feed(data)
            assert(feedTelnet("<T_IAC><T_SB><O_GMCP>JsonSpec.Doc "..data.."<T_IAC><T_SE>"))
        end
        registerAnonymousEventHandler("gmcp.JsonSpec.Doc", function() events = events + 1 end)
        json_to_value = function(raw)
            calls = calls + 1
            assert(raw == '{"hp":1}')
            return 42
        end
        feed('{"hp":1}')
        assert(calls == 1 and gmcp.JsonSpec.Doc == 42)
        json_to_value = string.reverse
        feed("abc")
        assert(gmcp.JsonSpec.Doc == "cba")
        json_to_value = function() error("decoder failure") end
        feed("bad")
        assert(gmcp.JsonSpec.Doc == "cba" and events == 2)
        json_to_value = stock
        feed("null")
        assert(gmcp.JsonSpec.Doc == yajl.null)
        feed('{"child":null}')
        assert(gmcp.JsonSpec.Doc.child == yajl.null and events == 4)
    "#,
        )
        .exec()
        .unwrap();
    assert_eq!(s.profile.automation.borrow().errors, ["GMCP decoder: invalid message"]);
}

#[test]
fn label_format_cache_uses_string_names_and_evicts_deleted_and_missing_labels() {
    let s = Session::new("test", Path::new(".")).unwrap();
    // Keep the observation inside this isolated copy of the library.
    s.lua
        .load(concat!(
            include_str!("../../mud-lua/vendor/mudlet-lua/lua/GUIUtils.lua"),
            r#"
        createLabel("4711", 0, 0, 10, 10, 1)
        getLabelFormat(4711)
        getLabelFormat("4711")
        assert(labelStyleSheetFormats["4711"] and not rawget(labelStyleSheetFormats, 4711))
        deleteLabel("4711")
        assert(labelStyleSheetFormats["4711"] == nil)
        labelStyleSheetFormats.stale = {stylesheet="color: red;", parsed={}}
        assert(getLabelFormat("stale") == nil and labelStyleSheetFormats.stale == nil)
    "#
        ))
        .exec()
        .unwrap();
}

#[test]
fn server_gui_decline_only_notifies_after_publication() {
    let home = tempfile::tempdir().unwrap();
    let session = Session::new("test", home.path()).unwrap();
    session
        .lua
        .load(
            r#"
        local seen, events = {}, 0
        registerAnonymousEventHandler("gmcp.Client.GUI", function() events = events + 1 end)
        registerAnonymousEventHandler("sysServerGuiInstalled", function(_, package)
            seen[#seen+1] = {events, gmcp.Client.GUI.baseui, package}
        end)
        local function offer(data)
            assert(feedTelnet("<T_IAC><T_SB><O_GMCP>Client.GUI "..data.."<T_IAC><T_SE>"))
        end
        offer('{"baseui":true}')
        offer('{"version":1}')
        assert(#seen == 0)
        offer('{"baseui":false}')
        offer('{"baseui":" False "}')
        assert(#seen == 2 and seen[1][1] == 3 and seen[1][2] == false and seen[1][3] == nil)
        assert(seen[2][1] == 4 and seen[2][2] == " False " and seen[2][3] == nil)
        assert(setConfig("acceptServerGUI", false))
        offer('{"baseui":false}')
        assert(events == 4 and #seen == 2 and gmcp.Client.GUI.baseui == " False ")
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn server_gui_prefix_obeys_preference_and_reports_nested_declines() {
    let mut s = session();
    s.receive(b"\xff\xfb\xc9").unwrap();
    s.lua
        .load(
            r##"
        declines=0
        registerAnonymousEventHandler("sysServerGuiInstalled",function(...)
            assert(select("#",...)==1)
            assert(gmcp.cLiEnT.GuI.Extra.baseui==false)
            declines=declines+1
        end)
        assert(setConfig("acceptServerGUI",false))
    "##,
        )
        .exec()
        .unwrap();
    let packet = b"\xff\xfa\xc9cLiEnT.GuI.Extra {\"baseui\":false}\xff\xf0";
    for byte in packet {
        s.receive(&[*byte]).unwrap();
    }
    s.lua
        .load(
            r#"
        assert(declines==0 and gmcp.cLiEnT==nil)
        assert(setConfig("acceptServerGUI",true))
    "#,
        )
        .exec()
        .unwrap();
    for byte in packet {
        s.receive(&[*byte]).unwrap();
    }
    s.lua.load("assert(declines==1)").exec().unwrap();
    assert!(s.profile.automation.borrow().errors.is_empty());
}

#[test]
fn server_gui_checks_the_original_json_before_escaping_ansi() {
    let mut s = session();
    s.receive(b"\xff\xfb\xc9").unwrap();
    s.lua
        .load(
            r#"
        declines=0
        registerAnonymousEventHandler("sysServerGuiInstalled",function() declines=declines+1 end)
    "#,
        )
        .exec()
        .unwrap();
    // ctelnet.cpp:5485–5490 normalizes bad UTF-8 before QJsonDocument.
    s.receive(b"\xff\xfa\xc9Client.GUI {\"baseui\":false,}\xff\xf0")
        .unwrap();
    s.lua
        .load("assert(declines==0 and (not gmcp.Client or not gmcp.Client.GUI))")
        .exec()
        .unwrap();
    s.receive(b"\xff\xfa\xc9Client.GUI {\"baseui\":false,\"label\":\"\x1b\xfe\"}\xff\xf0")
        .unwrap();
    s.lua
        .load("assert(declines==1 and gmcp.Client.GUI.label==string.char(27)..'�')")
        .exec()
        .unwrap();
    s.receive(b"\xff\xfa\xc9Client.GUI {\"baseui\":\"fa\nlse\",\"label\":\"x\ny\"}\xff\xf0")
        .unwrap();
    s.lua
        .load("assert(declines==1 and gmcp.Client.GUI.baseui=='false' and gmcp.Client.GUI.label=='xy')")
        .exec()
        .unwrap();
    s.receive(b"\xff\xfa\xc9Client.GUI {\"baseui\":false,\"label\":\"a\tb\"}\xff\xf0")
        .unwrap();
    s.lua.load("assert(declines==2)").exec().unwrap();
    s.receive(b"\xff\xfa\xc9Client.GUI {\"baseui\":false,\"label\":\"a\x01b\"}\xff\xf0")
        .unwrap();
    s.lua.load("assert(declines==3)").exec().unwrap();
}

#[test]
fn package_offers_come_only_from_the_live_game() {
    let gmcp = |data: &str| [b"\xff\xfa\xc9", data.as_bytes(), b"\xff\xf0"].concat();
    let mut s = session();
    s.receive(b"\xff\xfb\xc9").unwrap();
    s.receive(&gmcp(r#"Client.GUI {"version":2,"url":"https://a.example/x/ui.zip"}"#))
        .unwrap();
    s.receive(&gmcp("Client.GUI 3\nhttps://a.example/raw.mpackage"))
        .unwrap();
    // ATCP is what the client asks for once the player turns GMCP off.
    let mut old = session();
    old.lua.load("setConfig('enableGMCP',false)").exec().unwrap();
    old.receive(b"\xff\xfb\xc8\xff\xfa\xc8Client.GUI 4\nhttps://a.example/old.xml\xff\xf0")
        .unwrap();
    s.package_offers.append(&mut old.package_offers);
    let offers: Vec<_> = s.package_offers.drain(..).map(|o| (o.name, o.version)).collect();
    let expected = [("ui", "2"), ("raw", "3"), ("old", "4")].map(|(a, b)| (a.to_owned(), b.to_owned()));
    assert_eq!(offers, expected);

    s.lua
        .load(
            r#"feedTelnet('<T_IAC><T_SB><O_GMCP>Client.GUI {"version":2,"url":"https://a.example/ui.zip"}<T_IAC><T_SE>')"#,
        )
        .exec()
        .unwrap();
    s.receive(b"\r\n").unwrap();
    assert!(s.package_offers.is_empty(), "a script made an offer");
    let offer = gmcp(r#"Client.GUI {"version":2,"url":"https://a.example/ui.zip"}"#);
    let mut recording = session();
    recording.receive(b"\xff\xfb\xc9").unwrap();
    recording.profile.automation.borrow_mut().connected = false;
    recording.replay_packet(&offer).unwrap();
    assert!(recording.package_offers.is_empty(), "a recording made an offer");
    s.lua
        .load(r#"assert(setConfig("acceptServerGUI", false))"#)
        .exec()
        .unwrap();
    s.receive(&offer).unwrap();
    assert!(s.package_offers.is_empty(), "the setting was ignored");
    s.lua
        .load(r#"assert(setConfig("acceptServerGUI", true))"#)
        .exec()
        .unwrap();
    for _ in 0..50 {
        s.receive(&offer).unwrap();
    }
    assert_eq!(s.package_offers.len(), 8);
}

#[test]
fn map_offers_come_only_from_the_live_game() {
    let offer = b"\xff\xfa\xc9client.map {\"url\":\"https://a.example/map.xml\"}\xff\xf0";
    let mut s = session();
    s.receive(b"\xff\xfb\xc9").unwrap();
    s.receive(offer).unwrap();
    assert_eq!(s.map_offer.take().as_deref(), Some("https://a.example/map.xml"));
    s.lua
        .load(r#"feedTelnet('<T_IAC><T_SB><O_GMCP>Client.Map {"url":"https://a.example/map.xml"}<T_IAC><T_SE>')"#)
        .exec()
        .unwrap();
    s.receive(b"\r\n").unwrap();
    assert_eq!(s.map_offer, None, "a script made an offer");
    let mut recording = session();
    recording.receive(b"\xff\xfb\xc9").unwrap();
    recording.profile.automation.borrow_mut().connected = false;
    recording.replay_packet(offer).unwrap();
    assert_eq!(recording.map_offer, None, "a recording made an offer");
}

#[test]
fn a_reconnect_makes_room_for_new_game_data() {
    let home = tempfile::tempdir().unwrap();
    let mut session = Session::new("test", home.path()).unwrap();
    let data = "b".repeat(1_000_000);
    let has = |session: &Session, name: &str| -> bool {
        session.lua.load(format!("return gmcp.{name} ~= nil")).eval().unwrap()
    };
    for round in 0..2 {
        session.connect("127.0.0.1", 4000);
        session.receive(b"\xff\xfb\xc9").unwrap();
        for n in 0..20 {
            let message = [
                b"\xff\xfa\xc9",
                format!("P{round}x{n} \"{data}\"").as_bytes(),
                b"\xff\xf0",
            ]
            .concat();
            session.receive(&message).unwrap();
        }
        assert!(has(&session, &format!("P{round}x0")) && !has(&session, &format!("P{round}x19")));
        session.disconnect();
    }
}

/// A game that hides what is typed, as at its menu, is told the same words.
#[test]
fn a_hidden_line_also_tells_whether_the_player_leaves() {
    let mut s = session();
    for (line, leaves) in [("quit", true), ("kill orc", false), ("0", true)] {
        s.mark_remote_echo(true);
        s.input(line).unwrap();
        assert_eq!(s.leaving(), leaves, "{line}");
    }
    s.mark_remote_echo(false);
    s.input("connect Ada secret").unwrap();
    assert!(!s.leaving());
}
