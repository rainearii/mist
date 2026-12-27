//! Mudlet's vendored Lua libraries exercising the profile's native Rust calls.
use mlua::Lua;
use mud_lua::automation::{self, Outgoing};
use mud_lua::profile::Profile;

fn setup() -> (Lua, Profile) {
    let lua = Lua::new();
    let profile = Profile::new("Library", "/tmp");
    profile.register(&lua).unwrap();
    (lua, profile)
}

#[test]
fn capabilities_match_available_lua_services() {
    let (lua, _) = setup();
    lua.load(
        r#"
        assert(mudlet.supports.coroutines and mudlet.supports.osVersion)
        assert(mudlet.supports.mmcp and mudlet.supports.namedPatterns)
        local task = coroutine.create(function() coroutine.yield(42); return getOS() end)
        local ok, value = coroutine.resume(task)
        assert(ok and value == 42)
        ok, value = coroutine.resume(task)
        assert(ok and value == getOS())
        "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn gmcp_merge_helper_is_a_global() {
    let (lua, _profile) = setup();
    lua.load(
        r#"
        local data = {Room={name="Cave", exits={n=1}}, __needMerge={exits={s=2}}}
        __gmcp_merge_gmcp_sub_tables(data, "Room")
        assert(data.Room.name=="Cave" and data.Room.exits.s==2 and data.Room.exits.n==nil)
        assert(data.__needMerge==nil)
        data.__needMerge = 5
        __gmcp_merge_gmcp_sub_tables(data, "Room")
        assert(data.Room==5 and data.__needMerge==nil)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn string_and_table_helpers_preserve_mudlet_semantics() {
    let (lua, _) = setup();
    lua.load(
        r#"
        assert(debug == nil)
        assert(("  mañana 😀  "):trim():cut(3) == "mañ")
        assert(table.concat(("1,,2,"):split(","), "|") == "1||2|")
        assert(("abc"):patternEscape() == "abc")
        assert(("a.b[c]"):patternEscape() == "a%.b%[c%]")
        local ok, err = pcall(string.patternEscape, {})
        assert(not ok and err:find("got table", 1, true))
        local node = {label="leaf"}
        node.parent = node
        local copy = table.deepcopy(node)
        assert(copy ~= node and copy.parent == copy and table.contains(copy, "leaf"))
        local keys = {}
        for k in spairs({blue=1, amber=2}) do table.insert(keys, k) end
        assert(table.concat(keys, ",") == "amber,blue")
        assert(mudlet.key.Escape == 0x01000000 and mudlet.cursor.Arrow == 0)
        assert(mudlet.ttsStates.ttsSpeechReady == "ttsSpeechReady")
        local lines = {}
        echo = function(line) table.insert(lines, line) end
        display(1,nil)
        assert(table.concat(lines) == "1\nnil\n")
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn named_events_restore_previous_handler_on_invalid_replacement() {
    let (lua, profile) = setup();
    lua.load(
        r#"
        local count = 0
        assert(registerNamedEventHandler("ui","old","hit",function() count=count+1 end))
        local ok, err = pcall(registerNamedEventHandler,"ui","old","hit",{})
        assert(not ok and err:find("bad argument #4", 1, true))
        raiseEvent("hit")
        assert(count == 1)
        assert(stopNamedEventHandler("ui","old"))
        raiseEvent("hit")
        assert(count == 1 and resumeNamedEventHandler("ui","old"))
        raiseEvent("hit")
        assert(count == 2 and deleteNamedEventHandler("ui","old"))
        assert(#getNamedEventHandlers("ui") == 0)
    "#,
    )
    .exec()
    .unwrap();
    assert!(profile.automation.borrow().errors.is_empty());
}

#[test]
fn named_triggers_share_lifecycle_across_kinds() {
    let (lua, profile) = setup();
    lua.load(
        r#"
        count = 0
        assert(registerNamedTrigger("ui","word","hit",function() count=count+1 end))
        assert(registerNamedRegexTrigger("ui","number","hit ([0-9]+)",function() count=count+matches[2] end))
        assert(table.concat(getNamedTriggers("ui"), ",") == "number,word")
    "#,
    )
    .exec()
    .unwrap();
    let feed = || automation::process_line(&lua, &profile.automation, "hit 3", false).unwrap();
    feed();
    lua.load(r#"assert(count == 4 and stopAllNamedTriggers("ui"))"#)
        .exec()
        .unwrap();
    feed();
    lua.load(r#"assert(count == 4 and resumeNamedTrigger("ui","word"))"#)
        .exec()
        .unwrap();
    feed();
    lua.load(r#"assert(count == 5 and deleteAllNamedTriggers("ui"))"#)
        .exec()
        .unwrap();
    assert!(profile.automation.borrow().errors.is_empty());
}

#[test]
fn timer_lookup_distinguishes_expired_inactive_and_unknown_timers() {
    let (lua, profile) = setup();
    lua.load(r#"
        local id = tempTimer(60, function() end)
        assert(remainingTime(id) > 0 and remainingTime(tostring(id)) <= 60)
        disableTimer(id)
        local n, reason = remainingTime(id)
        assert(n == nil and reason == "timer is inactive or expired")
        assert(killTimer(id))
        killed = id
        for _, key in ipairs({id, tostring(id)}) do
            n, reason = remainingTime(key)
            assert(n == nil and reason == "timer is inactive or expired", reason)
        end
        local ok, err = pcall(remainingTime, {})
        assert(not ok and err == "remainingTime: bad argument #1 (timerID as number or timer name as string expected, got table!")
        assert(registerNamedTimer("ui","immediate",0,function() ran = true end))
        assert(remainingNamedTimer("ui","immediate") == 0)
    "#).exec().unwrap();
    automation::run_timers(&lua, &profile.automation);
    lua.load(
        r#"
        local n, reason = remainingTime(killed)
        assert(n == nil and reason == "number " .. killed .. " is not a valid timerID")
        n, reason = remainingTime(tostring(killed))
        assert(n == nil and reason == "timer named '" .. killed .. "' not found")
        n, reason = remainingNamedTimer("ui","immediate")
        assert(ran and n == nil and reason == "timer is inactive")
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn gmcp_tracker_resubscribes_on_negotiation_and_releases_last_user() {
    let (lua, profile) = setup();
    lua.load(r#"gmod.enableModule("old","Char.Vitals")"#).exec().unwrap();
    {
        let mut state = profile.automation.borrow_mut();
        assert!(state.outbox.is_empty());
        state.connected = true;
        state.gmcp_enabled = true;
    }
    lua.load(
        r#"
        raiseEvent("sysProtocolEnabled", "GMCP")
        gmod.enableModule("new","Char.Vitals")
        gmod.disableModule("old","Char.Vitals")
        assert(gmod.isRegisteredModule("Char.Vitals").new)
        gmod.disableModule("new","Char.Vitals")
        assert(not gmod.isRegisteredModule("Char.Vitals"))
    "#,
    )
    .exec()
    .unwrap();
    let state = profile.automation.borrow();
    assert!(state.errors.is_empty(), "{:?}", state.errors);
    assert_eq!(
        state.outbox,
        [
            Outgoing::Gmcp(b"\xff\xfa\xc9Core.Supports.Add [\"Char.Vitals 1\"]\xff\xf0".to_vec()),
            Outgoing::Gmcp(b"\xff\xfa\xc9Core.Supports.Remove [\"Char.Vitals\"] \xff\xf0".to_vec()),
        ]
    );
}

#[test]
fn command_batches_and_speedwalks_use_profile_timers_and_events() {
    let (lua, profile) = setup();
    lua.load(r#"
        sendAll("look", "sit", false)
        sendAll(0, "stand", false)
        local events = {}
        registerAnonymousEventHandler("*", function(e)
            if e:match("^sysSpeedwalk") then table.insert(events, e) end
        end)
        assert(speedwalk("2n,west,out", true, 60, false))
        assert(pauseSpeedwalk())
        assert(resumeSpeedwalk())
        assert(stopSpeedwalk())
        assert(speedwalk("2ne", false, nil, false))
        assert(table.concat(events,",") ==
            "sysSpeedwalkStarted,sysSpeedwalkPaused,sysSpeedwalkResumed,sysSpeedwalkStopped,sysSpeedwalkStarted,sysSpeedwalkFinished")
        timeframe("ready", 0, 60)
        assert(ready == true)
        killtimeframe("ready")
    "#).exec().unwrap();
    automation::run_timers(&lua, &profile.automation);
    let state = profile.automation.borrow();
    assert!(state.errors.is_empty(), "{:?}", state.errors);
    assert!(state.command_echoes.is_empty());
    assert!(state.next_timer_in().is_none());
    assert_eq!(
        state.outbox,
        ["look", "sit", "in", "e", "ne", "ne", "stand"].map(|s| Outgoing::Command(s.into()))
    );
}

#[test]
fn color_echo_uses_real_console_cells_and_resets_format() {
    use mud_core::{Attr, Color};
    let (lua, profile) = setup();
    lua.load(
        r##"
        assert(cecho("<red:blue><b>R</b><reset>n"))
        assert(decho("<4,5,6:7,8,9>d"))
        assert(hecho("#112233,445566h"))
        assert(cecho("<no_such_colour>"))
        assert(cecho("absent", "x") == nil)
        gmod.print("ok")
    "##,
    )
    .exec()
    .unwrap();
    let windows = profile.windows.borrow();
    let cells = &windows.main.buffer.lines[0].format;
    assert_eq!(cells[0].fg, Color::rgb(255, 0, 0));
    assert_eq!(cells[0].bg, Color::rgb(0, 0, 255));
    assert!(cells[0].flags.contains(Attr::BOLD));
    assert_eq!(cells[1].fg, windows.main.fg);
    assert_eq!(cells[2].fg, Color::rgb(4, 5, 6));
    assert_eq!(cells[2].bg, Color::rgb(7, 8, 9));
    assert_eq!(cells[3].fg, Color::rgb(17, 34, 51));
    assert_eq!(cells[3].bg, Color::rgb(68, 85, 102));
    assert_eq!(windows.main.format.fg, windows.main.fg);
}

#[test]
fn label_echo_renders_styles_and_console_links_remain_clickable() {
    let (lua, profile) = setup();
    lua.load(
        r#"
        assert(createLabel("notice", 0, 0, 200, 40, true))
        assert(cecho("notice", "<red><b>Danger</b>\n<reset>Ready"))
        assert(cechoLink("notice", "x", "cmd", "tip") == nil)
        assert(cechoLink("<green>go", "cmd", "tip", true))
    "#,
    )
    .exec()
    .unwrap();
    let windows = profile.windows.borrow();
    let html = &windows.widgets.items["notice"].text;
    assert!(html.contains("color: rgb(255, 0, 0)") && html.contains("font-weight: bold;"));
    assert!(html.contains("Danger") && html.contains("<br>") && html.contains("Ready"));
    let cells = &windows.main.buffer.lines[0].format;
    assert_ne!(cells[0].link_index, 0);
    assert_eq!(cells[0].link_index, cells[1].link_index);
}

#[test]
fn colored_popup_helpers_keep_actions_on_each_styled_run() {
    let (lua, profile) = setup();
    lua.load(
        r##"
        local commands, labels = {"send('look')",function() echo('ok') end}, {"Choose","Inspect","Confirm"}
        assert(cechoPopup("<red>r",commands,labels,true))
        assert(dechoPopup("<4,5,6>d",commands,labels,true))
        assert(hechoPopup("#112233h",commands,labels,true))
        moveCursor(0,0)
        assert(cinsertPopup("<red>r",commands,labels,true))
        assert(dinsertPopup("<4,5,6>d",commands,labels,true))
        assert(hinsertPopup("#112233h",commands,labels,true))
    "##,
    )
    .exec()
    .unwrap();
    let windows = profile.windows.borrow();
    let buffer = &windows.main.buffer;
    let line = &buffer.lines[0];
    assert_eq!(line.text_string(), "rdhrdh");
    let colors = [
        mud_core::Color::rgb(255, 0, 0),
        mud_core::Color::rgb(4, 5, 6),
        mud_core::Color::rgb(17, 34, 51),
    ];
    for (n, cell) in line.format.iter().enumerate() {
        assert_eq!(cell.fg, colors[n % 3]);
        let link = buffer.links.get(cell.link_index).unwrap();
        assert_eq!(link.hints, ["Choose", "Inspect", "Confirm"]);
        assert_eq!(link.commands[0], "send('look')");
        assert!(windows.link_function(&lua, link.functions[1]).is_some());
    }
}

#[test]
fn pcre_script_api_preserves_offsets_and_match_context() {
    let (lua, _) = setup();
    lua.load(
        r#"
        assert(require("rex_pcre") == rex and require("rex_pcre2") == rex)
        local r = rex.new("(?<=é)(?<word>foo)(x)?", rex.flags().CASELESS)
        local a,b,t = r:tfind("éFOO", -3)
        assert(a==3 and b==5 and t.word=="FOO" and t[1]=="FOO" and t[2]==false)
        local _,_,e = r:exec("éfoox")
        assert(e[1]==3 and e[2]==5 and e[3]==6 and e[4]==6)
        local i,j,v = rex.find("éFoox",r)
        assert(i==3 and j==6 and v=="Foo")
        assert(rex.match("éFoox","foo",1,"i")=="Foo")
        assert(not pcall(rex.match, "é", ".", 2))
        assert(not pcall(rex.new, "("))
        assert(rex.count("é🚢","")==3 and rex.count("abc",".*")==1)
        local parts = {}
        for part, sep in rex.split("ab,:c,", "([,:])") do
          parts[#parts+1] = part..(sep or "!")
        end
        assert(table.concat(parts,"|")=="ab,|:|c,|!")
        local nextWord = rex.gmatch("é b", [[\w+]])
        assert(nextWord()=="é" and nextWord()=="b" and nextWord()==nil)
        local result,n,k = rex.gsub("abc",".",{a="A",c="C"})
        assert(result=="AbC" and n==3 and k==2)
        assert(rex.gsub("abc","(.)","%0%1%%",1)=="aa%bc")
        assert(rex.gsub("é","","-")=="-é-")
        assert(rex.gsub("foo123","(foo)([0-9]+)",function(a,b) return b..a end)=="123foo")
        local dt = datetime:parse("2024-02-29 11:42:02", "%Y-%m-%d %H:%M:%S")
        assert(dt.year==2024 and dt.month==2 and dt.day==29 and dt.hour==11 and dt.min==42)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn unicode_patterns_and_console_replacements_use_distinct_offsets() {
    let (lua, _) = setup();
    lua.load(
        r#"
        local text = "🚢É中文.z"
        assert(utf8.len(text)==6 and utf8.sub(text,-5,4)=="É中文")
        assert(utf8.reverse("a🚢")=="🚢a" and utf8.width("中")==2)
        assert(utf8.upper("é")=="É" and utf8.lower("É")=="é")
        assert(utf8.char(utf8.byte(text,1,2))=="🚢É")
        assert(utf8.patternEscape(text)=="🚢É中文%.z")
        assert(not utf8.isvalid(string.char(255)))
        assert((string.char(255).."ab"):cut(2)==string.char(255).."a")
        local i,j,c = utf8.find(text,"(%a+)%.")
        assert(i==2 and j==5 and c=="É中文")
        assert(utf8.find(text,".",-2,true)==5)
        assert(utf8.match(text,".+") == text)
        assert(utf8.gsub(text,"(.)","%1%1",1)=="🚢"..text)
        echo("🚢 one one")
        replaceAll("one","one🚢")
        assert(getCurrentLine()=="🚢 one🚢 one🚢",getCurrentLine())
        replaceAll("","x")
        assert(getCurrentLine()=="🚢 one🚢 one🚢")
        replaceLine("done")
        assert(getCurrentLine()=="done",getCurrentLine())
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn interpolation_sees_lua_scopes_but_does_not_install_debug_or_expose_temporaries() {
    let (lua, profile) = setup();
    lua.load(
        r#"
        assert(debug==nil and package.loaded.debug==nil)
        local cargo = "wood"
        local units = 5
        assert(f"{units} {cargo}: {units*4}"=="5 wood: 20")
        do
            local cargo = "stone"
            assert(f"{cargo} {units}"=="stone 5")
        end
        local function wrapper(template) return f(template) end
        assert(wrapper("{cargo}/{units + 1}")=="wood/6")
        local co=coroutine.create(function()
            local cargo = "ore"
            return (f"{cargo} {2+3}")
        end)
        local ok, value=coroutine.resume(co)
        assert(ok and value=="ore 5",tostring(value))
        local success,err=pcall(string.patternEscape,{})
        assert(not success and err:find("got table",1,true), tostring(err))
        assert(not pcall(f,"{a +}"))
        printDebug(f"load {units}",true)
        assert(type(showCaptureGroups)=="function" and type(showMultimatches)=="function")
    "#,
    )
    .set_name("@test-script.lua")
    .exec()
    .unwrap();
    let windows = profile.windows.borrow();
    assert!(windows
        .widgets
        .diagnostics
        .iter()
        .any(|line| line.contains("load 5") && line.contains("test-script.lua")));
}

#[test]
fn saved_variables_round_trip_selected_values_and_cycles() {
    let home = tempfile::tempdir().unwrap();
    let open = || {
        let lua = Lua::new();
        Profile::new("Harbour", home.path()).register(&lua).unwrap();
        lua
    };
    open()
        .load(
            r#"
        assert(not saveVars())
        ignored=true
        cargo={name="café", supplies={count=2}}
        cargo.loop=cargo
        remember("cargo")
        cargo.supplies.count=4
        assert(saveVars())
    "#,
        )
        .exec()
        .unwrap();
    assert!(home.path().join("SavedVariables.lua").is_file());
    open()
        .load(
            r#"
        assert(cargo==nil)
        loadVars()
        assert(ignored==nil and cargo.loop==cargo and cargo.name=="café")
        assert(compare(cargo.supplies,{count=4}) and xor(true,false))
        local ordered=phpTable()
        ordered.second=1
        ordered.first=2
        local nextKey=ordered:pairs()
        assert(nextKey()=="second" and nextKey()=="first")
        cargo.name="moon"
        assert(saveVars())
    "#,
        )
        .exec()
        .unwrap();
    open().load("loadVars(); assert(cargo.name=='moon')").exec().unwrap();
}

#[test]
fn unicode_balanced_frontier_and_position_captures() {
    let (lua, _) = setup();
    lua.load(
        r#"
        local u=utf8
        assert(u.match("🚢(one(中)two)!", "%b()")=="(one(中)two)")
        assert(u.match("🚢「甲「乙」丙」!", "%b「」")=="「甲「乙」丙」")
        assert(u.match("[]", "%b[]")=="[]")
        assert(u.match("「甲", "%b「」")==nil)
        assert(u.match("a'c'b'", "%b''")=="'c'")
        local i,j,cap,pos,extra=u.find("🚢(a)[b]étéété", "%b()%b[](é..)()%1")
        assert(i==2 and j==13 and cap=="été" and pos==11 and extra==nil)
        assert(select('#',u.match("[a]", "%b[]"))==1)
        local iter=u.gmatch("🚢(一) (二)", "()%b()()")
        local a,b=iter()
        assert(a==2 and b==5)
        a,b=iter()
        assert(a==6 and b==9 and iter()==nil)
        assert(u.gsub("🚢(x)","()%b()()", "%1-%2")=="🚢2-5")
        assert(u.gsub("🚢(x)","%b()", "<%1>")=="🚢<(x)>")
        assert(u.gsub("🚢a","()a", function(n) assert(n==2); return "b" end)=="🚢b")
        assert(u.gsub("🚢a","()a", {[2]="b"})=="🚢b")
        assert(u.match("été 🚢", "%f[%a]%a+%f[%A]")=="été")
        assert(u.match("🚢中文", "%f[中]中文%f[%z]")=="中文")
        assert(u.find("édab ab","%f[%a]ab",3)==6)
        assert(u.find("é","%f[^%a]")==2)
        assert(u.find("","%f[%z]")==nil)
        assert(u.find("é\0é","%f[%z]")==2)
        assert(u.find("é\0é","%f[%Z]",2)==3)
        assert(u.find("é]","%f[%]]")==2)
        assert(u.gsub("Été 中文","%f[%a]","*")=="*Été *中文")
        assert(u.find("é%b()","%b()",1,true)==2)
        assert(not pcall(u.match, "foo", "%f"))
        assert(not pcall(u.match, "foo", "%f[]"))
        assert(not pcall(u.match, "foo", "%b("))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn unicode_hex_complements_in_sets() {
    let (lua, _) = setup();
    lua.load(
        r#"
        local u = utf8
        for n=0,127 do
            local s = string.char(n)
            for _,p in ipairs{"[%X]", "[^%X]", "[%X0-4]", "[^%X%u]", "[%x%X]"} do
                assert(u.match(s,p)==string.match(s,p), p.." at "..n)
            end
        end
        local rest = "０é🚢\0"..u.char(0x10ffff)
        assert(u.match("F"..rest.."1","[%X]+")==rest)
        assert(u.match("gFd6cZ","[^%X%d]+")=="Fd")
        assert(u.gsub("a🚢９F0é", "[%X0]+", "_")=="a_F_")
        local nextHex = u.gmatch("éab中4F", "%f[^%X]([^%X]+)%f[%X]")
        assert(nextHex()=="ab" and nextHex()=="4F" and nextHex()==nil)
        assert(u.find("é1中", "%f[%X]")==3)
        assert(u.find("f", "%f[%X]")==2)
        assert(u.find("中", "%f[%X]")==nil)
        assert(u.find("a", "%f[^%X]")==1)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn unicode_boundaries_agree_with_lua_on_ascii() {
    let (lua, _) = setup();
    lua.load(
        r#"
        local patterns = {
          "%f[%a]", "%f[%A]", "%f[%z]", "%f[%Z]", "%f[^^]", "%f[%d]",
          "%f[abc]", "%f[^xyz]", "%f[%a%d_]", "%b()", "(%b())", "%b[]",
          "%b''", "()(%a+)()", "()%b()", "()"
        }
        for _,s in ipairs{"","a","12 dog 2","a1bc","(x)[]","('')()","(')x'((b)))",
                          "^y^_y","_.","a\0a","a\0!!2"} do
          for _,p in ipairs(patterns) do
            local expected, actual = {string.find(s,p)}, {utf8.find(s,p)}
            assert(#actual==#expected, p)
            for i,v in ipairs(expected) do assert(actual[i]==v,p) end
            local a,n = string.gsub(s,p,"*")
            local b,m = utf8.gsub(s,p,"*")
            assert(a==b and n==m,p)
          end
        end
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn unicode_escapes_decode_package_symbols_and_reject_invalid_scalars() {
    let (lua, _) = setup();
    lua.load(
        r#"
        local decode = require("utf8").escape
        assert(decode("%x{1F3E6}") == "🏦")
        assert(decode("中%65%{66}%u67%U{68}%x45%X{46}!") == "中ABCDEF!")
        assert(decode("%% %🚢 %q %x") == "% 🚢 q x")
        assert(decode("%0%x{10fFff}") == utf8.char(0, 0x10ffff))
        for _,bad in ipairs{"%", "%{}", "%u{}", "%x{1", "%{2a}", "%x?", "%1114112", "%4294967296"} do
            assert(not pcall(decode,bad), bad)
        end
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn configuration_tables_query_and_apply_multiple_settings() {
    let (lua, _) = setup();
    lua.load(
        r#"
        local settings = getConfig()
        assert(settings.enableGMCP == true and settings.enableMNES == false)
        assert(setConfig({enableMNES=true, enableGMCP=false}))
        local selected = getConfig({"enableMNES", "enableGMCP"})
        assert(selected.enableMNES and selected.enableGMCP == false and selected.enableMXP == nil)
        local ok, why = setConfig({invalidSetting=true,enableGMCP=true})
        assert(not ok and why:find("invalidSetting") and getConfig("enableGMCP"))
        assert(setConfig(settings))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn table_finalizer_module_releases_automation_when_the_last_reference_dies() {
    let (lua, _profile) = setup();
    lua.load(
        r#"
        local attach = require("__gc")
        assert(attach == require("__gc") and attach ~= setmetatable)
        local id = tempTrigger("bell", function() end)
        local count = 0
        local methods = {delete=function(self)
            assert(killTrigger(self.id))
            count = count + 1
        end}
        local mt = {__index=methods, __gc=function(self) self:delete() end}
        local obj = {id=id}
        assert(attach(obj, mt) == obj and getmetatable(obj) == mt)
        obj.link = obj
        collectgarbage()
        assert(count == 0 and exists(id, "trigger") == 1)
        obj = nil
        collectgarbage()
        collectgarbage()
        assert(count == 1 and exists(id, "trigger") == 0)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn finalizers_observe_metatable_replacement_removal_and_protection() {
    let (lua, _profile) = setup();
    lua.load(
        r#"
        local attach = require("__gc")
        local count = 0
        local old = {__gc=function() count = count + 10 end}
        local locked = {__metatable=false, __gc=function() count = count + 1 end}
        local a, b = attach({}, old), attach({}, old)
        attach(a, locked)
        attach(b, nil)
        assert(not pcall(attach, a, nil))
        assert(getmetatable(a) == false and next(b) == nil)
        collectgarbage()
        assert(count == 0)
        a, b = nil, nil
        collectgarbage()
        collectgarbage()
        assert(count == 1)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn unicode_cursor_and_edit_helpers_distinguish_bytes_and_characters() {
    let (lua, _) = setup();
    lua.load(
        r#"
        local u=require('lua-utf8')
        assert(u==utf8)
        local s="a中🚢z"
        local first,last=u.offset(s,0,7)
        assert(first==5 and last==8)
        assert(u.offset(s,-2)==5 and u.offset(s,2,2)==5)
        assert(u.offset(s,5)==10 and u.offset(s,6)==nil)
        assert(not pcall(u.offset,s,1,3))
        local a,b=u.codepoint(s,2,5)
        assert(a==0x4e2d and b==0x1f6a2)
        assert(u.codepoint(s,-1)==122)
        assert(not pcall(u.codepoint,s,3))
        assert(u.charpos(s,-2)==5 and u.charpos(s,10,-2)==5)
        assert(u.charpos(s,6,-1)==5 and u.charpos(s,6,1)==9)
        assert(u.charpos(s,6,0)==5 and u.charpos(s,5)==nil)
        assert(u.charpos(s,-100,1)==2)
        local chars={}
        for i,cp in u.next,s do
            assert(u.codepoint(s,i)==cp)
            chars[#chars+1]=u.char(cp)
        end
        assert(table.concat(chars)==s)
        local iter,state,idx=u.codes(s)
        assert(state==s and idx==0)
        assert(iter(state,idx)==1 and iter()==2 and iter(state,5)==9)
        assert(iter()==nil and iter()==nil)
        assert(u.insert(s,-1,"好")=="a中🚢好z")
        assert(u.insert(s,"!") == s.."!" and u.insert(s,5,"!")==s.."!")
        assert(not pcall(u.insert,s,7,"!"))
        assert(u.remove(s)=="a中🚢" and u.remove(s,2,-2)=="az")
        assert(u.remove(s,100)==s and u.remove(s,-100)=="")
        assert(s:match(u.charpattern,2)=="中")
        "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn unicode_lax_reads_preserve_non_scalars_without_relaxing_text_operations() {
    let (lua, _) = setup();
    lua.load(
        r#"
        local u=utf8
        -- codepoint walks individual bytes, codes advances to the next start.
        local stray="a\128b"
        assert(u.codepoint(stray,1,1,true)==97)
        assert(not pcall(u.codepoint,stray,1,3,true))
        local next_start=u.codes(stray,true)
        assert(next_start()==1 and next_start()==3)
        local lone=u.char(0xd800)
        assert(lone=="\237\160\128" and u.escape("%xD800")==lone)
        local s="a"..lone.."船"
        assert(u.reverse(s,true)=="船"..lone.."a")
        assert(not pcall(u.reverse,s) and not pcall(u.char,0x110000))
        assert(not pcall(u.codepoint,s,2))
        assert(not pcall(function() for i,c in u.codes(s) do end end))
        local a,b,c=u.codepoint(s,1,-1,true)
        assert(a==97 and b==0xd800 and c==0x8239)
        local iter=u.codes(s,true)
        local positions={1,2,5}
        for i,expected in ipairs{a,b,c} do
            local at,code=iter()
            assert(at==positions[i] and code==expected)
        end
        assert(iter()==nil)
        for raw,expected in pairs{
            ["\244\144\128\128"]=0x110000,
            ["\248\136\128\128\128"]=0x200000,
            ["\253\191\191\191\191\191"]=0x7fffffff
        } do
            assert(u.codepoint(raw,1,1,true)==expected)
            assert(not pcall(u.codepoint,raw))
        end
        for _,raw in ipairs{"\128","\192\128","\224\128\128","\245\128","\254","\255"} do
            assert(not pcall(u.codepoint,raw,1,1,true))
        end
        "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn unicode_repair_groups_invalid_runs_and_reports_original_positions() {
    let (lua, _) = setup();
    lua.load(
        r#"
        local u=utf8
        local s="船\255\254🚢\240\128"
        local count,pos=u.len(s)
        assert(count==nil and pos==4 and u.invalidoffset(s)==4)
        assert(u.len(s,1,1)==1 and u.len(s,6,-3)==1 and u.len("",1)==0)
        assert(u.len("\234\128a",nil,nil,true)==2)
        assert(u.invalidoffset(s,-6)==10 and u.invalidoffset(s,13)==nil)
        local clean,ok=u.clean(s)
        assert(not ok and clean=="船�🚢�")
        assert(u.clean(s,"")=="船🚢")
        assert(select(2,u.clean(clean)))
        assert(not pcall(u.clean,s,"\255"))
        local nfc,already=u.normalize_nfc("e"..u.char(0x301))
        assert(nfc=="é" and not already and u.isnfc(nfc))
        assert(select(2,u.normalize_nfc(nfc)))
        "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn display_columns_and_truncation_keep_byte_offsets() {
    let (lua, _) = setup();
    lua.load(
        r#"
        local u = require("lua-utf8")
        local s = "X船a海"
        assert(u.width(s)==6 and u.width(s,2,2)==2 and u.width(s,-3)==2)
        assert(u.width(0x8239)==2 and u.width(0x200b,1,4)==4)
        assert(u.width("¡",true)==2 and u.width("¡",false)==1)
        assert(u.width("¡",nil,nil,3)==3 and u.width("a\1",nil,nil,1,4)==2 and u.width("a"..u.char(0x301),nil,nil,1,4)==5)
        local i,off,w=u.widthindex(s,3)
        assert(i==2 and off==2 and w==2)
        i,off,w=u.widthindex(s,7)
        assert(i==4 and off==nil and w==nil)
        assert(u.widthindex("",3)==0)
        local p,r=u.widthlimit(s,2)
        assert(p==1 and r==1 and s:sub(1,p)=="X")
        p,r=u.widthlimit(s,-4)
        assert(p==5 and r==-1 and s:sub(p)=="a海")
        p,r=u.widthlimit(s,4,2,5)
        assert(p==5 and r==1)
        p,r=u.widthlimit(s,-2,2,6)
        assert(p==6 and r==0)
        assert(u.widthlimit(s,0,2)==1 and u.widthlimit(s,-1)==#s+1)
        assert(not pcall(u.widthlimit,s,3,99))
        "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn cluster_iterator_preserves_combining_sequences_and_emoji() {
    let (lua, _) = setup();
    lua.load(
        r#"
        local u=utf8
        local accent="a"..u.char(0x301)
        local s="x"..accent.."👩‍🚀🇨🇦y"
        local parts={}
        for a,b in u.grapheme_indices(s,2,-2) do
            parts[#parts+1]=s:sub(a,b)
        end
        assert(#parts==3 and parts[1]==accent and parts[2]=="👩‍🚀" and parts[3]=="🇨🇦")
        assert(u.grapheme_indices("")()==nil)
        assert(u.reverse(accent.."x")=="x"..accent)
        assert(u.reverse(accent.."x",true)=="x"..u.char(0x301).."a")
        "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn unicode_simple_case_maps_preserve_positions_and_accept_codepoints() {
    let (lua, _) = setup();
    lua.load(
        r#"
        local u = require("lua-utf8")
        assert(u.upper("straße")=="STRAßE" and u.lower("İΣ")=="iσ")
        assert(u.title("ǆabc Ǆ")=="ǅABC ǅ")
        assert(u.fold("KΣςẞ")=="kσσß")
        assert(u.fold(0x3c2)==0x3c3 and u.title(0x1c6)==0x1c5)
        assert(u.upper(97)==65 and u.lower(65)==97)
        assert(u.upper("97")=="97")
        assert(not pcall(u.fold,0xd800) and not pcall(u.title,0x110000))
        assert(not pcall(u.upper,true) and not pcall(u.lower,"\255"))
        assert(u.ncasecmp("aΣÉ", "Aςé")==0)
        assert(u.ncasecmp("Straße","STRASSE")==1)
        assert(u.ncasecmp("É","éx")==-1 and u.ncasecmp("x","")==1)
        assert(u.ncasecmp("a\0b","A\0C")==-1 and u.ncasecmp("","")==0)
        "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn scroll_offsets_follow_mudlet_and_widget_errors_identify_the_control() {
    let (lua, _profile) = setup();
    lua.load(
        r#"
        assert(createMiniConsole("offset",0,0,160,60))
        echo("offset",string.rep("row\n",40))
        local last=getLastLineNumber("offset")
        scrollTo("offset", -10)
        assert(getScroll("offset")==last-10)
        scrollTo("offset",1000)
        echo("offset","one more\n")
        assert(getScroll("offset")==last+1)
        assert(select(2,scrollUp("absent",1))=="window does not exist")
        assert(select(2,setLabelStyleSheet("absent",""))=="label name 'absent' not found")
        assert(select(2,resetCmdLineAction("absent"))=="command line name 'absent' not found")
    "#,
    )
    .exec()
    .unwrap();
}
