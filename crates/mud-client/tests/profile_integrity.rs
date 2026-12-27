//! Exercise startup-only profile APIs in an isolated working directory.
//! Scripts exit before the transport is opened.
use std::path::Path;
use std::process::Command;

fn run(script: &str, prepare: impl FnOnce(&Path, &Path)) {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().join("profiles/Mudlet self-test");
    std::fs::create_dir_all(&home).unwrap();
    prepare(root.path(), &home);
    let path = root.path().join("run.lua");
    std::fs::write(&path, format!("{script}\nos.exit(0)\n")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_mist-client"))
        .current_dir(root.path())
        .env("HOME", root.path())
        .args(["127.0.0.1", "1", "--home"])
        .arg(&home)
        .args(["--profile", "Mudlet self-test", "--script"])
        .arg(path)
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
}

fn lua(script: &str) {
    run(script, |_, _| {});
}

#[cfg(unix)]
#[test]
fn virtual_root_never_writes_to_the_process_directory() {
    run(
        r#"
        local real = lfs.currentdir() .. "/:"
        assert(not io.open(":/mudlet-lua/new","w"))
        assert(not os.rename(":/mudlet-lua/y",":/mudlet-lua/z"))
        assert(not lfs.touch(":/mudlet-lua/new"))
        assert(not lfs.rmdir(":/empty"))
        assert(not io.exists(":/mudlet-lua/y"))
        assert(lfs.chdir(getMudletHomeDir()))
        lfs.mkdir(":/x")
        os.remove(":/mudlet-lua/y")
        assert(not lfs.attributes(real .. "/x"))
        assert(lfs.attributes(real .. "/mudlet-lua/y"))
        assert(lfs.attributes(luaGlobalPath .. "/LuaGlobal.lua"))
    "#,
        |root, _| {
            std::fs::create_dir_all(root.join(":/mudlet-lua")).unwrap();
            std::fs::create_dir(root.join(":/empty")).unwrap();
            std::fs::write(root.join(":/mudlet-lua/y"), "keep").unwrap();
        },
    );
}

#[test]
fn shrink_handlers_report_nested_changes_with_bounded_recursion() {
    lua(include_str!("../../../tools/shrink-event.lua"));
}

#[test]
fn shrink_listener_errors_do_not_change_echo_results() {
    lua(r#"
        assert(createMiniConsole("view",0,0,200,100))
        setConsoleBufferSize("view",100,10)
        local old = raiseEvent
        local calls = 0
        raiseEvent = function(event, ...)
            if event == "sysBufferShrinkEvent" then
                calls = calls + 1
                error("broken listener")
            end
            return old(event,...)
        end
        assert(echo("view",string.rep("a\n",110)))
        assert(calls == 1)
    "#);
}

#[test]
fn echo_keeps_the_receiving_console_and_an_exact_double_wrap() {
    lua(r#"
        assert(createMiniConsole("view",0,0,200,100))
        setWindowWrap("view",8)
        echo("view","aaaaaaaabbbbbbbb")
        assert(getLastLineNumber("view")==1)
        assert(getLines("view",0,2)[2]=="bbbbbbbb")
        assert(echoUserWindow("view","end"))
    "#);
}

#[test]
fn password_masking_cannot_be_disabled() {
    lua("assert(not setConfig('disablePasswordMasking',true) and not getConfig('disablePasswordMasking'))")
}

#[test]
fn certificate_checks_remain_protected() {
    lua(r#"
      for _,key in ipairs({"sslIgnoreExpired","sslIgnoreSelfSigned","sslIgnoreAll"}) do
        assert(not setConfig(key,true),key)
        assert(not getConfig(key),key)
      end
    "#);
}

#[test]
fn lua_profiles_and_logs() {
    let harness = r#"
      local base=assert
      assert=setmetatable({
        is_true=function(v) base(v==true) end,
        is_false=function(v) base(v==false) end,
        is_truthy=base, is_nil=function(v) base(v==nil) end,
        equals=function(want,got) base(want==got,tostring(got)) end
      },{__call=function(_,...)return base(...) end})
      function describe(_,f) f() end
      function it(_,f) f() end
    "#;
    lua(&format!(
        "{harness}\n{}",
        include_str!("../../../tools/profile-regressions.lua")
    ));
}

#[test]
fn bounded_irc_files_are_read_without_redirecting_a_connection() {
    run(
        r##"
      assert(getConfig("ircHostName")=="irc.libera.chat")
      assert(getConfig("ircHostPort")==6667)
      assert(getConfig("ircChannels")=="")
      assert(getIrcServer()=="irc.libera.chat")
    "##,
        |_, home| {
            let store = |name: &str, s: &str| {
                let mut bytes = ((s.len() * 2) as u32).to_be_bytes().to_vec();
                bytes.extend(s.encode_utf16().flat_map(u16::to_be_bytes));
                std::fs::write(home.join(name), bytes).unwrap();
            };
            store("irc_host", "bad host");
            store("irc_port", "70000");
            store("irc_channels", &format!("{:<8191}", "#oversize"));
        },
    );
}

#[test]
fn irc_channels_accept_exactly_sixteen_kib() {
    run("assert(getConfig('ircChannels')=='#edge')", |_, home| {
        let mut data = 16380_u32.to_be_bytes().to_vec();
        data.extend(format!("{:<8190}", "#edge").encode_utf16().flat_map(u16::to_be_bytes));
        std::fs::write(home.join("irc_channels"), data).unwrap();
    });
}

#[test]
fn irc_directories_are_not_read_as_files() {
    run("assert(getConfig('ircHostPort')==6697)", |_, home| {
        std::fs::create_dir(home.join("irc_port")).unwrap();
    });
}

#[test]
fn telnet_padding_preserves_both_sides() {
    lua(r#"
      assert(feedTelnet("head\0tail\r\n"))
      assert(getLines("main",0,1)[1]=="headtail")
    "#);
}

#[test]
fn interrupted_charset_request_finishes_on_next_iac() {
    lua(r#"
      assert(setServerEncoding("GBK"))
      assert(feedTelnet("<T_IAC><T_DO><O_CHARS>"))
      assert(feedTelnet("<T_IAC><T_SB><O_CHARS><01>;BIG5<T_IAC><T_NOP>"))
      assert(getServerEncoding()=="BIG5")
    "#);
}

#[test]
fn leading_lf_fixup_survives_charset_negotiation() {
    lua(r#"
      assert(setConfig("fixUnnecessaryLinebreaks",true))
      assert(feedTelnet("<T_IAC><T_DO><O_CHARS>"))
      assert(feedTelnet("ready><T_IAC><T_GA>"))
      local mark = getLastLineNumber()
      assert(feedTelnet("\nHP<T_IAC><T_SB><O_CHARS><03><T_IAC><T_SE>><T_IAC><T_GA>"))
      assert(getLines("main",mark,mark+1)[1]=="HP>")
    "#);
}

#[test]
fn timer_group_stops_and_restores_enabled_descendants() {
    lua(r#"
      permTimer("group","",0,"")
      permTimer("one","group",10,"")
      assert(enableTimer("group") and enableTimer("one"))
      assert(disableTimer("group"))
      assert(isActive("one","timer")==0)
      assert(enableTimer("group") and isActive("one","timer")==1)
      disableTimer("group")
      assert(enableTimer("one") and not remainingTime("one"))
    "#);
}

#[test]
fn timer_id_stays_inactive_until_cleanup() {
    lua(r#"
      local id=tempTimer(30,"")
      assert(killTimer(id) and not killTimer(id))
      assert(select(2,remainingTime(id))=="timer is inactive or expired")
    "#);
}

#[test]
fn enabling_zero_delay_permanent_timer_succeeds_without_spinning() {
    lua(r#"
      assert(permTimer("zero","",0,"error('unexpected')")>0)
      assert(enableTimer("zero"))
      assert(isActive("zero","timer")==0)
    "#);
}

#[test]
fn duplicate_trigger_parent_uses_newest() {
    lua(r#"
      permSubstringTrigger("dup","",{"first"},"")
      permSubstringTrigger("dup","",{"second"},"")
      permSubstringTrigger("child","dup",{"first"},"wrong=true")
      feedTriggers("first\n")
      assert(not wrong)
    "#);
}

#[test]
fn map_sparse_room_sequence_matches_sorted_assignment() {
    lua(r#"
      local reference={}
      for _,id in ipairs({1,2,3,6,8,10}) do
        assert(addRoom(id))
        reference[id]=getRoomName(id)
      end
      assert(#reference==#getRooms())
    "#);
}

#[test]
fn match_pool_is_off_without_workers() {
    lua(r#"
      local pool=getProfileStats().triggers.matchPool
      assert(pool.threads==0 and pool.pooledLines==0 and pool.verdict=="not enough data")
    "#);
}

#[test]
fn key_statistics_hold_retired_keys_until_cleanup() {
    lua(r#"
      local id=tempKey(65,"")
      local before=getProfileStats().keys.temp
      assert(killKey(id))
      assert(getProfileStats().keys.temp==before)
      feedTriggers("flush\n")
      assert(getProfileStats().keys.temp==before-1)
    "#);
}

#[test]
fn invalid_key_body_does_not_create_a_binding() {
    lua(r#"
      local id,message=tempKey(65,"print(")
      assert(id==-1 and message:find("unable to compile"))
      assert(permGroup("group","key"))
      assert(getKeyCode("group")==mudlet.key.unknown)
    "#);
}

#[test]
fn zip_rejects_corruption_traversal_and_excess_total() {
    use std::io::Write;
    use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};
    run(
        r#"
        local home=getMudletHomeDir()
        local archive=assert(zip.open(home.."/test.zip"))
        assert(not archive:open("../escaped"))
        assert(not archive:open("link"))
        assert(not archive:open("too-big"))
        assert(not archive:open("bad"))
        assert(not archive:open("absent"))
        local named=assert(archive:open("good"))
        assert(named:read(1)=="o" and named:read(1)=="k" and named:read(1)==nil)
        assert(archive:open(3):read(2)=="ok")
        archive:close()
        assert(not archive:open("good"))
        local ok,err=unzip(home.."/test.zip", home.."/target")
        assert(not ok and err:find("refusing to extract",1,true),err)
        assert(not lfs.attributes(home.."/escaped"))
        assert(not lfs.attributes(home.."/target/bad"))
        assert(lfs.attributes(home.."/target/good"))
        assert(lfs.attributes(home.."/target/large3"))
        assert(not lfs.attributes(home.."/target/large4"))
    "#,
        |_, home| {
            std::fs::create_dir(home.join("target")).unwrap();
            let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
            for (name, body) in [("../escaped", "unsafe"), ("bad", "BREAKME"), ("good", "ok")] {
                zip.start_file(
                    name,
                    SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
                )
                .unwrap();
                zip.write_all(body.as_bytes()).unwrap();
            }
            zip.add_symlink("link", "good", SimpleFileOptions::default()).unwrap();
            zip.start_file(
                "too-big",
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .unwrap();
            std::io::copy(
                &mut std::io::Read::take(std::io::repeat(0), 16 * 1024 * 1024 + 1),
                &mut zip,
            )
            .unwrap();
            let payload = vec![65; 15 * 1024 * 1024];
            for i in 0..5 {
                zip.start_file(
                    format!("large{i}"),
                    SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
                )
                .unwrap();
                zip.write_all(&payload).unwrap();
            }
            let mut bytes = zip.finish().unwrap().into_inner();
            let at = bytes.windows(7).position(|w| w == b"BREAKME").unwrap();
            bytes[at] = b'X';
            std::fs::write(home.join("test.zip"), bytes).unwrap();
        },
    );
}

#[test]
fn one_argument_paste_reports_shrink_immediately() {
    for operation in ["paste", "pasteWindow", "appendBuffer"] {
        lua(&r#"
        assert(createMiniConsole("view",0,0,200,100))
        setConsoleBufferSize("view",100,10)
        echo("copy\n")
        moveCursor(0,0)
        selectCurrentLine()
        copy()
        echo("view",string.rep("row\n",99))
        moveCursorEnd("view")
        local count = 0
        registerAnonymousEventHandler("sysBufferShrinkEvent", function(_, name,n)
            if name=="view" then count=count+n end
        end)
        OPERATION("view")
        assert(count==10,"OPERATION: " .. count .. "/" .. getLastLineNumber("view"))
    "#
        .replace("OPERATION", operation));
    }
}

#[test]
fn nonexistent_map_font_is_rejected_even_if_fontconfig_finds_a_substitute() {
    lua(r#"
      local before=getConfig("mapSymbolFont")
      local ok,err=setConfig("mapSymbolFont","Mist test absent font 0029")
      assert(not ok and err:find("not available",1,true))
      assert(getConfig("mapSymbolFont")==before)
    "#)
}

#[cfg(unix)]
#[test]
fn profile_descriptions_do_not_follow_directory_symlinks() {
    run(
        r#"
        assert(getProfiles().LinkedProfile==nil)
        assert(getProfileInformation("LinkedProfile")==nil)
    "#,
        |root, home| {
            std::fs::write(root.join("description.txt"), "private").unwrap();
            std::os::unix::fs::symlink(root, home.parent().unwrap().join("LinkedProfile")).unwrap();
        },
    );
}

#[test]
fn sibling_descriptions_are_read_only() {
    run(
        r#"
    assert(getProfileInformation("neighbor")=="other")
    assert(not setProfileInformation("Neighbor","overwrite"))
    assert(not clearProfileInformation("Neighbor"))
    assert(getProfileInformation("Neighbor")=="other")
    "#,
        |_, home| {
            let sibling = home.parent().unwrap().join("Neighbor");
            std::fs::create_dir(&sibling).unwrap();
            std::fs::write(sibling.join("description.txt"), "other").unwrap();
        },
    )
}

#[test]
fn profiles_named_like_known_games_have_no_built_in_description() {
    run(
        r#"
    assert(getProfileInformation("Achaea")=="")
    assert(getProfileInformation("Aetolia")=="")
    "#,
        |_, home| {
            for name in ["Achaea", "Aetolia"] {
                std::fs::create_dir(home.parent().unwrap().join(name)).unwrap();
            }
        },
    )
}

#[test]
fn mini_echo_does_not_parse_server_escape_sequences() {
    lua(r#"
    assert(createMiniConsole("view",0,0,200,100))
    local text="\27]8;;https://example.org/\7link\27]8;;\7"
    for _,enabled in ipairs({true,false}) do
        assert(setConfig("enableOSC8Hyperlinks",enabled))
        clearWindow("view")
        echo("view",text)
        assert(getLines("view",0,1)[1]==text)
    end
    "#)
}

#[test]
fn xml_profile_exports_named_rules_and_selected_variables() {
    run(
        r#"
    local home=getMudletHomeDir()
    assert(setConfig("enableOSC8Hyperlinks",false))
    assert(setConfig("commandSeparator","<&"))
    setBorderSizes(1,2,3,4)
    permAlias("walk","","^north$","send('n')")
    permTimer("weather","",0,"")
    permTimer("rain","weather",1.25,"echo('rain')")
    permSubstringTrigger("hit","",{"A<&"},"echo('hit')")
    inventory={fruit={"pear"},ready=true,password="private",amount=2}
    inventory.loop=inventory
    remember("inventory")
    apiToken="private"; remember("apiToken")
    unselected="private"
    local ok,path=saveProfile()
    assert(ok,path)
    assert(path:sub(1,#home+9)==home.."/current/",path)
    assert(path:match("/%d%d%d%d%-%d%d%-%d%d#%d%d%-%d%d%-%d%d%.xml$"),path)
    local f=assert(io.open(path))
    local xml=f:read("*a"); f:close()
    for _,v in ipairs({'enableOSC8Hyperlinks="no"','<mCommandSeparator>&lt;&amp;</mCommandSeparator>','<borderTopHeight>1</borderTopHeight>','<name>walk</name>','<time>00:00:01.250</time>','<string>A&lt;&amp;</string>','<name>inventory</name>','<value>pear</value>'}) do assert(xml:find(v,1,true),v) end
    assert(not xml:find("private",1,true))
    assert(not saveProfile(home.."/..","escape"))
    assert(not saveProfile(home,"../escape.xml"))
    assert(not saveProfile(home,"unrelated.xml"))
    local again,named=saveProfile(home.."/","named.xml")
    assert(again and named==home.."/named.xml",named)
    assert(saveProfile(home,"named"))
    "#,
        |_, home| std::fs::write(home.join("unrelated.xml"), "unrelated").unwrap(),
    )
}
#[cfg(unix)]
#[test]
fn profile_save_refuses_links_and_parent_traversal() {
    run(
        r#"
    local home=getMudletHomeDir()
    assert(not saveProfile(home.."/redirect","test"))
    assert(not saveProfile(home.."/redirect/../redirect","test"))
    assert(not saveProfile(home,"link.xml"))
    assert(not saveProfile())
    "#,
        |root, home| {
            for name in ["current", "redirect", "link.xml"] {
                std::os::unix::fs::symlink(root, home.join(name)).unwrap();
            }
        },
    )
}

#[test]
fn search_room_uses_zero_terminated_names_for_matching_and_results() {
    lua(r#"
 assert(addRoom(321))
 assert(setRoomName(321,"Prefix\0suffix"))
 assert(getRoomName(321)=="Prefix")
 assert(searchRoom(321)=="Prefix")
 assert(searchRoom("pre")[321]=="Prefix")
 assert(searchRoom("Prefix",true,true)[321]=="Prefix")
 assert(searchRoom("prefix",false,true)[321]=="Prefix")
 assert(searchRoom("suffix")[321]==nil)
 "#)
}

// The decoys require a literal colon directory and backslashes in filenames.
#[cfg(unix)]
#[test]
fn virtual_resource_names_do_not_reach_default_streams_or_module_files() {
    run(
        r#"
    for _, path in ipairs({":/demo.lua",":\\demo.lua","./:/demo.lua"}) do
        assert(not loadfile(path))
        assert(not pcall(dofile,path))
        assert(not pcall(io.lines,path))
    end
    assert(not pcall(io.input,":/in"))
    assert(not pcall(io.output,":/out"))
    package.path="./?.lua"
    assert(not pcall(require,":/demo"))
    package.path=":/?.lua"
    assert(not pcall(require,"demo"))
    assert(not io.open(":\\in","r"))
    assert(not io.open(":\\out","w"))
    assert(not io.open(lfs.currentdir().."/:/out","r"))
 "#,
        |root, _| {
            let mount = root.join(":");
            std::fs::create_dir(&mount).unwrap();
            std::fs::write(mount.join("in"), "disk input").unwrap();
            std::fs::write(mount.join("demo.lua"), "return true").unwrap();
            std::fs::write(root.join(":\\in"), "disk input").unwrap();
            std::fs::write(root.join(":\\demo.lua"), "return true").unwrap();
        },
    );
}
