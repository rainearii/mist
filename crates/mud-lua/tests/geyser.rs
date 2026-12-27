use mlua::Lua;
use mud_lua::{
    geyser::own_windows::{Change, Pane},
    profile::Profile,
};
fn setup() -> (Lua, Profile) {
    let profile = Profile::new("test", "/tmp");
    profile.windows.borrow_mut().main_window_size = Some((601, 400));
    let lua = Lua::new();
    profile.register(&lua).unwrap();
    (lua, profile)
}

#[test]
fn secondary_panes_report_the_buffer_width_even_for_an_explicit_no_wrap() {
    let (lua, _profile) = setup();
    lua.load(
        r#"
        assert(createMiniConsole("mini",0,0,300,200))
        assert(openUserWindow("dock",false))
        for _,pane in ipairs({"mini","dock"}) do
            assert(getWindowWrap(pane)==99999999)
            assert(setWindowWrap(pane,42) and getWindowWrap(pane)==42)
            assert(setWindowWrap(pane,99999999) and getWindowWrap(pane)==99999999)
        end
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn box_resize_and_delete() {
    let (lua, p) = setup();
    lua.load(
        r#"
        root=Geyser.HBox:new{name='box',x=0,y=0,width='100%',height='25%'}
        a=Geyser.Label:new({name='a',message='first'},root)
        b=Geyser.Label:new({name='b'},root)
        a:echo('one')
        a:setStyleSheet('color: red;')
        assert(getLabelStyleSheet('a') == 'color: red;')
        b:hide()
    "#,
    )
    .exec()
    .unwrap();
    {
        let mut w = p.windows.borrow_mut();
        let items = &w.widgets.items;
        assert_eq!(items["a"].size, (301, 100));
        assert_eq!(items["b"].position, (301, 0));
        assert_eq!(items["b"].size, (300, 100));
        assert!(!items["b"].visible);
        assert!(items["a"].text.contains("one"));
        w.main_window_size = Some((800, 480));
    }
    lua.load("raiseEvent('sysWindowResizeEvent',800,480)").exec().unwrap();
    assert_eq!(p.windows.borrow().widgets.items["a"].size, (400, 120));
    lua.load("root:delete()").exec().unwrap();
    assert!(p.windows.borrow().widgets.items.is_empty());
    assert!(p.windows.borrow().labels.is_empty());
    assert!(p.automation.borrow().errors.is_empty());
}
#[test]
fn console_in_scrollbox() {
    let (lua, p) = setup();
    lua.load(
        r#"
        box=Geyser.ScrollBox:new{name='scroll',x=20,y=40,width=220,height=100}
        c=Geyser.MiniConsole:new({name='chat',x=5,y=6,width='50%',height=70,wrapAt=40},box)
        c:echo('hi')
        assert(getWindowWrap('chat')==40)
    "#,
    )
    .exec()
    .unwrap();
    let w = p.windows.borrow();
    let item = &w.widgets.items["chat"];
    assert_eq!(item.position, (5, 6));
    assert_eq!(item.size, (110, 70));
    assert_eq!(item.parent, "scroll");
}
#[test]
fn gauge() {
    let (lua, p) = setup();
    lua.load("g=Geyser.Gauge:new{name='hp',x=0,y=0,width=200,height=20}; g:setValue(25,100,'low')")
        .exec()
        .unwrap();
    let w = p.windows.borrow();
    assert_eq!(
        w.widgets.items[&lua.load("return g.front.name").eval::<String>().unwrap()].size,
        (50, 20)
    );
}

#[test]
fn label_dispatch_can_delete_its_own_widget() {
    let (lua, p) = setup();
    lua.load(
        r#"
        button=Geyser.Label:new{name='button'}
        button:setClickCallback(function(first,second,event)
            assert(first == 7 and second == nil and event.x == 10)
            button:delete()
        end,7,nil)
    "#,
    )
    .exec()
    .unwrap();
    let event = lua.create_table().unwrap();
    event.set("x", 10).unwrap();
    assert!(mud_lua::geyser::dispatch_label(&p.windows, "button", "setLabelClickCallback", event).unwrap());
    assert!(p.windows.borrow().widgets.items.is_empty());
}

#[test]
fn changing_profile_style_replaces_existing_dock_overrides() {
    let (lua, profile) = setup();
    lua.load(
        r#"
        assert(openUserWindow("deck",false,false))
        assert(setUserWindowStyleSheet("deck","QLabel { color: blue; }"))
        assert(setProfileStyleSheet("QLabel { color: red; }"))
    "#,
    )
    .exec()
    .unwrap();
    let w = profile.windows.borrow();
    // Mudlet hands every open dock the profile sheet, which replaces its own.
    assert_eq!(w.widgets.items["deck"].style, "QLabel { color: red; }");
    assert_eq!(w.profile_style_sheet, "QLabel { color: red; }");
}

#[test]
fn user_window_resize_updates_nested_layout() {
    let (lua, p) = setup();
    lua.load(
        r#"
        uw=Geyser.UserWindow:new{name='status',width=320,height=240,x=30,y=10,titleText='Conditions'}
        assert(windowType('status') == 'userwindow')
        child=Geyser.Label:new({name='hp',x=0,y=0,width='50%',height='25%'},uw)
        local w,h = getUserWindowSize('status')
        assert(w==320 and h==240)
        assert(child:get_width()==160)
        calls=0
        registerAnonymousEventHandler('sysUserWindowResizeEvent',function(_,width,height,name)
            assert(width==400 and height==300 and name=='status')
            calls=calls+1
        end)
        uw:resize(400,300)
        uw:resize(400,300)
        assert(calls==1)
    "#,
    )
    .exec()
    .unwrap();
    {
        let w = p.windows.borrow();
        let item = &w.widgets.items["status"];
        assert_eq!(item.title, "Conditions");
        assert_eq!(item.position, (30, 10));
        assert_eq!(w.widgets.items["hp"].size, (200, 75));
        assert_eq!(w.widgets.items["hp"].parent, "status");
    }
    lua.load("uw:delete(); assert(not Geyser.windowList.statusContainer)")
        .exec()
        .unwrap();
    let w = p.windows.borrow();
    assert!(w.widgets.items.is_empty());
    assert!(w.user_window_sizes.is_empty());
    assert!(w.consoles.is_empty());
    assert!(p.automation.borrow().errors.is_empty());
}

#[test]
fn command_line_layout_and_reentrant_action() {
    let (lua, p) = setup();
    lua.load(
        r#"
    printCmdLine("main text")
    box=Geyser.Container:new{name="controls",x=20,y=10,width=420,height=60}
    entry=Geyser.CommandLine:new({name="chat",x=5,y=2,width="50%",height=24,stylesheet="color: red;"},box)
    assert(windowType("chat")=="commandline")
    assert(getCmdLineStyleSheet("chat")=="color: red;")
    entry:print("old")
    entry:clear()
    entry:append("hello")
    entry:append("!")
    assert(entry:getText()=="hello!" and getCmdLine()=="main text")
    assert(entry:setPlaceholder("Message") and entry:getPlaceholder()=="Message")
    assert(entry:resetPlaceholder() and entry:getPlaceholder()=="")
    assert(entry:selectText())
    entry:setAction(function(prefix,missing,text)
        assert(prefix=="say" and missing==nil and text=="hello!")
        entry:resetAction()
        entry:delete()
    end,"say",nil)
    "#,
    )
    .exec()
    .unwrap();
    {
        let w = p.windows.borrow();
        let item = &w.widgets.items["chat"];
        assert_eq!(item.position, (25, 12));
        assert_eq!(item.size, (210, 24));
        assert!(w.widgets.command_lines["chat"].selected);
    }
    assert!(mud_lua::geyser::dispatch_command_line(&p.windows, "chat", "hello!").unwrap());
    assert!(!mud_lua::geyser::dispatch_command_line(&p.windows, "chat", "hello!").unwrap());
    lua.load("assert(not windowType('chat') and not getCmdLine('chat'))")
        .exec()
        .unwrap();
}

#[test]
fn embedded_mapper_tracks_container() {
    let (lua, p) = setup();
    lua.load(
        r#"
        box=Geyser.Container:new{name="panel",x=20,y=10,width=420,height=60}
        map=Geyser.Mapper:new({name="world",x=5,y=2,width="50%",height="100%"},box)
        box:resize(300,100)
        assert(not openMapWidget())
    "#,
    )
    .exec()
    .unwrap();
    {
        let w = p.windows.borrow();
        let map = w.widgets.mapper.as_ref().unwrap();
        assert_eq!(map.position, (25, 12));
        assert_eq!(map.size, (150, 100));
    }
    lua.load("map:hide()").exec().unwrap();
    assert!(!p.windows.borrow().widgets.mapper.as_ref().unwrap().visible);
    lua.load("map:show()").exec().unwrap();
    assert_eq!(p.windows.borrow().widgets.mapper.as_ref().unwrap().size, (150, 100));
}

#[test]
fn floating_mapper_geometry_and_pending_title() {
    let (lua, p) = setup();
    lua.load(
        r#"
        map=Geyser.Mapper:new{name="world",dockPosition="floating",x=5,y=2,width=200,height=100,titleText="World"}
        assert(getMapWindowTitle()=="World")
        map:move(50,60)
        map:resize(320,240)
        local x,y,w,h=getMapWidgetGeometry()
        assert(x==50 and y==60 and w==320 and h==240)
        map:hide()
        assert(not map:setTitle("Forest") and not getMapWindowTitle())
        map:show()
        assert(getMapWindowTitle()=="Forest")
        assert(map:resetTitle() and getMapWindowTitle()=="Map - test")
        assert(map:setDockPosition("left"))
    "#,
    )
    .exec()
    .unwrap();
    assert_eq!(p.windows.borrow().widgets.mapper.as_ref().unwrap().dock, "left");
    lua.load("map:delete(); assert(not getMapWidgetGeometry()); assert(createMapper(0,0,100,100))")
        .exec()
        .unwrap();
}

#[test]
fn move_children_between_containers_and_restack() {
    let (lua, p) = setup();
    lua.load(
        r#"
        box=Geyser.ScrollBox:new{name="scroll",x=10,y=10,width=200,height=150}
        group=Geyser.Container:new{name="group",x=4,y=5,width=100,height=100}
        a=Geyser.Label:new({name="a",x=2,y=1},group)
        b=Geyser.Label:new({name="b"},group)
        b:hide()
        group:changeContainer(box)
        a:raise()
        assert(not raiseWindow("missing"))
        assert(createScrollBox("scroll","inner",0,0,10,10))
        assert(not setWindow("inner","scroll"))
    "#,
    )
    .exec()
    .unwrap();
    {
        let w = p.windows.borrow();
        let items = &w.widgets.items;
        assert_eq!(items["a"].parent, "scroll");
        assert_eq!(items["a"].position, (6, 6));
        assert_eq!(items["b"].parent, "scroll");
        assert!(!items["b"].visible);
        assert!(items["a"].stack_order > items["b"].stack_order);
    }
    lua.load("a:lower();assert(setWindow('scroll','a',4,5,false))")
        .exec()
        .unwrap();
    let w = p.windows.borrow();
    let items = &w.widgets.items;
    assert!(items["a"].visible);
    assert!(items["a"].stack_order < items["b"].stack_order);
    assert_eq!(items["a"].position, (4, 5));
}

#[test]
fn scripted_edits_and_completions_are_per_field() {
    let (lua, p) = setup();
    lua.load(
        r#"
        assert(createCommandLine("chat", 0, 0, 150, 20))
        assert(not addCmdLineSuggestion("missing","look"))
        assert(not pcall(addCmdLineSuggestion))
        assert(not pcall(addCmdLineBlacklist, false))
        printCmdLine("chat","look")
        addCmdLineSuggestion("look")
        addCmdLineSuggestion("look")
        addCmdLineSuggestion("leave")
        removeCmdLineSuggestion("leave")
        addCmdLineSuggestion("chat","listen")
        addCmdLineBlacklist("chat","Look")
        addCmdLineBlacklist("chat","listen")
        removeCmdLineBlacklist("chat","listen")
        addCmdLineBlacklist("leave")
    "#,
    )
    .exec()
    .unwrap();
    let revision = {
        let w = p.windows.borrow();
        let main = &w.widgets.command_lines["main"];
        let chat = &w.widgets.command_lines["chat"];
        assert_eq!(main.revision, 0);
        assert_eq!(main.suggestions.len(), 1);
        assert!(main.suggestions.contains("look"));
        assert!(main.blacklist.contains("leave"));
        assert!(chat.suggestions.contains("listen"));
        assert_eq!(chat.blacklist.len(), 1);
        assert!(chat.blacklist.contains("Look"));
        chat.revision
    };
    lua.load(
        r#"
        clearCmdLineSuggestions()
        clearCmdLineBlacklist("chat")
        selectCmdLineText("chat")
    "#,
    )
    .exec()
    .unwrap();
    let selected = {
        let w = p.windows.borrow();
        let main = &w.widgets.command_lines["main"];
        let chat = &w.widgets.command_lines["chat"];
        assert!(main.suggestions.is_empty());
        assert!(chat.blacklist.is_empty());
        assert!(chat.selected && chat.revision > revision);
        chat.revision
    };
    lua.load(
        r#"
        assert(deleteCommandLine("chat"))
        assert(createCommandLine("chat", 0, 0, 150, 20))
        printCmdLine("chat","look")
    "#,
    )
    .exec()
    .unwrap();
    let mut w = p.windows.borrow_mut();
    let chat = w.widgets.command_lines.get_mut("chat").unwrap();
    assert!(chat.revision > selected && !chat.selected);
    let revision = chat.revision;
    chat.clear_draft();
    assert!(chat.revision > revision && chat.text.is_empty());
}

#[test]
fn main_command_geometry_validates_before_replacing_placement() {
    let (lua, _) = setup();
    lua.load(
        r#"
        assert(getMainCommandLineGeometry() == nil)
        assert(setMainCommandLineGeometry(-10, 5, 120, 20, 35))
        assert(not setMainCommandLineGeometry(1, 2, 49, 20))
        assert(not setMainCommandLineGeometry(1, 2, 120, 9))
        assert(not setMainCommandLineGeometry(1, 2, 120, 20, 19))
        assert(not setMainCommandLineGeometry("missing", 1, 2, 120, 20))
        local x,y,width,height,parent,maximum = getMainCommandLineGeometry()
        assert(x == -10 and y == 5 and width == 120 and height == 20 and parent == "main" and maximum == 35)
        assert(resetMainCommandLineGeometry() and getMainCommandLineGeometry() == nil)
        assert(createScrollBox("box", 0, 0, 300, 80))
        assert(setMainCommandLineGeometry("box", 0, 1, 50, 10))
        x,y,width,height,parent,maximum = getMainCommandLineGeometry()
        assert(parent == "box" and maximum == nil)
        hideWindow("box")
        assert(getMainCommandLineGeometry() == nil)
        assert(not setMainCommandLineGeometry("box", 0, 0, 50, 10))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn user_window_layout_is_profile_local_and_restores_child_geometry() {
    let home = std::env::temp_dir().join(format!("mud-panel-{}", std::process::id()));
    std::fs::create_dir(&home).unwrap();
    let p = Profile::new("panel", &home);
    p.windows.borrow_mut().main_window_size = Some((800, 600));
    let lua = Lua::new();
    p.register(&lua).unwrap();
    lua.load(
        r#"
        assert(not loadWindowLayout())
        panel=Geyser.UserWindow:new{name="deck",x=8,y=12,width=300,height=210,titleText="Deck"}
        assert(getUserWindowTitle("deck")=="Deck")
        assert(setUserWindowStyleSheet("deck","color: cyan;"))
        assert(getUserWindowStyleSheet("deck")=="color: cyan;")
        child=Geyser.Label:new({name="cargo",width="50%",height=24},panel)
        echo("cargo","Cargo")
        assert(getLabelText("cargo")=="Cargo" and windowVisible("cargo"))
        -- Mudlet's wording, pinned by UI_spec and ConsoleEdges_spec.
        local function msg(f, ...) local ok, err = f(...) assert(ok == nil, "refusal expected") return err end
        createMiniConsole("mini", 0, 0, 10, 10)
        for _, f in ipairs{getUserWindowTitle, setUserWindowTitle} do
          assert(msg(f, "") == "a user window cannot have an empty string as its name")
          assert(msg(f, "nope") == "user window name 'nope' not found")
          assert(msg(f, "mini") == '"mini" is not a user window')
        end
        assert(msg(getUserWindowStyleSheet, "") == "a userwindow cannot have an empty string as its name")
        assert(msg(getUserWindowStyleSheet, "mini") == "userwindow name 'mini' not found")
        assert(msg(setUserWindowStyleSheet, "nope", "") == "userwindow name 'nope' not found")
        assert(msg(setBackgroundColor, "mini", 300, 0, 0) == "red value 300 needs to be between 0-255")
        assert(msg(setBackgroundColor, "nope", 1, 2, 3) == "window/label 'nope' not found")
        assert(setBackgroundColor(1, 2, 3) and setBackgroundColor(1, 2, 3, 0))
        assert(msg(setBackgroundColor, 1, 2, 256) == "blue value 256 needs to be between 0-255")
        assert(not pcall(setBackgroundColor, {}, 1, 2, 3))
        assert(setCommandForegroundColor("mini", 10, 20, 30) and setCommandBackgroundColor("mini", 4, 5, 6, 128))
        assert(msg(setCommandBackgroundColor, "mini", 0, 300, 0) == "green value 300 needs to be between 0-255")
        assert(msg(setCommandForegroundColor, "nope", 1, 2, 3) == "window/label 'nope' not found")
        assert(msg(setLabelCursor, "cargo", 9999)
          == "cursor shape '9999' not found. see https://doc.qt.io/qt-5/qt.html#CursorShape-enum")
        assert(msg(setTextFormat, "main",0,0,0,0,0,0,false,false,false,false,false,false,"sometimes")
          == 'blink mode must be "none", "slow" or "fast", got "sometimes"')
        deleteMiniConsole("mini")
        assert(echoUserWindow("deck","never persist this"))
        assert(saveWindowLayout())
        assert(select('#',clearUserWindow("deck"))==0)
        assert(closeUserWindow("deck"))
        assert(not windowVisible("cargo") and not windowVisible("deck"))
        showWindow("deck")
        assert(windowVisible("cargo"))
        panel:resize(440,320)
        assert(child:get_width()==220)
        assert(loadWindowLayout())
        assert(child:get_width()==150)
    "#,
    )
    .exec()
    .unwrap();
    let path = home.join("window-layout.json");
    assert!(!std::fs::read_to_string(&path).unwrap().contains("never persist"));
    let next = Profile::new("panel", &home);
    let other = Lua::new();
    next.register(&other).unwrap();
    other
        .load("assert(openUserWindow('deck',true)); assert(getUserWindowSize('deck')==300)")
        .exec()
        .unwrap();
    other
        .load(
            r#"
            assert(resizeWindow("deck",360,200))
            assert(closeUserWindow("deck"))
            assert(openUserWindow("deck",true) and getUserWindowSize("deck")==360)
            assert(loadWindowLayout() and getUserWindowSize("deck")==300)
        "#,
        )
        .exec()
        .unwrap();
    // Something else in the file's place: the save says so, and works again once it is gone.
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();
    other.load("assert(saveWindowLayout() == false)").exec().unwrap();
    assert!(path.is_dir());
    std::fs::remove_dir(&path).unwrap();
    other.load("assert(saveWindowLayout())").exec().unwrap();
    assert!(path.is_file());
    std::fs::write(path, b"broken").unwrap();
    other
        .load("assert(not loadWindowLayout()); assert(getUserWindowSize('deck')==300)")
        .exec()
        .unwrap();
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn dock_sizes_are_remembered() {
    let home = std::env::temp_dir().join(format!("mud-dock-sizes-{}", std::process::id()));
    std::fs::create_dir(&home).unwrap();
    let open = || Profile::new("panel", &home);
    let kept = |p: &Profile| serde_json::to_string(p.windows.borrow().own_windows()).unwrap();
    let set = |p: &Profile, sizes: &[(&str, i32)]| {
        let sizes = sizes.iter().map(|(side, size)| (side.to_string(), *size)).collect();
        p.windows.borrow_mut().set_dock_sizes(sizes)
    };
    let p = open();
    set(&p, &[("right", 510), ("top", 120)]).unwrap();
    // A separate window changed later keeps them.
    let place = Change::Out([5, 6, 320, 240]);
    p.windows.borrow_mut().set_own_window(Pane::View(3), place).unwrap();
    let all = r#"{"windows":{},"views":{"3":[5,6,320,240]},"docks":{"right":510,"top":120}}"#;
    assert_eq!(kept(&open()), all);
    assert!(set(&p, &[("middle", 510)]).is_err());
    assert!(set(&p, &[("left", 0)]).is_err());
    assert_eq!(kept(&open()), all);
    // Automatic again.
    set(&p, &[("top", 120)]).unwrap();
    assert!(kept(&open()).ends_with(r#""docks":{"top":120}}"#));
    // A damaged entry does not cost the others.
    std::fs::write(home.join("own-windows.json"), r#"{"docks":{"left":-5,"right":400}}"#).unwrap();
    assert_eq!(kept(&open()), r#"{"windows":{},"views":{},"docks":{"right":400}}"#);
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn own_windows_are_remembered_beside_the_layout() {
    let home = std::env::temp_dir().join(format!("mud-own-windows-{}", std::process::id()));
    std::fs::create_dir(&home).unwrap();
    // A layout file from before own windows existed still loads.
    std::fs::write(
        home.join("window-layout.json"),
        br#"{"deck":{"position":[8,12],"size":[300,210],"dock":"left"}}"#,
    )
    .unwrap();
    let open = || {
        let (p, lua) = (Profile::new("panel", &home), Lua::new());
        p.register(&lua).unwrap();
        lua.load("assert(openUserWindow('deck',true) and getUserWindowSize('deck')==300)")
            .exec()
            .unwrap();
        p
    };
    let places = |p: &Profile| serde_json::to_string(p.windows.borrow().own_windows()).unwrap();
    let set = |p: &Profile, pane, change| p.windows.borrow_mut().set_own_window(pane, change);
    let deck = || Pane::Window("deck".into());

    let p = open();
    assert_eq!(places(&p), r#"{"windows":{},"views":{}}"#);
    set(&p, deck(), Change::Out([-1900, 40, 300, 200])).unwrap();
    set(&p, Pane::View(3), Change::Out([5, 6, 320, 240])).unwrap();
    // No size, off any desktop, or no such window.
    assert!(set(&p, deck(), Change::Out([0, 0, 0, 10])).is_err());
    assert!(set(&p, deck(), Change::Out([70000, 0, 10, 10])).is_err());
    set(&p, Pane::Window("nope".into()), Change::Out([1, 2, 3, 4])).unwrap();
    let kept = r#"{"windows":{"deck":[-1900,40,300,200]},"views":{"3":[5,6,320,240]}}"#;
    assert_eq!(places(&p), kept);
    assert_eq!(places(&open()), kept);

    // Its own window's size is not the size it returns to or a layout saves.
    let resize = |p: &Profile| p.windows.borrow_mut().widgets.items.get_mut("deck").unwrap().size = (500, 400);
    resize(&p);
    let lua = Lua::new();
    p.register(&lua).unwrap();
    lua.load("assert(saveWindowLayout())").exec().unwrap();
    assert!(std::fs::read_to_string(home.join("window-layout.json"))
        .unwrap()
        .contains("[300,210]"));
    set(&p, deck(), Change::Out([-1900, 40, 300, 200])).unwrap();
    assert_eq!(set(&p, deck(), Change::Parked).unwrap(), Some((300, 210)));
    assert_eq!(p.windows.borrow().widgets.items["deck"].size, (300, 210));
    assert_eq!(places(&open()), kept);
    assert_eq!(set(&p, deck(), Change::Parked).unwrap(), None);

    // Bringing one back works even after its window is gone.
    p.windows.borrow_mut().widgets.items.clear();
    set(&p, deck(), Change::Back).unwrap();
    assert_eq!(places(&open()), r#"{"windows":{},"views":{"3":[5,6,320,240]}}"#);
    // The number remembered is bounded.
    for id in 1..200 {
        set(&p, Pane::View(id), Change::Out([0, 0, 9, 9])).unwrap();
    }
    assert_eq!(places(&p).matches("[0,0,9,9]").count(), 64);

    let path = home.join("own-windows.json");
    for damaged in [
        "broken",
        r#"{"windows":[]}"#,
        r#"{"views":{"0":[1,1,9,9],"2":[1,1,0,9]}}"#,
    ] {
        std::fs::write(&path, damaged).unwrap();
        assert_eq!(places(&open()), r#"{"windows":{},"views":{}}"#);
    }
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn multiline_text_edit_lifecycle() {
    let (lua, p) = setup();
    lua.load(
        r#"
        local pane=Geyser.ScrollBox:new{name="pane",x=0,y=0,width=300,height=200}
        local edit=Geyser.TextEdit:new({name="notes",x=1,y=2,width=210,height=80},pane)
        assert(windowType("notes")=="textedit")
        edit:setText("one\nβ")
        assert(edit:getText()=="one\nβ")
        edit:setReadOnly(true)
        edit:setPlaceholder("Journal")
        edit:setTabMovesFocus(true)
        edit:setStyleSheet("color: red")
        assert(edit:setFont("monospace"))
        edit:setFontSize(13)
        assert(not setTextEditFontSize("notes",1001))
        assert(not setTextEditFont("notes","Bad\0Font"))
        edit:clear()
        assert(edit:getText()=="")
        assert(createTextEdit("simple",0,0,100,100))
        assert(not createLabel("simple",0,0,100,100,1))
        assert(deleteTextEdit("simple"))
        assert(deleteTextEdit("simple")==false)
        assert(not getTextEditText("simple"))
    "#,
    )
    .exec()
    .unwrap();
    let w = p.windows.borrow();
    let item = &w.widgets.items["notes"];
    assert_eq!(item.parent, "pane");
    assert_eq!(item.style, "color: red");
    let edit = item.text_edit.as_ref().unwrap();
    assert!(edit.read_only && edit.tab_focus);
    assert_eq!(edit.placeholder, "Journal");
    assert_eq!(edit.font, "monospace");
    assert_eq!(edit.size, 13);
}

#[test]
fn label_roles_and_live_regions() {
    let (lua, _profile) = setup();
    lua.load(
        r#"
        assert(createLabel("hp",1,1,100,30,1))
        assert(setLabelAccessibleName("hp","Health"))
        assert(getLabelAccessibleName("hp")=="Health")
        assert(getLabelLiveRegion("hp")=="off")
        assert(setLabelLiveRegion("hp","polite"))
        assert(not setLabelLiveRegion("hp","invalid"))
        assert(getLabelLiveRegion("hp")=="polite")
        assert(setLabelAccessibleValue("hp",120))
        local value,min,max=getLabelAccessibleValue("hp")
        assert(value==100 and min==0 and max==100)
        assert(not setLabelAccessibleValue("hp",2,5,4))
        assert(not setLabelAccessibleValue("hp",0/0))
        assert(getLabelAccessibleRole("hp")=="progressbar")
        setLabelClickCallback("hp",function() end)
        assert(getLabelAccessibleRole("hp")=="button")
        assert(setLabelAccessibleRole("hp","text"))
        assert(getLabelAccessibleRole("hp")=="progressbar")
        assert(clearLabelAccessibleValue("hp"))
        assert(getLabelAccessibleRole("hp")=="text")
        assert(getLabelAccessibleValue("hp")==nil)
        assert(not setLabelAccessibleRole("hp","invalid"))
        assert(setLabelToolTip("hp","Current health"))
        assert(getLabelToolTip("hp")=="Current health")
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn label_artwork_transforms_and_cursor_changes_are_independent() {
    let (lua, p) = setup();
    p.windows.borrow_mut().image_loadable = Some(|path| path == "cursor.png");
    lua.load(
        r##"
        icon = Geyser.Label:new{name="icon",width=32,height=32}
        assert(icon:setCursor("PointingHand"))
        assert(not setLabelCursor("icon",22))
        assert(not setLabelCursor("icon","typo"))
        local function refusal(...) local ok, message = setLabelCustomCursor(...) assert(ok == nil) return message end
        assert(refusal("icon","missing") == 'couldn\'t find custom cursor, is the location "missing" correct?')
        assert(refusal("","cursor.png") == "a label cannot have an empty string as its name")
        assert(refusal("icon","") == "custom cursor location cannot be an empty string")
        assert(refusal("noSuchLabel","cursor.png") == "label name 'noSuchLabel' not found")
        assert(not pcall(setLabelCustomCursor, "", "cursor.png", "x", 1))
        assert(setSvgTint("icon",10,20,30))
        assert(setSvgTint("icon","#123456"))
        assert(setSvgTint("icon","aliceblue"))
        assert(not setSvgTint("icon","unknown"))
        assert(not setSvgTint("icon",256,20,30))
        assert(setSvgRotation("icon",42.5))
        assert(setSvgShear("icon",-1,2))
        assert(not setSvgShear("icon",1,math.huge))
        assert(not setSvgRotation("icon",0/0))
        assert(not resetSvgTransform("missing"))
    "##,
    )
    .exec()
    .unwrap();
    {
        let windows = p.windows.borrow();
        let label = &windows.labels["icon"];
        assert_eq!(label.cursor, Some(13));
        assert_eq!(label.svg_tint, Some(mud_core::Color::rgb(240, 248, 255)));
        assert_eq!(label.rotation, 42.5);
        assert_eq!(label.shear, (-1., 2.));
    }
    lua.load(
        r#"
        assert(resetSvgTransform("icon"))
        assert(setLabelCustomCursor("icon","cursor.png",3,4))
    "#,
    )
    .exec()
    .unwrap();
    {
        let windows = p.windows.borrow();
        let label = &windows.labels["icon"];
        assert_eq!(label.cursor, None);
        assert_eq!(label.custom_cursor, Some(("cursor.png".into(), 3, 4)));
        assert!(label.svg_tint.is_some());
        assert_eq!(label.rotation, 0.);
        assert_eq!(label.shear, (0., 0.));
    }
    lua.load(
        r#"
        assert(resetSvgTint("icon"))
        assert(resetLabelCursor("icon"))
        assert(setLabelCursor("icon","5"))
        assert(resetLabelCursor("icon"))
    "#,
    )
    .exec()
    .unwrap();
    let windows = p.windows.borrow();
    let label = &windows.labels["icon"];
    assert!(label.custom_cursor.is_none() && label.cursor.is_none() && label.svg_tint.is_none());
}

#[test]
fn adaptive_layout_owners_geometry_and_label_content() {
    let (lua, p) = setup();
    lua.load(
        r#"
        assert(not setAdaptiveLayout('',true))
        assert(setAdaptiveLayout('a',true) and setAdaptiveLayout('b',true))
        assert(setAdaptiveLayout('a',false))
        local i=getMainWindowInfo()
        assert(i.widthClass=='medium' and i.heightClass=='compact' and i.pixelScale==1)
        assert(i.orientation=='landscape' and i.hover and i.pointer=='fine' and i.devicePixelRatio==1)
        local x,y,w,h=getWindowGeometry('main')
        assert(x==0 and y==0 and w==601 and h==400)
        assert(not getWindowGeometry('unknown') and not getLabelSizeHint('unknown'))
        local label=Geyser.Label:new{name='test',x=12,y=19,width=320,height=110}
        label:echo("Hi<br>船&amp;")
        local sw,sh=label:getSizeHint()
        assert(sw>0 and sw<100 and sh>20 and sh<100)
        label:adjustSize()
        x,y,w,h=getWindowGeometry('test')
        assert(x==12 and y==19 and w==sw and h==sh)
    "#,
    )
    .exec()
    .unwrap();
    assert!(p.windows.borrow().adaptive_layout());
    lua.load("assert(setAdaptiveLayout('b',false))").exec().unwrap();
    assert!(!p.windows.borrow().adaptive_layout());
}

#[test]
fn local_image_dimensions() {
    let (lua, _) = setup();
    let path = std::env::temp_dir().join(format!("layout-{}.svg", std::process::id()));
    let mut file = std::fs::File::create_new(&path).unwrap();
    use std::io::Write;
    file.write_all(br#"<svg viewBox="0,0 42 27"></svg>"#).unwrap();
    drop(file);
    lua.globals().set("image", path.to_str().unwrap()).unwrap();
    let assets = tempfile::tempdir().unwrap();
    let fixture = assets.path().join("console.png");
    std::fs::write(&fixture, include_bytes!("../../../docs/console.png")).unwrap();
    lua.globals().set("fixture", fixture.to_str().unwrap()).unwrap();
    let size = lua.load("return getImageSize(image)").eval::<(u32, u32)>();
    std::fs::remove_file(path).unwrap();
    assert_eq!(size.unwrap(), (42, 27));
    lua.load(
        r#"
        local w,h=getImageSize(fixture)
        assert(w>0 and h>0)
        assert(not getImageSize('') and not getImageSize(image))
        assert(not getImageSize('.') and not getImageSize('Cargo.toml'))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn list_selection_button_state_and_command_line_ownership() {
    let (lua, _) = setup();
    lua.load(
        r#"
        local list=Geyser.List:new{name="roster", x=10,y=10,width=200,height=100,selectionMode="single"}
        local a=list:addItem{name="first",height=28,message="Alpha"}
        local b=list:addItem{name="second",height=32,message="Bravo"}
        assert(list:getItemCount()==2 and list:getItem(1)==a and b:getIndex()==2)
        list:select(a)
        list:select(b)
        assert(not a:isSelected() and b:isSelected())
        b:moveTo(1)
        assert(list:getItem(1)==b)
        local clicks=0
        local btn=Geyser.Button:new{name="toggle",x=10,y=150,width=100,height=30,twoState=true,
            clickFunction=function() clicks=clicks+1 end,downFunction=function() clicks=clicks-1 end}
        btn:press()
        assert(clicks==1 and btn.state=="down")
        btn:press()
        assert(clicks==0 and btn.state=="up")
        local field=Geyser.MainCommandLine:new{name="prompt",x=10,y=300,width=170,height=24,maxHeight=80}
        assert(getMainCommandLineGeometry()==10)
        field:print("say ")
        field:append("hello")
        assert(field:getText()=="say hello")
        field:hide()
        assert(getMainCommandLineGeometry()==nil)
        field:show()
        assert(getMainCommandLineGeometry()==10)
        resetMainCommandLineGeometry()
        field:reposition()
        assert(getMainCommandLineGeometry()==nil)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn guiutils_gauges_and_ansi_conversions() {
    let (lua, profile) = setup();
    lua.load(
        r##"
        createGauge("health",200,24,10,20,"Health","green")
        setGauge("health",3,4,"75%")
        moveGauge("health",30,50)
        resizeGauge("health",120,16)
        assert(gaugesTable.health.value==0.75)
        assert(cecho2string("<red>red<reset>!")=="red!")
        assert(decho2string("<1,2,3>Blue<r>")=="Blue")
        assert(hecho2string("#abcdedOne#r")=="One")
        assert(ansi2string(cecho2ansi("<red>Red<reset>"))=="Red")
        assert(ansi2string("é"..string.char(27).."[3Cz")=="é   z")
        local dechoText=ansi2decho(string.char(27).."[38;5;196mFire")
        assert(dechoText:find("255,0,0",1,true),dechoText)
        assert(cecho2decho("<red>Hi"):find("255,0,0",1,true))
        assert(cecho2html("<red>Hi"):find("Hi",1,true))
        assert(decho2hecho("<1,2,3>Hi"):lower():find("#010203hi",1,true))
    "##,
    )
    .exec()
    .unwrap();
    let w = profile.windows.borrow();
    assert_eq!(w.widgets.items["health_front"].size, (90, 16));
    assert_eq!(w.widgets.items["health_back"].position, (30, 50));
}

#[test]
fn optional_tab_pages_and_style_manager() {
    let (lua, p) = setup();
    lua.load(
        r#"
        local css=CSSMan.new("color: red; background-color: rgb(5,6,7)")
        assert(css:get("color")=="red")
        css:set("color","green")
        assert(css:gettable().color=="green")
        css:settable({color="white"})
        assert(css:getCSS()=="color: white;")
        tabs=Adjustable.TabWindow:new{name="dock",x=0,y=0,tabs={"Main","Room"},width=400,height=200}
        tabs.Maincenter:echo("Main")
        tabs:setTabBarColor("black")
        tabs:setActiveTabFGColor("yellow")
        tabs:setInactiveTabBGColor("grey")
        tabs:setTabBarCSS(css:getCSS())
        assert(tabs.current=="Room" and tabs.Maincenter.hidden)
        assert(not tabs:addTab("Main"))
        assert(not tabs:setActiveTab("Unknown"))
    "#,
    )
    .exec()
    .unwrap();
    let event = lua.create_table().unwrap();
    assert!(mud_lua::geyser::dispatch_label(&p.windows, "dock.tab.Main", "setLabelClickCallback", event).unwrap());
    {
        let w = p.windows.borrow();
        let items = &w.widgets.items;
        assert!(items["dock.tab.Main.page"].visible);
        assert!(!items["dock.tab.Room.page"].visible);
        assert_eq!(items["dock.tab.Main.page"].size, (400, 180));
        assert_eq!(items["dock.tab.Room"].position, (200, 0));
    }
    lua.load(
        r#"
        assert(tabs.current=="Main")
        assert(tabs:removeTab("Main") and tabs.current=="Room")
        assert(tabs:addTab("Chat",1))
        assert(tabs:setActiveTab(2) and tabs.current=="Room")
        local empty=Geyser.TabWindow:new{name="empty"}
        assert(empty:addTab("First"))
        assert(empty:removeTab("First") and empty.current==nil)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn palette_aliases_and_initial_mouse_coordinates() {
    let (lua, p) = setup();
    lua.load(
        r#"
        for i, color in ipairs({"Black","Red","Green","Yellow","Blue","Magenta","Cyan","White"}) do
            for offset = 0, 1 do
                local camel = (offset == 0 and "ansi" or "ansiLight") .. color
                local snake = (offset == 0 and "ansi_" or "ansi_light_") .. color:lower()
                local expected = Geyser.Color.hex(unpack(color_table[("ansi_%03d"):format(i - 1 + 8 * offset)]))
                assert(Geyser.Color.hex(camel) == expected)
                assert(Geyser.Color.hex(snake) == expected)
            end
        end
        local x,y = getMousePosition()
        assert(createLabel("marker", x, y, 8, 8, true))
        local title = Geyser.Label:new{name="title", fgColor="ansiLightBlack"}
        title:echo("Timer")
    "#,
    )
    .exec()
    .unwrap();
    assert_eq!(p.windows.borrow().widgets.items["marker"].position, (0, 0));
}

#[test]
fn drag_tabs_reorders_in_place_and_preserves_slot_settings() {
    let home = tempfile::tempdir().unwrap();
    let p = Profile::new("tabs", home.path());
    p.windows.borrow_mut().main_window_size = Some((601, 400));
    let lua = Lua::new();
    p.register(&lua).unwrap();
    lua.load(
        r#"
        deck = Geyser.TabWindow:new{name="deck", x=25, y=40, width=300, height=150,
            tabBarHeight=30, tabs={"A","B","C"}}
        original=deck.Acenter
    "#,
    )
    .exec()
    .unwrap();
    let drag = |button: &str, start: i32, end: i32, y: i32| {
        for (setter, x) in [("setLabelClickCallback", start), ("setLabelReleaseCallback", end)] {
            let event = lua.create_table().unwrap();
            event.set("button", button).unwrap();
            event.set("x", x).unwrap();
            event.set("y", y).unwrap();
            assert!(mud_lua::geyser::dispatch_label(&p.windows, "deck.tab.A", setter, event).unwrap());
        }
    };
    drag("RightButton", 10, 160, 5);
    drag("LeftButton", 99, 101, 5);
    drag("LeftButton", 10, 160, 31);
    drag("LeftButton", 10, 301, 5);
    lua.load("assert(table.concat(deck.tabs)=='ABC')").exec().unwrap();
    drag("LeftButton", 50, 250, 10);
    lua.load(
        r#"
        assert(table.concat(deck.tabs)=="BCA" and deck.current=="A")
        assert(deck.Acenter==original and not original.hidden and deck.Bcenter.hidden)
        assert(deck:save())
        file=getMudletHomeDir().."/AdjustableTabWindow/TabWindowTabs3.lua"
        assert(table.save(file,{other={current="D"},deck={extra="style"}}))
        assert(deck:save(3))
    "#,
    )
    .exec()
    .unwrap();
    assert_eq!(p.windows.borrow().widgets.items["deck.tab.A"].position, (225, 40));
    drag("LeftButton", 50, -150, 10);
    lua.load(
        r#"
        assert(table.concat(deck.tabs)=="ABC")
        assert(deck:setActiveTab("C"))
        assert(deck:load(3))
        local data={}
        table.load(file,data)
        assert(data.other.current=="D" and data.deck.extra=="style")
        assert(table.concat(deck.tabs)=="BCA" and deck.current=="A")
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn floating_tabs_keep_children_and_release_frames() {
    let (lua, _profile) = setup();
    lua.load(
        r#"
        local board = Geyser.TabWindow:new{name="floatingBoard", x=25, y=40, width=300, height=150,
            tabBarHeight=30, tabs={"A","B"}, current="A"}
        local page = board.Acenter
        local label = Geyser.Label:new({name="floatChild",width="50%",height=20},page)
        assert(board:detachTab(1,10,180))
        assert(not board:detachTab("A") and not board:detachTab("missing"))
        assert(board.current=="B" and page==board.Acenter and label.container==page)
        assert(board:detachTab("B") and board.current==nil)
        board.floatingPages.A:minimize()
        assert(board:attachTab("A") and board.current=="A")
        assert(not page.auto_hidden and not label.auto_hidden)
        assert(page.container==board and label:get_width()==150)
        assert(not board:attachTab("A"))
        assert(board:removeTab("B") and not board.floatingPages.B)
        assert(board:detachTab("A"))
        board:delete()
        assert(not windowType("floatChild"))
        "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn fixed_tab_restore_and_css_colors() {
    let (lua, p) = setup();
    let home = tempfile::tempdir().unwrap();
    lua.globals().set("tabDir", home.path().to_str().unwrap()).unwrap();
    lua.load(
        r#"
        local tabs = Adjustable.TabWindow:new{name="view", x=0, y=0, tabs={"A","B","C"},
            width=300, height=100, color1="rgb(12, 55, 99)", color2="rgb(22,42,66)"}
        assert(tabs:load():find("No saved settings"))
        local path = tabDir .. "/"
        local file = path .. "TabWindowTabs1.lua"
        assert(table.save(file, {view={tabs={"B","missing","A","B"},current="A"}}))
        assert(tabs:load(1, path))
        assert(tabs.current=="A" and table.concat(tabs.tabs)=="BAC")
    "#,
    )
    .exec()
    .unwrap();
    let w = p.windows.borrow();
    assert_eq!(w.widgets.items["view.tab.A"].fill, [12, 55, 99, 255]);
    assert_eq!(w.widgets.items["view.tab.B"].fill, [22, 42, 66, 255]);
    assert_eq!(w.widgets.items["view.tab.A"].position, (100, 0));
}

#[test]
fn locked_container_can_attach_at_creation() {
    let (lua, _) = setup();
    lua.load(
        r#"
        local panel = Adjustable.Container:new{name="edge", x=0, y="70%", width="100%", height="30%",
            attached="bottom", locked=true, autoLoad=false}
        assert(panel.attached=="bottom" and Adjustable.Container.Attached.bottom.edge==panel)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn deletion_events_follow_deregistration_and_allow_recreation() {
    let (lua, p) = setup();
    lua.load(
        r#"
        local seen = {}
        for _,kind in ipairs({"Label","MiniConsole","CommandLine","TextEdit","ScrollBox"}) do
          local event = "sys"..kind.."Deleted"
          registerAnonymousEventHandler(event, function(ev, name)
            assert(ev==event and windowType(name)==nil)
            table.insert(seen, ev.." "..name)
            if name=="marker" then
              assert(createLabel(name,4,3,30,20,1))
              assert(deleteTextEdit("editor"))
            end
          end)
        end
        assert(createLabel("marker",1,1,50,10,1))
        assert(createTextEdit("editor",1,1,50,10))
        assert(createCommandLine("cmd",1,1,50,10))
        assert(createMiniConsole("panel",1,1,50,10))
        assert(createScrollBox("box",1,1,50,10))
        local ok,reason = deleteMiniConsole("marker")
        assert(ok==false and reason=="miniconsole name 'marker' not found")
        assert(deleteCommandLine("main")==false)
        assert(deleteScrollBox("")==false)
        assert(hideWindow("box") and #seen==0)
        assert(deleteLabel("marker") and windowType("marker")=="label")
        assert(deleteTextEdit("editor")==false)
        assert(deleteCommandLine("cmd") and deleteMiniConsole("panel") and deleteScrollBox("box"))
        assert(table.concat(seen,"/")=="sysLabelDeleted marker/sysTextEditDeleted editor/sysCommandLineDeleted cmd/sysMiniConsoleDeleted panel/sysScrollBoxDeleted box")
        "#,
    )
    .exec()
    .unwrap();
    assert!(p.automation.borrow().errors.is_empty());
}

#[test]
fn menu_event_arguments_are_checked_before_the_command_line_is_looked_up() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        local function bad(n, f, ...)
            local ok, err = pcall(f, ...)
            assert(not ok and tostring(err):find("bad argument #"..n.." type", 1, true), tostring(err))
        end
        bad(2, addCommandLineMenuEvent, "noSuchLine", {}, "event")
        bad(3, addCommandLineMenuEvent, "noSuchLine", "label", {})
        bad(2, removeCommandLineMenuEvent, "noSuchLine", {})
        "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn element_names_are_refused_as_mudlet_refuses_them() {
    let (lua, p) = setup();
    lua.load(
        r#"
        local function two(...) local a, b = ... return tostring(a).."|"..tostring(b) end
        local function eq(got, want) assert(got==want, got) end
        eq(two(createCommandLine("",0,0,9,9)), "false|a commandLine cannot have an empty string as its name")
        eq(two(createTextEdit("",0,0,9,9)), "false|a text edit cannot have an empty string as its name")
        eq(two(createLabel("main","",0,0,9,9,1)), "false|a label cannot have an empty string as its name")
        eq(two(createMiniConsole("",0,0,9,9)), "false|a miniconsole cannot have an empty string as its name")
        eq(two(createScrollBox("main","",0,0,9,9)), "false|a scrollbox cannot have an empty string as its name")
        assert(createLabel("tag",1,2,3,4,1) and createMiniConsole("panel",0,0,9,9))
        assert(createScrollBox("box",0,0,9,9) and createCommandLine("cmd",0,0,9,9) and createTextEdit("edit",0,0,9,9))
        eq(two(createCommandLine("cmd",0,0,9,9)), "false|couldn't create commandLine")
        eq(two(createTextEdit("edit",0,0,9,9)), "false|couldn't create text edit")
        for _, make in ipairs({createMiniConsole, createScrollBox, createCommandLine, createTextEdit}) do
          eq(two(make("tag",0,0,9,9)), "false|label with the name 'tag' already exists")
        end
        eq(two(createBuffer("tag")), "false|label with the name 'tag' already exists")
        eq(two(createLabel("tag",5,6,7,8,1)), "false|label 'tag' already exists")
        eq(table.concat({getWindowGeometry("tag")},","), "1,2,3,4")
        eq(two(createLabel("panel",0,0,9,9,1)), "false|a miniconsole/userwindow with the name 'panel' already exists")
        for _, held in ipairs({"box","cmd","edit"}) do
          eq(two(createLabel(held,0,0,9,9,1)), "false|a scroll box, command line or text edit with the name '"..held.."' already exists")
        end
        eq(two(createMiniConsole("panel",4,5,60,70)), "false|miniconsole 'panel' already exists, moving/resizing 'panel'")
        eq(table.concat({getWindowGeometry("panel")},","), "4,5,60,70")
        eq(two(createScrollBox("box",6,7,80,90)), "false|scrollBox 'box' already exists, moving/resizing 'box'")
        eq(table.concat({getWindowGeometry("box")},","), "6,7,80,90")
        eq(two(setTextFormat("nope",1,2,3,4,5,6,false,false,false)), "false|window 'nope' does not exist")
        "#,
    )
    .exec()
    .unwrap();
    assert!(p.automation.borrow().errors.is_empty());
}

#[test]
fn deleted_user_window_frees_its_name_and_keeps_children_until_the_next_turn() {
    let (lua, p) = setup();
    lua.load(
        r#"
        assert(openUserWindow("dock", false) and createMiniConsole("dock","held",0,0,50,50))
        assert(createMiniConsole("dock","moved",0,0,50,50) and createLabel("dock","tag",0,0,5,5,1))
        echo("dock","old\n")
        assert(deleteMiniConsole("dock") and windowType("dock")==nil)
        local ok, why = openUserWindow("held", false)
        assert(ok==nil and why=="userwindow 'held' already exists")
        assert(openUserWindow("dock", false) and getLineCount("dock")==0, "fresh")
        assert(windowType("held")=="miniconsole" and windowType("tag")=="label")
        echo("held","line\n")
        assert(getLines("held",0,1)[1]=="line")
        assert(resizeWindow("held",60,40))
        assert(table.concat({getWindowGeometry("held")},",")=="0,0,60,40")
        assert(setWindow("main","moved",0,0,true))
        assert(openUserWindow("main", false))
        "#,
    )
    .exec()
    .unwrap();
    p.windows.borrow_mut().destroy_doomed();
    lua.load(
        r#"
        assert(windowType("held")==nil and windowType("tag")==nil)
        assert(windowType("moved")=="miniconsole" and windowType("dock")=="userwindow")
        "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn deletion_releases_nested_controls_but_not_reparented_children() {
    let (lua, p) = setup();
    lua.load(
        r#"
        assert(openUserWindow("dock"))
        assert(createScrollBox("dock","outer",0,0,200,200))
        assert(createScrollBox("outer","inner",0,0,100,100))
        assert(createLabel("inner","kept",0,0,50,20,1))
        assert(setWindow("main","kept"))
        assert(createLabel("inner","status",0,0,50,20,1))
        assert(createMiniConsole("inner","chat",0,0,50,20))
        assert(enableCommandLine("chat"))
        assert(createCommandLine("inner","command",0,0,50,20))
        assert(createTextEdit("inner","input",0,0,50,20))
        assert(setMainCommandLineGeometry("inner",0,0,50,10))
        local calls = {}
        registerAnonymousEventHandler("sysMainCommandLineMoved", function(_, where) table.insert(calls,where) end)
        registerAnonymousEventHandler("sysMiniConsoleDeleted", function(_, name) table.insert(calls,name) end)
        assert(deleteMiniConsole("dock"))
        assert(createBuffer("hidden"))
        assert(deleteMiniConsole("hidden") and windowType("hidden")==nil)
        assert(table.concat(calls,"/")=="footer/dock/hidden")
        assert(getMainCommandLineGeometry()==nil)
        -- As in Mudlet, what the window held lives until the event loop runs.
        assert(windowType("dock")==nil and windowType("chat")=="miniconsole")
        "#,
    )
    .exec()
    .unwrap();
    p.windows.borrow_mut().destroy_doomed();
    lua.load(
        r#"
        for _,name in ipairs({"dock","outer","inner","chat","command","status","input"}) do
          assert(windowType(name)==nil,name)
        end
        assert(windowVisible("kept"))
        assert(createScrollBox("outer",0,0,200,200))
        assert(not windowType("inner"))
        "#,
    )
    .exec()
    .unwrap();
    let w = p.windows.borrow();
    assert!(!w.widgets.command_lines.contains_key("chat"));
    assert!(!w.widgets.command_lines.contains_key("command"));
    assert_eq!(w.labels.len(), 1);
    assert!(w.user_window_sizes.is_empty());
    assert!(p.automation.borrow().errors.is_empty());
}

#[test]
fn map_open_events_fire_for_new_views_and_allow_reentry() {
    let (lua, _) = setup();
    lua.load(
        r#"
        local seen={}
        registerAnonymousEventHandler("mapOpenEvent", function(e) table.insert(seen,e) end)
        registerAnonymousEventHandler("sysMapWindowOpened", function(e)
            table.insert(seen,e)
            if getMapWindowTitle() then setMapWindowTitle("Opened") end
        end)
        assert(not openMapWidget("bad") and not getMapWindowTitle())
        assert(openMapWidget("right") and getMapWindowTitle()=="Opened")
        assert(not createMapper(1,2,3,4))
        assert(closeMapWidget() and openMapWidget() and closeMapWidget())
        assert(createMapper("MAIN",1,2,3,4))
        assert(createMapper(1,2,0,0))
        assert(table.concat(seen,",")=="mapOpenEvent,sysMapWindowOpened,mapOpenEvent,sysMapWindowOpened")
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn hidden_ancestors_release_input_and_block_stale_pointer_events() {
    let (lua, p) = setup();
    lua.load(
        r#"
        local footers=0
        registerAnonymousEventHandler("sysMainCommandLineMoved",function(_,where)
            if where=="footer" and not getMainCommandLineGeometry() then footers=footers+1 end
        end)
        assert(openUserWindow("dock"))
        assert(createScrollBox("outer",0,0,200,100))
        assert(createScrollBox("outer","inner",0,0,200,100))
        assert(createLabel("inner","button",0,0,50,20,1))
        setLabelClickCallback("button",function() hideWindow("outer") end)
        local function place() assert(setMainCommandLineGeometry("inner",0,30,100,20)) end
        place()
        assert(hideWindow("outer") and not windowVisible("button") and footers==1)
        assert(showWindow("outer"))
        place()
        assert(closeUserWindow("dock"))
        assert(setWindow("dock","outer") and footers==2 and not windowVisible("button"))
        assert(showWindow("dock"))
        place()
        assert(closeUserWindow("dock") and footers==3)
    "#,
    )
    .exec()
    .unwrap();
    let click = || {
        mud_lua::geyser::dispatch_label(
            &p.windows,
            "button",
            "setLabelClickCallback",
            lua.create_table().unwrap(),
        )
        .unwrap()
    };
    assert!(!click());
    lua.load("assert(showWindow('dock'))").exec().unwrap();
    assert!(click());
    assert!(!click());
}

#[test]
fn user_window_show_defers_and_coalesces_pending_resizes() {
    let (lua, _) = setup();
    lua.load(
        r#"
        local events = {}
        registerAnonymousEventHandler("sysFontChangeEvent", function(_,name,family,points)
            assert(name=="panel" and family==getFont(name) and points==10)
            assert(not windowVisible(name))
            table.insert(events,"font")
        end)
        registerAnonymousEventHandler("sysUserWindowResizeEvent", function(_,width,height,name)
            assert(windowVisible(name))
            table.insert(events,width.."x"..height)
        end)
        assert(not openUserWindow("panel",false,true,"bad"))
        assert(windowType("panel")==nil)
        assert(openUserWindow("panel",false))
        assert(table.concat(events,",")=="font,601x400")
        assert(closeUserWindow("panel"))
        assert(not openUserWindow("panel",false,true,"bad") and not windowVisible("panel"))
        assert(resizeWindow("panel",300,120))
        assert(resizeWindow("panel",340,160))
        assert(#events==2)
        assert(showWindow("panel"))
        assert(table.concat(events,",")=="font,601x400,340x160")
        assert(hideWindow("panel"))
        assert(resizeWindow("panel",330,150))
        assert(openUserWindow("panel",false))
        assert(openUserWindow("panel",false))
        assert(#events==4 and events[4]=="330x150")
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn replaced_user_window_does_not_inherit_the_old_open_request() {
    let (lua, p) = setup();
    lua.load(
        r#"
        local replace = true
        registerAnonymousEventHandler("sysFontChangeEvent",function(_,name)
            if replace then
                replace = false
                assert(deleteMiniConsole(name))
                assert(openUserWindow(name,false,true,"bottom"))
            end
        end)
        assert(not openUserWindow("dock",false,true,"top"))
        assert(windowVisible("dock"))
        registerAnonymousEventHandler("sysUserWindowResizeEvent",function(_,w,h,name)
            if name=="gone" then deleteMiniConsole(name) end
        end)
        assert(not openUserWindow("gone",false) and not windowType("gone"))
    "#,
    )
    .exec()
    .unwrap();
    assert_eq!(p.windows.borrow().widgets.items["dock"].dock, "bottom");
}

#[test]
fn parent_window_refusal_returns_false_and_creates_no_child() {
    let (lua, profile) = setup();
    lua.load(
        r#"
        local function refused(name, ok, message)
            assert(ok == false, name)
            assert(message == "window 'missing' not found", name)
            assert(windowType(name) == nil, name)
        end
        refused("box", createScrollBox("missing", "box", 1, 2, 90, 40))
        refused("mini", createMiniConsole("missing", "mini", 1, 2, 90, 40))
        refused("cmd", createCommandLine("missing", "cmd", 1, 2, 90, 40))
        refused("edit", createTextEdit("missing", "edit", 1, 2, 90, 40))
        refused("label", createLabel("missing", "label", 1, 2, 90, 40, true))
        "#,
    )
    .exec()
    .unwrap();
    let windows = profile.windows.borrow();
    assert!(windows.widgets.items.is_empty());
    assert!(!windows.widgets.command_lines.contains_key("cmd"));
    assert!(!windows.consoles.contains_key("mini"));
    assert!(!windows.labels.contains_key("label"));
}

#[test]
fn parent_window_refusal_does_not_open_a_mapper() {
    let (lua, profile) = setup();
    lua.load(
        r#"
        local opened = 0
        registerAnonymousEventHandler("mapOpenEvent", function() opened = opened + 1 end)
        for _, name in ipairs({"main", ""}) do
            for _, f in ipairs({enableCommandLine, disableCommandLine}) do
                local ok, message = f(name)
                assert(ok == nil and message == "this function is not permitted on the main command line", message)
            end
        end
        local ok, message = createMapper("missing", 1, 2, 300, 300)
        assert(ok == false and message == "window 'missing' not found")
        assert(opened == 0)
        "#,
    )
    .exec()
    .unwrap();
    assert!(profile.windows.borrow().widgets.mapper.is_none());
}

#[test]
fn parent_window_validation_precedes_name_collisions_and_geometry_changes() {
    let (lua, profile) = setup();
    lua.load(
        r#"
        local function refused(parent, child)
            local ok, message = createScrollBox(parent, child, 99, 98, 10, 11)
            assert(ok == false and message == "window '" .. parent .. "' not found")
        end
        assert(openUserWindow("dock", false))
        refused("swapped", "dock")
        assert(deleteScrollBox("dock") == false and windowType("dock") == "userwindow")
        assert(deleteMiniConsole("dock"))
        refused("dock", "orphan")
        assert(windowType("orphan") == nil)
        assert(createMiniConsole("mini", 0, 0, 120, 60))
        refused("mini", "inside")
        assert(windowType("inside") == nil)
        assert(createScrollBox("main", "existing", 3, 4, 50, 60))
        refused("missing", "existing")
        "#,
    )
    .exec()
    .unwrap();
    let windows = profile.windows.borrow();
    let item = &windows.widgets.items["existing"];
    assert_eq!(item.parent, "main");
    assert_eq!(item.position, (3, 4));
    assert_eq!(item.size, (50, 60));
}

#[test]
fn parent_window_main_alias_is_case_insensitive_and_stored_canonically() {
    let (lua, profile) = setup();
    lua.load(
        r#"
        assert(createScrollBox("Main", "MixedBox", 0, 0, 120, 60))
        assert(createCommandLine("MAIN", "cmd", 0, 0, 100, 30))
        assert(createMiniConsole("MixedBox", "nested", 0, 0, 100, 30))
        "#,
    )
    .exec()
    .unwrap();
    let windows = profile.windows.borrow();
    assert_eq!(windows.widgets.items["MixedBox"].parent, "main");
    assert_eq!(windows.widgets.items["cmd"].parent, "main");
    assert_eq!(windows.widgets.items["nested"].parent, "MixedBox");
}

#[test]
fn label_anchor_readback_reverses_only_its_own_styles() {
    let (lua, _profile) = setup();
    lua.load(
        r##"
        createLabel("links",0,0,200,20,1)
        local first = [[<a href="call('a')" style="font-size:14px" data-style="old">x</a>]]
        local second = [[<a href='b'>y</a>]]
        echo("links",first .. second)
        assert(setLinkStyle("links","#00ffff","",false))
        local one = [[<a href="call('a')" style="color: #00ffff; text-decoration: none;" data-style="old">x</a>]]
        local two = [[<a href='b' style="color: #00ffff; text-decoration: none;">y</a>]]
        assert(getLabelText("links")==one..two)
        echo("links",two..one..two)
        resetLinkStyle("links")
        assert(getLabelText("links")==second..first..two)
        setLinkStyle("links",'red" x="',"")
        assert(not getLabelText("links"):find([[" x="]],1,true))
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn console_functions_refuse_other_widget_kinds_as_mudlet_does() {
    let (lua, _profile) = setup();
    lua.load(
        r##"
        assert(createLabel("lab",0,0,50,20,1))
        assert(createScrollBox("box",0,0,50,20))
        assert(createTextEdit("main","edit",0,0,50,20))
        assert(createCommandLine("main","line",0,0,50,20))
        local function same(want, ...)
            local got = {n = select("#", ...), ...}
            assert(got.n == 2 and got[1] == nil and got[2] == want, tostring(got.n) .. " " .. tostring(got[2]))
        end
        for kind, name in pairs({label = "lab", scrollbox = "box", textedit = "edit", commandline = "line"}) do
            local missing = ('window "%s" not found'):format(name)
            for _, f in ipairs({enableScrollBar, disableScrollBar, getScrollBarVisible,
                                enableHorizontalScrollBar, disableHorizontalScrollBar}) do
                same(missing, f(name))
            end
            same(('window "%s" is of type "%s", which this function cannot use'):format(name, kind), clearWindow(name))
            if kind ~= "label" then
                same(missing, setFont(name, "Ubuntu Mono"))
                same(missing, getFontSize(name))
                same(missing, setFontSize(name, 10))
            end
            if kind ~= "commandline" then
                same(('command line "%s" not found'):format(name), enableCommandLine(name))
                same(('command line "%s" not found'):format(name), disableCommandLine(name))
            end
        end
        for name, kind in pairs({box = "scroll box", edit = "text edit", line = "command line"}) do
            local setter = ({box = "setProfileStyleSheet", edit = "setTextEditStyleSheet", line = "setCmdLineStyleSheet"})[name]
            same(("'%s' is a %s, use %s() to set its background"):format(name, kind, setter), setBackgroundColor(name, 1, 2, 3))
            same(("'%s' is a %s, whose background color cannot be read back"):format(name, kind), getBackgroundColor(name))
        end
        assert(setBackgroundColor("lab", 1, 2, 3) == true)
        same('window "nowhere" not found', clearWindow("nowhere"))
        same('command line "nowhere" not found', enableCommandLine("nowhere"))
        assert(disableCommandLine("line") == true and enableCommandLine("line") == true)

        assert(getFontSize("lab") > 0)
        assert(setFont("lab", "Ubuntu Mono") and setFontSize("lab", 17) == true)
        assert(getFontSize("lab") == 17 and getFont("lab") == "Ubuntu Mono")
        assert(setFont("lab", "monospace") and getFontSize("lab") == 17)
        setLabelStyleSheet("lab", "font-size: 12px;")
        assert(getFontSize("lab") == 9)
        setLabelStyleSheet("lab", "font-size: 48px;")
        assert(getFontSize("lab") == 36)
        "##,
    )
    .exec()
    .unwrap();
}

// ConsoleFontsByName_spec.lua: style words, the profile font event and the
// rows a window's own command line takes.
#[test]
fn console_fonts_follow_mudlet() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        local seen = {}
        registerAnonymousEventHandler("sysSettingChanged", function(_, key, family, size)
            if key == "main window font" then
                -- a handler may read the windows while the event runs
                seen[#seen + 1] = {family, size, getFontSize("main")}
            end
        end)
        local family, other
        for name in pairs(getAvailableFonts()) do
            if name ~= getFont("main") then
                if not family then family = name elseif not other then other = name end
            end
        end
        local size = getFontSize("main") + 1

        assert(setFontSize("main", size) == true)
        assert(#seen == 1 and seen[1][2] == size and seen[1][3] == size)
        assert(setFontSize(size) == true and #seen == 1, "an unchanged size is no event")
        assert(setFont("main", family) == true)
        assert(#seen == 2 and seen[2][1] == family and seen[2][2] == size)

        assert(createMiniConsole("mini", 0, 0, 300, 200) == true)
        assert(setFontSize("mini", 9) == true and setFont("mini", other) == true)
        assert(#seen == 2, "only the main console's font is a profile setting")

        assert(setFont("mini", family .. " Bold") == true)
        assert(getFont("mini") == family)
        assert(setFont("mini", family .. " Bold Italic") == true and getFont("mini") == family)
        local ok, why = setFont("mini", family .. " Nonsense")
        assert(ok == nil and why == ("font '%s Nonsense' is not available"):format(family))

        local rows = getRowCount("mini")
        assert(enableCommandLine("mini") == true)
        assert(getRowCount("mini") < rows)
        assert(disableCommandLine("mini") == true)
        assert(getRowCount("mini") == rows)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_style_sheet_gives_a_label_its_text_as_qt_reads_it() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        createLabel("qss", 0, 0, 10, 10, 1)
        local function text(sheet)
            echo("qss", "before")
            assert(setLabelStyleSheet("qss", sheet))
            local now = getLabelText("qss")
            setLabelStyleSheet("qss", "")
            return now
        end
        local function same(want, sheet) local got = text(sheet) assert(got == want, sheet .. " -> " .. got) end
        same("from the sheet", 'qproperty-text: "from the sheet";')
        same("xA y", 'qproperty-text: "x\\41 y";')
        same("a中b", 'qproperty-text: "a\\中b";')
        same("xFFFFF y", 'qproperty-text: "x\\FFFFF y";')
        same("a\r\nb", 'qproperty-text: "a\\\r\nb";')
        same("first", 'QLabel { qproperty-text: "first"; } QLabel:hover { qproperty-text: "x\\a"; }')
        for _, sheet in ipairs({
            'qproperty-text: "t"; qproperty-toolTip: "a\\a b";',
            'QPushButton { color: "\\a"; } QLabel { qproperty-text: "t"; }',
            'QPushButton { qproperty-text: "t"; }',
            'qproperty-text: "from the\nsheet";',
            "qproperty-toolTip: 'a\fb'; qproperty-text: 't';",
            '@media screen { QLabel { color: "\\a"; } } QLabel { qproperty-text: "t"; }',
            'qproperty-text: "never ends;',
            'qproperty-text: "x\\1F600 y";', 'qproperty-text: "\\10000";', 'qproperty-text: "x\\0 y";',
            'qproperty-text: "x\\a y";', 'qproperty-text: "x\\d y";',
        }) do
            same("before", sheet)
        end
        "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_label_keeps_its_style_sheet_in_step_with_its_background() {
    let (lua, _p) = setup();
    let dir = std::env::temp_dir().join(format!("mist-label-sheet-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let svg = dir.join("under.svg");
    std::fs::write(
        &svg,
        "\u{feff}  <svg xmlns='http://www.w3.org/2000/svg' width='4' height='4'/>",
    )
    .unwrap();
    lua.globals().set("svg", svg.to_str().unwrap()).unwrap();
    lua.load(
        r#"
        createLabel("fresh", 0, 0, 10, 10, 0)
        local r, g, b, a = getBackgroundColor("fresh")
        assert(r == 32 and g == 32 and b == 32 and a == 255, table.concat({r, g, b, a}, ","))
        local born = getLabelStyleSheet("fresh")
        assert(born == "background-color: rgba(32, 32, 32, 255);", born)

        createLabel("lab", 0, 0, 10, 10, 1)
        local function reset(sheet)
            assert(setLabelStyleSheet("lab", sheet))
            assert(resetBackgroundImage("lab"))
            return getLabelStyleSheet("lab")
        end
        local function same(want, sheet) local got = reset(sheet) assert(got == want, sheet .. " -> [" .. got .. "]") end
        same("color: red;", "background-image: url(a.png);color: red;")
        same("color: red; ", "color: red; BACKGROUND-IMAGE : url('a;b.png');")
        same("", "background-image: url(a.png)")
        same("QLabel { background-image: url(a.png); }", "QLabel { background-image: url(a.png); }")
        same("/* background-image: url(a.png); */", "/* background-image: url(a.png); */")
        same("x-background-image: url(a.png);", "x-background-image: url(a.png);")

        local function colour(sheet)
            assert(setLabelStyleSheet("lab", sheet))
            assert(setBackgroundColor("lab", 1, 2, 3, 4))
            return getLabelStyleSheet("lab")
        end
        local function painted(want, sheet) local got = colour(sheet) assert(got == want, sheet .. " -> [" .. got .. "]") end
        painted("background-color: rgba(1, 2, 3, 4);", "")
        painted("color: red;\nbackground-color: rgba(1, 2, 3, 4);", "color: red;")
        painted("color: red;\nbackground-color: rgba(1, 2, 3, 4);", "color: red;\n")
        painted("background-color: rgba(1, 2, 3, 4); color: red;", "background-color: blue; color: red;")
        painted(
            "selection-background-color: blue;\nbackground-color: rgba(1, 2, 3, 4);",
            "selection-background-color: blue;"
        )

        setLabelStyleSheet("lab", "")
        echo("lab", "kept")
        assert(setBackgroundImage("lab", svg))
        assert(getLabelText("lab") == "kept", getLabelText("lab"))
        assert(setBackgroundImage("lab", ""))
        assert(getLabelText("lab") == "", getLabelText("lab"))
        "#,
    )
    .exec()
    .unwrap();
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn user_windows_and_command_lines_are_born_with_mudlets_titles_and_sheets() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        createMiniConsole("clear", 0, 0, 400, 50)
        setBackgroundColor("clear", 10, 20, 30, 0)
        resetFormat("clear")
        echo("clear", "plain")
        selectSection("clear", 0, 1)
        local format = getTextFormat("clear")
        assert(table.concat(format.background, ",") == "10,20,30" and format.backgroundAlpha == 0,
          table.concat(format.background, ",") .. " " .. format.backgroundAlpha)

        local profile = getProfileName and getProfileName() or ""
        openUserWindow("uw", false)
        assert(getUserWindowTitle("uw") == "uw")
        setUserWindowTitle("uw", "mine")
        assert(resetUserWindowTitle("uw"))
        assert(getUserWindowTitle("uw") == "User window - " .. profile .. " - uw", getUserWindowTitle("uw"))

        assert(setUserWindowStyleSheet("uw", 'QDockWidget { qproperty-windowTitle: "from the style sheet"; }'))
        assert(getUserWindowTitle("uw") == "from the style sheet")
        assert(setUserWindowStyleSheet("uw", 'QLabel { qproperty-windowTitle: "not a dock"; }'))
        assert(getUserWindowTitle("uw") == "from the style sheet")

        local css = 'QDockWidget { qproperty-windowTitle: "from the profile"; }'
        assert(setProfileStyleSheet(css))
        openUserWindow("later", false)
        for _, name in ipairs({"uw", "later"}) do
            assert(getUserWindowTitle(name) == "from the profile", getUserWindowTitle(name))
            assert(getUserWindowStyleSheet(name) == css, getUserWindowStyleSheet(name))
        end
        setProfileStyleSheet("")
        assert(getUserWindowStyleSheet("uw") == "")
        assert(getUserWindowTitle("uw") == "from the profile")

        local born = "QPlainTextEdit{background-color: rgb(0, 0, 0);}"
        createCommandLine("line", 0, 0, 10, 10)
        assert(getCmdLineStyleSheet("line") == born, getCmdLineStyleSheet("line"))
        assert(setCmdLineStyleSheet("line", "color: red;"))
        assert(deleteCommandLine("line"))
        createCommandLine("line", 0, 0, 10, 10)
        assert(getCmdLineStyleSheet("line") == born, getCmdLineStyleSheet("line"))
        createMiniConsole("mini", 0, 0, 10, 10)
        assert(enableCommandLine("mini"))
        assert(getCmdLineStyleSheet("mini") == born, getCmdLineStyleSheet("mini"))
        "#,
    )
    .exec()
    .unwrap();
}

// Mudlet UI_spec: scroll boxes, command lines and text edits have a name space each.
#[test]
fn one_name_can_be_a_scroll_box_a_command_line_and_a_text_edit() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        assert(createTextEdit("shared", 30, 40, 160, 110))
        assert(createScrollBox("shared", 10, 20, 120, 90))
        assert(createCommandLine("shared", 0, 120, 50, 30))
        local ok, why = createTextEdit("shared", 1, 2, 3, 4)
        assert(ok == false and why == "couldn't create text edit", why)
        ok, why = createCommandLine("shared", 1, 2, 3, 4)
        assert(ok == false and why == "couldn't create commandLine", why)
        assert(windowType("shared") == "scrollbox")
        assert(table.concat({getWindowGeometry("shared")}, ",") == "10,20,120,90")
        ok, why = setBackgroundColor("shared", 1, 2, 3)
        assert(why == "'shared' is a scroll box and a text edit and a command line, use setProfileStyleSheet() or setTextEditStyleSheet() or setCmdLineStyleSheet() to set its background", why)
        ok, why = getBackgroundColor("shared")
        assert(why == "'shared' is a scroll box and a text edit and a command line, whose background color cannot be read back", why)

        assert(deleteScrollBox("shared"))
        assert(windowType("shared") == "commandline", windowType("shared"))
        assert(table.concat({getWindowGeometry("shared")}, ",") == "0,120,50,30")
        assert(deleteTextEdit("shared"))
        assert(windowType("shared") == "commandline")
        ok, why = deleteTextEdit("shared")
        assert(ok == false and why == "text edit name 'shared' not found", why)
        assert(createTextEdit("shared", 30, 40, 160, 110))
        assert(deleteCommandLine("shared"))
        assert(windowType("shared") == "textedit")
        assert(table.concat({getWindowGeometry("shared")}, ",") == "30,40,160,110")
        assert(deleteTextEdit("shared"))
        assert(windowType("shared") == nil)
        "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_sent_command_is_on_the_main_console_at_once_in_the_command_colours() {
    let (lua, p) = setup();
    lua.load(
        r#"
        function lastFull()
            moveCursor("main", 0, getLastLineNumber("main") - 1)
            return getCurrentLine()
        end
        function colours(text)
            assert(lastFull() == text, lastFull())
            assert(selectString(text, 1) >= 0)
            local fg, bg = table.concat({getFgColor()}, ","), table.concat({getBgColor()}, ",")
            deselect()
            moveCursorEnd()
            return fg .. " on " .. bg
        end
        setConfig("showSentText", "script")
        echo("text\n")
        send("first", true)
        assert(colours("first") == "113,113,0 on 0,0,0", colours("first"))
        setCommandForegroundColor(1, 2, 3)
        setCommandBackgroundColor(4, 5, 6)
        send("second", true)
        assert(colours("second") == "1,2,3 on 4,5,6", colours("second"))
        send("quiet", false)
        assert(lastFull() == "second", lastFull())
        moveCursorEnd()
        echo("hp> \n")
    "#,
    )
    .exec()
    .unwrap();
    {
        let mut windows = p.windows.borrow_mut();
        let row = windows.main.buffer.lines.len() - 2;
        windows.main.buffer.lines[row].prompt = true;
    }
    lua.load(r#"send("look", true) assert(lastFull() == "hp> look", lastFull())"#)
        .exec()
        .unwrap();
    {
        let mut windows = p.windows.borrow_mut();
        let row = windows.main.buffer.lines.len() - 2;
        assert!(!windows.main.buffer.lines[row].prompt);
        // The server echoes while a password is typed: nothing is printed.
        windows.remote_echo = true;
    }
    lua.load(r#"send("hunter2", true) assert(lastFull() == "hp> look", lastFull())"#)
        .exec()
        .unwrap();
    assert!(p.automation.borrow().command_echoes.is_empty());
}

// Mudlet ConsoleCursorByName_spec: the upper pane of a split mini console
// keeps 6 of every 8 pixels its 3px handle leaves, rounded half up.
#[test]
fn a_scrolled_back_mini_console_counts_the_rows_of_its_upper_pane() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        for _, height in ipairs({40, 65, 140, 400}) do
            assert(createMiniConsole("split", 0, 0, 300, height))
            assert(createMiniConsole("whole", 0, 0, 300, math.floor((height - 3) * 0.75 + 0.5)))
            for i = 1, 300 do echo("split", "line " .. i .. "\n") end
            local full = getRowCount("split")
            scrollTo("split", 10)
            local rows = getRowCount("split")
            assert(rows == getRowCount("whole"), height .. "px: " .. rows)
            assert(height < 100 or rows < full, height .. "px: " .. rows .. " of " .. full)
            scrollTo("split")
            assert(getRowCount("split") == full)
            scrollTo("split", 10)
            clearWindow("split")
            assert(getRowCount("split") == full)
            deleteMiniConsole("split")
            deleteMiniConsole("whole")
        end

        -- A buffer is never laid out: Mudlet answers with its unset grid size.
        assert(createBuffer("store"))
        assert(getColumnCount("store") == -1 and getRowCount("store") == -1)
        assert(getScrollBarVisible("store") == false)
        enableScrollBar("store")
        assert(getScrollBarVisible("store") == true)

        -- Mudlet quotes the name it was given, "main" included.
        disableTimeStamps("main")
        assert(enableTimeStamps("") == true)
        local _, why = enableTimeStamps()
        assert(why == "timestamps were already enabled for the main console", why)
        _, why = enableTimeStamps("main")
        assert(why == 'timestamps were already enabled for the "main" console', why)
        assert(disableTimeStamps("main") == true)
        _, why = disableTimeStamps("main")
        assert(why == 'timestamps were not enabled for the "main" console', why)

        local ok, why = getRowCount("nobody")
        assert(ok == nil and why == 'window "nobody" not found', why)

        -- Mudlet checks the line before it looks for the console.
        assert(not pcall(scrollTo, "nobody", "last"))
        local ok, why = scrollTo("nobody", 3)
        assert(ok == nil and why == 'window "nobody" not found', why)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn console_size_events_follow_the_pane_and_wait_while_it_is_hidden() {
    let (lua, p) = setup();
    lua.load(
        r#"
        local seen = {}
        registerAnonymousEventHandler("sysConsoleSizeChanged", function(_, name, ...)
          seen[#seen+1] = table.concat({name, ...}, " ")
        end)
        local function take() local all = table.concat(seen, "/"); seen = {}; return all end
        local function grid(name, stamps)
          return table.concat({name, getColumnCount(name), getRowCount(name), stamps or 0}, " ")
        end
        local function expect(want) local got = take(); assert(got==want, got.." expected "..want) end

        assert(createMiniConsole("pane",0,0,300,200))
        expect(grid("pane"))
        assert(resizeWindow("pane",400,250))
        expect(grid("pane"))
        -- Neither a font change nor the same size again moves the pane.
        setFontSize("pane", getFontSize("pane")+6)
        resizeWindow("pane",400,250)
        hideWindow("pane") showWindow("pane")
        expect("")

        enableTimeStamps("pane")
        expect(grid("pane",13))
        disableTimeStamps("pane")
        expect(grid("pane"))

        hideWindow("pane")
        resizeWindow("pane",200,100) enableTimeStamps("pane")
        expect("")
        showWindow("pane")
        expect(grid("pane",13))
        hideWindow("pane")
        resizeWindow("pane",300,300) resizeWindow("pane",200,100)
        showWindow("pane")
        expect("")

        enableCommandLine("pane")
        expect(grid("pane",13))
        disableCommandLine("pane")
        expect(grid("pane",13))

        openUserWindow("dock",false)
        expect(grid("dock"))
        hideWindow("dock")
        createMiniConsole("dock","inner",0,0,300,200)
        expect("")
        showWindow("dock")
        expect(grid("inner"))

        createBuffer("hidden") enableTimeStamps("hidden")
        expect("")
    "#,
    )
    .exec()
    .unwrap();
    assert!(p.automation.borrow().errors.is_empty());
}

#[test]
fn console_size_events_report_the_split_and_survive_their_handlers() {
    let (lua, p) = setup();
    lua.load(
        r#"
        assert(createMiniConsole("pane",0,0,300,200))
        for i=1,60 do echo("pane","line "..i.."\n") end
        local rows, full = {}, getRowCount("pane")
        local id = registerAnonymousEventHandler("sysConsoleSizeChanged", function(_, _, _, high)
          rows[#rows+1] = high
        end)
        scrollTo("pane",10)
        local split = getRowCount("pane")
        assert(split < full)
        scrollTo("pane",20) scrollTo("pane") scrollTo("pane",10) clearWindow("pane")
        assert(table.concat(rows," ")==table.concat({split,full,split,full}," "), table.concat(rows," "))
        killAnonymousEventHandler(id)

        local calls = 0
        id = registerAnonymousEventHandler("sysConsoleSizeChanged", function(_, name)
          calls = calls+1
          resizeWindow(name,333,222)
        end)
        resizeWindow("pane",500,400)
        assert(calls==2, calls)
        killAnonymousEventHandler(id)

        registerAnonymousEventHandler("sysConsoleSizeChanged", function(_, name) deleteMiniConsole(name) end)
        assert(resizeWindow("pane",500,400) and windowType("pane")==nil)
    "#,
    )
    .exec()
    .unwrap();
    assert!(p.automation.borrow().errors.is_empty());
}

#[test]
fn deleting_a_window_named_main_leaves_the_main_window_alone() {
    let (lua, p) = setup();
    lua.load(
        r#"
        assert(openUserWindow("main",false))
        assert(createLabel("main","tag",0,0,50,20,1))
        assert(setMainCommandLineGeometry("main",1,2,100,30))
        printCmdLine("typed")
        assert(deleteMiniConsole("main"))
        assert(select(5,getMainCommandLineGeometry())=="main")
        assert(getCmdLine()=="typed")
    "#,
    )
    .exec()
    .unwrap();
    p.windows.borrow_mut().destroy_doomed();
    lua.load(r#"assert(windowType("tag")=="label") assert(getCmdLine()=="typed")"#)
        .exec()
        .unwrap();
}

// windowType

#[test]
fn window_type_explains_an_unknown_name() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        local kind, why = windowType("nope")
        assert(kind == nil, tostring(kind))
        assert(why == "'nope' is not a known label, any type of console, command line, text edit, nor scroll box", tostring(why))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn window_type_does_not_take_an_empty_name_for_main() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        local kind, why = windowType("")
        assert(kind == nil, tostring(kind))
        assert(why == "'' is not a known label, any type of console, command line, text edit, nor scroll box", tostring(why))
    "#,
    )
    .exec()
    .unwrap();
}

// label images

#[test]
fn new_text_replaces_a_labels_pixmap() {
    let (lua, p) = setup();
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("a.png");
    std::fs::write(&png, include_bytes!("../../../docs/console.png")).unwrap();
    lua.globals().set("png", png.to_str().unwrap()).unwrap();
    lua.load(
        r#"
        assert(createLabel("l", 0, 0, 40, 20, true))
        assert(setBackgroundImage("l", png))
        assert(echo("l", "hi"))
    "#,
    )
    .exec()
    .unwrap();
    assert_eq!(p.windows.borrow().labels["l"].image, None);
}

#[test]
fn the_same_text_again_keeps_a_labels_pixmap() {
    let (lua, p) = setup();
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("a.png");
    std::fs::write(&png, include_bytes!("../../../docs/console.png")).unwrap();
    lua.globals().set("png", png.to_str().unwrap()).unwrap();
    lua.load(
        r#"
        assert(createLabel("l", 0, 0, 40, 20, true))
        assert(setBackgroundImage("l", png))
        assert(echo("l", ""))
    "#,
    )
    .exec()
    .unwrap();
    assert!(p.windows.borrow().labels["l"].image.is_some());
}

/// A one-pixel GIF.
const GIF: &[u8] = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff\
    ,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;";

#[test]
fn style_sheet_text_replaces_a_labels_pixmap_and_movie() {
    let (lua, p) = setup();
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("a.png");
    std::fs::write(&png, include_bytes!("../../../docs/console.png")).unwrap();
    let gif = dir.path().join("a.gif");
    std::fs::write(&gif, GIF).unwrap();
    lua.globals().set("png", png.to_str().unwrap()).unwrap();
    lua.globals().set("gif", gif.to_str().unwrap()).unwrap();
    lua.load(
        r#"
        assert(createLabel("pixmap", 0, 0, 40, 20, true))
        assert(setBackgroundImage("pixmap", png))
        assert(setLabelStyleSheet("pixmap", 'qproperty-text: "hi";'))
        assert(createLabel("movie", 0, 0, 40, 20, true))
        assert(setMovie("movie", gif))
        assert(setLabelStyleSheet("movie", 'qproperty-text: "hi";'))
        -- The text a label already has changes nothing.
        assert(createLabel("same", 0, 0, 40, 20, true))
        assert(setMovie("same", gif))
        assert(setLabelStyleSheet("same", 'qproperty-text: "";'))
    "#,
    )
    .exec()
    .unwrap();
    let windows = p.windows.borrow();
    assert_eq!(windows.labels["pixmap"].image, None);
    assert!(windows.labels["movie"].movie.is_none());
    assert!(windows.labels["same"].movie.is_some());
}

#[test]
fn a_raster_or_empty_image_replaces_a_labels_movie() {
    let (lua, p) = setup();
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("a.png");
    std::fs::write(&png, include_bytes!("../../../docs/console.png")).unwrap();
    let svg = dir.path().join("a.svg");
    std::fs::write(&svg, "<svg xmlns='http://www.w3.org/2000/svg' width='30' height='12'/>").unwrap();
    let gif = dir.path().join("a.gif");
    std::fs::write(&gif, GIF).unwrap();
    lua.globals().set("png", png.to_str().unwrap()).unwrap();
    lua.globals().set("svg", svg.to_str().unwrap()).unwrap();
    lua.globals().set("gif", gif.to_str().unwrap()).unwrap();
    lua.load(
        r#"
        for _, name in ipairs({"raster", "empty", "vector"}) do
          assert(createLabel(name, 0, 0, 40, 20, true))
          assert(setMovie(name, gif))
        end
        assert(setBackgroundImage("raster", png))
        assert(setBackgroundImage("empty", ""))
        assert(setBackgroundImage("vector", svg))
    "#,
    )
    .exec()
    .unwrap();
    let windows = p.windows.borrow();
    assert!(windows.labels["raster"].movie.is_none());
    assert!(windows.labels["empty"].movie.is_none());
    assert!(windows.labels["vector"].movie.is_some());
}

#[test]
fn resetting_the_background_image_removes_a_movie_but_not_text() {
    let (lua, p) = setup();
    let dir = tempfile::tempdir().unwrap();
    let gif = dir.path().join("a.gif");
    std::fs::write(&gif, GIF).unwrap();
    lua.globals().set("gif", gif.to_str().unwrap()).unwrap();
    lua.load(
        r#"
        assert(createLabel("movie", 0, 0, 40, 20, true))
        assert(setMovie("movie", gif))
        assert(resetBackgroundImage("movie"))
        assert(createLabel("text", 0, 0, 40, 20, true))
        assert(echo("text", "stays"))
        assert(resetBackgroundImage("text"))
    "#,
    )
    .exec()
    .unwrap();
    let windows = p.windows.borrow();
    assert!(windows.labels["movie"].movie.is_none());
    assert_eq!(windows.widgets.items["text"].text, "stays");
}

#[test]
fn a_size_hint_keeps_the_dimensions_the_image_was_set_with() {
    let (lua, _p) = setup();
    let dir = tempfile::tempdir().unwrap();
    let svg = dir.path().join("a.svg");
    std::fs::write(&svg, "<svg xmlns='http://www.w3.org/2000/svg' width='30' height='12'/>").unwrap();
    lua.globals().set("svg", svg.to_str().unwrap()).unwrap();
    lua.load(
        r#"
        assert(createLabel("l", 0, 0, 40, 20, true))
        assert(setBackgroundImage("l", svg))
        function hint() local w, h = getLabelSizeHint("l") return w .. "x" .. h end
    "#,
    )
    .exec()
    .unwrap();
    let check = |want: &str| lua.load(format!("assert(hint() == '{want}', hint())")).exec().unwrap();
    std::fs::write(&svg, "<svg xmlns='http://www.w3.org/2000/svg' width='50' height='20'/>").unwrap();
    check("30x12");
    lua.load("assert(setBackgroundImage('l', svg))").exec().unwrap();
    check("50x20");
    std::fs::remove_file(&svg).unwrap();
    check("50x20");
    // A failed reload keeps what the label shows.
    lua.load("assert(not setBackgroundImage('l', svg))").exec().unwrap();
    check("50x20");
}

#[test]
fn new_text_keeps_a_labels_svg() {
    let (lua, p) = setup();
    let dir = tempfile::tempdir().unwrap();
    let svg = dir.path().join("a.svg");
    std::fs::write(&svg, "<svg xmlns='http://www.w3.org/2000/svg' width='30' height='12'/>").unwrap();
    lua.globals().set("svg", svg.to_str().unwrap()).unwrap();
    lua.load(
        r#"
        assert(createLabel("l", 0, 0, 40, 20, true))
        assert(setBackgroundImage("l", svg))
        assert(echo("l", "hi"))
    "#,
    )
    .exec()
    .unwrap();
    assert!(p.windows.borrow().labels["l"].image.is_some());
}

#[test]
fn a_pixmap_label_hints_the_image_size() {
    let (lua, _p) = setup();
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("a.png");
    std::fs::write(&png, include_bytes!("../../../docs/console.png")).unwrap();
    lua.globals().set("png", png.to_str().unwrap()).unwrap();
    lua.load(
        r#"
        assert(createLabel("l", 0, 0, 40, 20, true))
        assert(setBackgroundImage("l", png))
        local iw, ih = getImageSize(png)
        local w, h = getLabelSizeHint("l")
        assert(w == iw and h == ih, w .. "x" .. h)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_blank_svg_label_hints_the_svg_size() {
    let (lua, _p) = setup();
    let dir = tempfile::tempdir().unwrap();
    let svg = dir.path().join("a.svg");
    std::fs::write(&svg, "<svg xmlns='http://www.w3.org/2000/svg' width='30' height='12'/>").unwrap();
    lua.globals().set("svg", svg.to_str().unwrap()).unwrap();
    lua.load(
        r#"
        assert(createLabel("l", 0, 0, 40, 20, true))
        assert(setBackgroundImage("l", svg))
        local w, h = getLabelSizeHint("l")
        assert(w == 30 and h == 12, w .. "x" .. h)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn an_svg_label_with_text_hints_the_text_size() {
    let (lua, _p) = setup();
    let dir = tempfile::tempdir().unwrap();
    let svg = dir.path().join("a.svg");
    std::fs::write(&svg, "<svg xmlns='http://www.w3.org/2000/svg' width='30' height='12'/>").unwrap();
    lua.globals().set("svg", svg.to_str().unwrap()).unwrap();
    lua.load(
        r#"
        assert(createLabel("plain", 0, 0, 40, 20, true))
        assert(echo("plain", "some longer words"))
        local tw, th = getLabelSizeHint("plain")
        assert(createLabel("l", 0, 0, 40, 20, true))
        assert(setBackgroundImage("l", svg))
        assert(echo("l", "some longer words"))
        local w, h = getLabelSizeHint("l")
        assert(w == tw and h == th, w .. "x" .. h)
        assert(w ~= 30)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn get_image_size_reads_a_package_resource() {
    let (lua, _p) = setup();
    let png: &[u8] = include_bytes!("../../../docs/console.png");
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("a.png");
    std::fs::write(&local, png).unwrap();
    lua.globals().set("path", local.to_str().unwrap()).unwrap();
    let files = lua.create_table().unwrap();
    files.raw_set("/pkg/a.png", lua.create_string(png).unwrap()).unwrap();
    lua.set_named_registry_value(mud_lua::profile::PACKAGE_RESOURCES, &files)
        .unwrap();
    lua.load(
        r#"
        local w, h = getImageSize(path)
        local pw, ph = getImageSize("/pkg/a.png")
        assert(pw == w and ph == h, tostring(pw) .. "x" .. tostring(ph))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn get_image_size_reads_a_lazy_package_resource() {
    let (lua, _p) = setup();
    let files = lua.create_table().unwrap();
    let read = lua
        .create_function(|lua, ()| {
            lua.create_string("<svg xmlns='http://www.w3.org/2000/svg' width='30' height='12'/>")
        })
        .unwrap();
    files.raw_set("/pkg/a.svg", read).unwrap();
    lua.set_named_registry_value(mud_lua::profile::PACKAGE_RESOURCES, &files)
        .unwrap();
    lua.load(
        r#"
        local w, h = getImageSize("/pkg/a.svg")
        assert(w == 30 and h == 12, tostring(w))
    "#,
    )
    .exec()
    .unwrap();
}

// geometry bounds: values from Mudlet's WindowGeometry_spec.lua

#[test]
fn a_new_label_is_bounded_at_the_int_edge() {
    let (lua, p) = setup();
    lua.load(r#"assert(createLabel("l", 2147483647, -2147483648, 2147483647, 40, true))"#)
        .exec()
        .unwrap();
    let w = p.windows.borrow();
    let item = &w.widgets.items["l"];
    assert_eq!(item.position, (536870912, -536870912));
    assert_eq!(item.size, (536870912, 40));
}

#[test]
fn a_new_mini_console_is_bounded_at_the_int_edge() {
    let (lua, p) = setup();
    lua.load(r#"assert(createMiniConsole("main", "m", 2147483647, 2147483647, 200, 100))"#)
        .exec()
        .unwrap();
    assert_eq!(p.windows.borrow().widgets.items["m"].position, (536870912, 536870912));
}

#[test]
fn move_window_bounds_huge_positions() {
    let (lua, p) = setup();
    lua.load(
        r#"
        assert(createLabel("l", 10, 20, 30, 40, true))
        assert(moveWindow("l", 1e300, -1e300))
    "#,
    )
    .exec()
    .unwrap();
    assert_eq!(p.windows.borrow().widgets.items["l"].position, (536870912, -536870912));
}

#[test]
fn resize_window_bounds_huge_sizes() {
    let (lua, p) = setup();
    lua.load(
        r#"
        assert(createScrollBox("main", "box", 0, 0, 200, 100))
        assert(resizeWindow("box", 1e300, -1e300))
    "#,
    )
    .exec()
    .unwrap();
    assert_eq!(p.windows.borrow().widgets.items["box"].size, (536870912, -536870912));
}

#[test]
fn set_window_bounds_huge_positions() {
    let (lua, p) = setup();
    lua.load(
        r#"
        assert(createLabel("l", 10, 20, 30, 40, true))
        assert(setWindow("main", "l", 2147483647, 0, true))
    "#,
    )
    .exec()
    .unwrap();
    assert_eq!(p.windows.borrow().widgets.items["l"].position, (536870912, 0));
}

#[test]
fn infinite_and_nan_geometry_is_bounded() {
    let (lua, p) = setup();
    lua.load(
        r#"
        assert(createLabel("l", 10, 20, 30, 40, true))
        assert(resizeWindow("l", math.huge, 0/0))
        assert(moveWindow("l", -math.huge, 0/0))
    "#,
    )
    .exec()
    .unwrap();
    let w = p.windows.borrow();
    let item = &w.widgets.items["l"];
    assert_eq!(item.size.0, 536870912);
    assert_eq!(item.position.0, -536870912);
}

// label minimum size

#[test]
fn a_label_sheet_minimum_grows_the_label() {
    let (lua, p) = setup();
    lua.load(
        r#"
        assert(createLabel("l", 0, 0, 40, 20, true))
        assert(setLabelStyleSheet("l", "min-width: 300px; min-height: 90px;"))
    "#,
    )
    .exec()
    .unwrap();
    assert_eq!(p.windows.borrow().widgets.items["l"].size, (300, 90));
}

#[test]
fn resize_window_keeps_a_label_at_its_sheet_minimum() {
    let (lua, p) = setup();
    lua.load(
        r#"
        assert(createLabel("l", 0, 0, 40, 20, true))
        assert(setLabelStyleSheet("l", "min-width: 300px; min-height: 90px;"))
        assert(resizeWindow("l", 10, 10))
    "#,
    )
    .exec()
    .unwrap();
    assert_eq!(p.windows.borrow().widgets.items["l"].size, (300, 90));
}

#[test]
fn a_text_size_hint_is_not_below_the_sheet_minimum() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        assert(createLabel("l", 0, 0, 40, 20, true))
        assert(echo("l", "x"))
        assert(setLabelStyleSheet("l", "QLabel { min-width: 311px; min-height: 87px; }"))
        local w, h = getLabelSizeHint("l")
        assert(w == 311 and h == 87, w .. "x" .. h)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_pixmap_size_hint_is_not_below_the_sheet_minimum() {
    let (lua, _p) = setup();
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("a.png");
    std::fs::write(&png, include_bytes!("../../../docs/console.png")).unwrap();
    lua.globals().set("png", png.to_str().unwrap()).unwrap();
    lua.load(
        r#"
        assert(createLabel("l", 0, 0, 40, 20, true))
        assert(setBackgroundImage("l", png))
        assert(setLabelStyleSheet("l", "min-width: 100000px; min-height: 90000px;"))
        local w, h = getLabelSizeHint("l")
        assert(w == 100000 and h == 90000, w .. "x" .. h)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn an_svg_size_hint_ignores_the_sheet_minimum() {
    let (lua, _p) = setup();
    let dir = tempfile::tempdir().unwrap();
    let svg = dir.path().join("a.svg");
    std::fs::write(&svg, "<svg xmlns='http://www.w3.org/2000/svg' width='30' height='12'/>").unwrap();
    lua.globals().set("svg", svg.to_str().unwrap()).unwrap();
    lua.load(
        r#"
        assert(createLabel("l", 0, 0, 40, 20, true))
        assert(setBackgroundImage("l", svg))
        assert(setLabelStyleSheet("l", "min-width: 300px; min-height: 90px;"))
        local w, h = getLabelSizeHint("l")
        assert(w == 30 and h == 12, w .. "x" .. h)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_movie_size_hint_is_not_below_the_sheet_minimum() {
    let (lua, _p) = setup();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.gif");
    {
        let file = std::fs::File::create(&path).unwrap();
        let mut encoder = gif::Encoder::new(file, 1, 1, &[0, 0, 0, 255, 255, 255]).unwrap();
        encoder
            .write_frame(&gif::Frame {
                width: 1,
                height: 1,
                buffer: vec![0u8].into(),
                ..Default::default()
            })
            .unwrap();
    }
    lua.globals().set("path", path.to_str().unwrap()).unwrap();
    lua.load(
        r#"
        assert(createLabel("l", 0, 0, 8, 8, true))
        assert(setMovie("l", path))
        assert(setLabelStyleSheet("l", "min-width: 50px; min-height: 40px;"))
        local w, h = getLabelSizeHint("l")
        assert(w == 50 and h == 40, w .. "x" .. h)
    "#,
    )
    .exec()
    .unwrap();
}

// openUserWindow

#[test]
fn a_user_window_deleted_by_its_font_event_says_so() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        registerAnonymousEventHandler("sysFontChangeEvent", function(_, name)
            deleteMiniConsole(name)
        end)
        local ok, why = openUserWindow("gone", false)
        assert(ok == nil, tostring(ok))
        assert(why == "userwindow 'gone' was deleted while it was being opened", tostring(why))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_user_window_deleted_by_its_resize_event_says_so() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        registerAnonymousEventHandler("sysUserWindowResizeEvent", function(_, _, _, name)
            deleteMiniConsole(name)
        end)
        local ok, why = openUserWindow("gone", false)
        assert(ok == nil, tostring(ok))
        assert(why == "userwindow 'gone' was deleted while it was being opened", tostring(why))
    "#,
    )
    .exec()
    .unwrap();
}

// user window sheet fonts

#[test]
fn a_user_window_sheet_sets_the_font_size() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        assert(openUserWindow("dock", false, false))
        assert(setUserWindowStyleSheet("dock", "font-size: 17pt;"))
        assert(getFontSize("dock") == 17, getFontSize("dock"))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_user_window_sheet_sets_the_font_family() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        assert(openUserWindow("dock", false, false))
        assert(setUserWindowStyleSheet("dock", "font-family: serif;"))
        assert(getFont("dock") == "serif", getFont("dock"))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_user_window_sheet_takes_the_font_shorthand() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        assert(openUserWindow("dock", false, false))
        assert(setUserWindowStyleSheet("dock", "font: bold 15pt serif;"))
        assert(getFontSize("dock") == 15, getFontSize("dock"))
        assert(getFont("dock") == "serif", getFont("dock"))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn dropping_the_sheet_brings_back_the_first_font() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        assert(openUserWindow("dock", false, false))
        local family, size = getFont("dock"), getFontSize("dock")
        assert(setUserWindowStyleSheet("dock", "font: 17pt serif;"))
        assert(setUserWindowStyleSheet("dock", "font: 21pt sans-serif;"))
        assert(getFontSize("dock") == 21)
        assert(setUserWindowStyleSheet("dock", ""))
        assert(getFont("dock") == family, getFont("dock"))
        assert(getFontSize("dock") == size, getFontSize("dock"))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_size_set_under_a_sheet_shows_once_the_sheet_goes() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        assert(openUserWindow("dock", false, false))
        assert(setUserWindowStyleSheet("dock", "TTextEdit { font-size: 17pt; }"))
        assert(setFontSize("dock", 12))
        assert(setUserWindowStyleSheet("dock", ""))
        assert(getFontSize("dock") == 12, getFontSize("dock"))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_family_set_under_a_sheet_shows_once_the_sheet_goes() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        assert(openUserWindow("dock", false, false))
        assert(setUserWindowStyleSheet("dock", "TTextEdit { font-family: monospace; }"))
        assert(setFont("dock", "serif"))
        assert(setUserWindowStyleSheet("dock", ""))
        assert(getFont("dock") == "serif", getFont("dock"))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_new_user_window_takes_the_profile_sheet_font() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        assert(setProfileStyleSheet("TTextEdit { font-size: 21pt; }"))
        assert(openUserWindow("dock", false, false))
        assert(getFontSize("dock") == 21, getFontSize("dock"))
    "#,
    )
    .exec()
    .unwrap();
}

// The next two follow AProfileStyleSheetReach_spec.lua.

#[test]
fn a_sheet_font_stays_over_one_a_script_sets() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        assert(openUserWindow("dock", false, false))
        assert(setUserWindowStyleSheet("dock", "font-size: 17pt;"))
        assert(setFontSize("dock", 11))
        assert(getFontSize("dock") == 17, getFontSize("dock"))
        assert(setUserWindowStyleSheet("dock", "font-family: monospace;"))
        local styled = getFont("dock")
        assert(setFont("dock", "serif"))
        assert(getFont("dock") == styled, getFont("dock"))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_new_profile_sheet_reaches_an_open_user_windows_font() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        assert(openUserWindow("dock", false, false))
        assert(setProfileStyleSheet("TTextEdit { font-size: 21pt; }"))
        assert(getFontSize("dock") == 21, getFontSize("dock"))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_packaged_svg_keeps_the_labels_text() {
    let (lua, p) = setup();
    let files = lua.create_table().unwrap();
    let read = lua
        .create_function(|lua, ()| {
            lua.create_string("<svg xmlns='http://www.w3.org/2000/svg' width='30' height='12'/>")
        })
        .unwrap();
    files.raw_set("/pkg/a.svg", read).unwrap();
    lua.set_named_registry_value(mud_lua::profile::PACKAGE_RESOURCES, &files)
        .unwrap();
    lua.load(
        r#"
        assert(createLabel("l", 0, 0, 40, 20, true))
        assert(echo("l", "hi"))
        assert(setBackgroundImage("l", "/pkg/a.svg"))
    "#,
    )
    .exec()
    .unwrap();
    let w = p.windows.borrow();
    assert_eq!(w.widgets.items["l"].text, "hi");
}

#[test]
fn markup_without_text_leaves_the_svg_size_hint() {
    let (lua, _p) = setup();
    let dir = tempfile::tempdir().unwrap();
    let svg = dir.path().join("a.svg");
    std::fs::write(&svg, "<svg xmlns='http://www.w3.org/2000/svg' width='30' height='12'/>").unwrap();
    lua.globals().set("svg", svg.to_str().unwrap()).unwrap();
    lua.load(
        r#"
        assert(createLabel("l", 0, 0, 40, 20, true))
        assert(setBackgroundImage("l", svg))
        assert(echo("l", "<b>&nbsp;</b><br>"))
        local w, h = getLabelSizeHint("l")
        assert(w == 30 and h == 12, w .. "x" .. h)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_pane_handler_that_changes_its_dock_leaves_no_stale_resize_event() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        local events, act = {}, nil
        registerAnonymousEventHandler("sysUserWindowResizeEvent", function(_, w, h, name)
            events[#events + 1] = name .. " " .. w .. "x" .. h
        end)
        registerAnonymousEventHandler("sysConsoleSizeChanged", function()
            local now = act
            act = nil
            if now then now() end
        end)
        assert(openUserWindow("panel", false))
        events = {}
        act = function() assert(resizeWindow("panel", 333, 222)) end
        assert(resizeWindow("panel", 500, 300))
        assert(act == nil, "the pane was not reported")
        assert(table.concat(events, ",") == "panel 333x222", table.concat(events, ","))
        events = {}
        act = function() assert(deleteMiniConsole("panel")) end
        assert(resizeWindow("panel", 500, 300))
        assert(act == nil and windowType("panel") == nil)
        assert(#events == 0, table.concat(events, ","))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn elements_named_main_live_beside_the_main_console() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        local resized = 0
        registerAnonymousEventHandler("sysConsoleSizeChanged", function(_, name)
            if name == "main" then resized = resized + 1 end
        end)
        local size = getFontSize("main") + 2

        assert(createMiniConsole("main", 0, 0, 100, 100))
        assert(resized == 0)
        assert(windowType("main") == "main")
        assert(setFontSize("main", size) and getFontSize("main") == size)
        assert(setBackgroundColor("main", 1, 2, 3))
        local r, g, b = getBackgroundColor("main")
        assert(r == 1 and g == 2 and b == 3)
        assert(moveWindow("main", 5, 6) and resizeWindow("main", 20, 30))
        assert(hideWindow("main") and windowVisible("main"))
        local x, y, width, height = getWindowGeometry("main")
        assert(x == 0 and y == 0 and width == 601 and height == 400)
        assert(deleteMiniConsole("main"))
        assert(not deleteMiniConsole("main"))
        assert(getFontSize("main") == size)

        assert(createMiniConsole("main", "main", 0, 0, 100, 100))
        assert(closeUserWindow("main"))
        assert(deleteMiniConsole("main"))

        assert(createScrollBox("main", "main", 0, 0, 100, 100))
        assert(createLabel("child", 0, 0, 10, 10, 1))
        assert(setWindow("main", "main"))
        assert(deleteScrollBox("main"))
        assert(windowType("child") == "label")

        assert(createLabel("main", 0, 0, 50, 20, 1))
        assert(not createMiniConsole("main", 0, 0, 100, 100))
        assert(setFontSize("main", size + 1) and getFontSize("main") == size + 1)
        assert(deleteLabel("main"))
        assert(getFontSize("main") == size + 1)

        assert(openUserWindow("main", false))
        assert(setUserWindowTitle("main", "a title"))
        assert(deleteMiniConsole("main"))

        assert(not createCommandLine("main", 0, 0, 10, 10))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_sheet_selector_reaches_only_the_label_it_names() {
    let (lua, _p) = setup();
    lua.load(
        r##"
        assert(createLabel("l", 0, 0, 40, 20, true))
        assert(echo("l", "x"))
        local own = "#label_" .. getProfileName() .. "_l"
        local function width(sheet)
            assert(setLabelStyleSheet("l", sheet))
            return (getLabelSizeHint("l"))
        end
        local function want(n, sheet) local got = width(sheet) assert(got == n, sheet .. " -> " .. got) end
        want(311, "QLabel" .. own .. " { min-width: 311px; }")
        want(311, "TLabel { min-width: 311px; }")
        want(311, "QLabel { min-width: 311px; } QLabel#other { min-width: 400px; }")
        -- The more specific rule wins wherever it stands.
        want(311, own .. " { min-width: 311px; } QLabel { min-width: 400px; }")
        want(400, "QLabel { min-width: 311px; } QLabel { min-width: 400px; }")
        want(400, "QWidget QLabel { min-width: 400px; } QLabel { min-width: 311px; }")
        -- The minimum is asked for the enabled state.
        want(400, "QLabel { min-width: 311px; } QLabel:enabled { min-width: 400px; }")
        want(400, "QLabel { min-width: 311px; } QLabel:!hover { min-width: 400px; }")
        want(311, "QLabel { min-width: 311px; } QLabel:hover { min-width: 400px; }")
        want(311, "QLabel { min-width: 311px; } QLabel:!enabled { min-width: 400px; }")
        want(311, "QLabel { min-width: 311px !important; }")
        want(400, "QLabel { min-width: 311px ! important; min-width: 400px; }")
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_later_font_declaration_wins_in_either_form() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        assert(openUserWindow("dock", false, false))
        local function font(sheet)
            assert(setUserWindowStyleSheet("dock", sheet))
            return getFont("dock") .. " " .. getFontSize("dock")
        end
        local function want(f, sheet) local got = font(sheet) assert(got == f, sheet .. " -> " .. got) end
        want("serif 15", "font-size: 30pt; font-family: monospace; font: 15pt serif;")
        want("monospace 30", "font: 15pt serif; font-size: 30pt; font-family: monospace;")
        want("serif 15", "font: 15pt serif !important;")
        want("serif 15", "TTextEdit:enabled { font: 15pt serif; }")
        want("serif 15", "TTextEdit { font: 15pt serif; } TTextEdit#other { font: 30pt monospace; }")
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_label_font_size_follows_the_sheet_cascade() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        createLabel("l", 0, 0, 80, 20, true)
        assert(setFontSize("l", 13))
        local function size(sheet)
            assert(setLabelStyleSheet("l", sheet))
            return getFontSize("l")
        end
        for sheet, want in pairs({
            ["QLabel#other { font-size: 30pt; }"] = 13,
            ["QLabel:hover { font-size: 30pt; }"] = 13,
            [".QLabel { font-size: 30pt; }"] = 13,
            [".TLabel { font-size: 30pt; }"] = 30,
            ["QLabel { font-size: 30pt; }"] = 30,
            ["TLabel:enabled { font-size: 22pt; } QLabel { font-size: 30pt; }"] = 22,
            ["font: bold 21pt serif;"] = 21,
        }) do
            local got = size(sheet)
            assert(got == want, sheet .. " gave " .. got)
        end
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn the_main_font_leaves_a_user_window_named_main_alone() {
    let (lua, profile) = setup();
    let font = || {
        let windows = profile.windows.borrow();
        let dock = &windows.consoles["main"];
        (dock.font_family.clone(), dock.font_size)
    };
    lua.load(r#"assert(openUserWindow("main", false, false))"#)
        .exec()
        .unwrap();
    let before = font();
    lua.load(
        r#"
        assert(setUserWindowStyleSheet("main", "font: 17pt serif;"))
        local seen = {}
        registerAnonymousEventHandler("sysFontChangeEvent", function(_, name, family, size)
            seen[#seen + 1] = table.concat({name, family, size}, "|")
        end)
        assert(setFont("main", "Ubuntu Mono") and setFontSize("main", 31))
        assert(getFont("main") == "Ubuntu Mono" and getFontSize("main") == 31)
        assert(#seen == 2 and seen[1]:find("^main|Ubuntu Mono|") and seen[2] == "main|Ubuntu Mono|31",
            table.concat(seen, " "))
    "#,
    )
    .exec()
    .unwrap();
    assert_eq!(font(), ("serif".to_owned(), 17));
    lua.load(r#"assert(setUserWindowStyleSheet("main", ""))"#)
        .exec()
        .unwrap();
    assert_eq!(font(), before);
}

// AProfileStyleSheetReach_spec.lua: a mini console's text takes its window's sheet.
#[test]
fn mini_consoles_take_their_window_sheet_font() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        openUserWindow("dock", false)
        createMiniConsole("mini", 0, 0, 200, 100)
        createMiniConsole("dock", "inside", 0, 0, 200, 100)
        setMiniConsoleFontSize("mini", 8)
        setMiniConsoleFontSize("inside", 8)
        setProfileStyleSheet("TTextEdit { font-size: 21pt; }")
        assert(getFontSize("mini") == 21 and getFontSize("inside") == 21)
        setMiniConsoleFontSize("mini", 11)
        assert(getFontSize("mini") == 21)
        setProfileStyleSheet("")
        assert(getFontSize("mini") == 11 and getFontSize("inside") == 8)
        setUserWindowStyleSheet("dock", "font-size: 17pt;")
        assert(getFontSize("mini") == 11 and getFontSize("inside") == 17)
        createMiniConsole("dock", "later", 0, 0, 200, 100)
        assert(getFontSize("later") == 17)
        setWindow("dock", "mini")
        assert(getFontSize("mini") == 17)
        setWindow("main", "mini")
        assert(getFontSize("mini") == 11)
        createScrollBox("box", 0, 0, 200, 100)
        createMiniConsole("box", "boxed", 0, 0, 100, 50)
        setMiniConsoleFontSize("boxed", 9)
        assert(getFontSize("boxed") == 9)
        assert(not createScrollBox("dock", "box", 0, 0, 200, 100))
        assert(getFontSize("boxed") == 9)
        assert(setWindow("dock", "box"))
        assert(getFontSize("boxed") == 17)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_split_pane_of_the_largest_height_still_has_rows() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        createMiniConsole("mini", 0, 0, 200, 100)
        for i = 1, 10 do echo("mini", "line " .. i .. "\n") end
        resizeWindow("mini", 100, 2^40)
        scrollTo("mini", 2)
        assert(getRowCount("mini") > 2^20, getRowCount("mini"))
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_buffer_may_take_either_of_the_main_console_names() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        assert(createBuffer("main") and createBuffer(""))
        assert(not createBuffer("main") and not createBuffer(""))
        assert(windowType("main") == "main")
    "#,
    )
    .exec()
    .unwrap();
}

// TConsole::raiseFontChangeEvent and TMainConsole::createMiniConsole.
#[test]
fn consoles_tell_scripts_of_a_new_font() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        local seen = {}
        registerAnonymousEventHandler("sysFontChangeEvent", function(_, name, family, size)
            seen[#seen + 1] = {name = name, family = family, size = size}
        end)
        assert(createMiniConsole("mini", 0, 0, 200, 100) == true)
        assert(#seen == 1 and seen[1].name == "mini" and seen[1].size == 12)
        assert(seen[1].family == getFont("mini") and getFontSize("mini") == 12)
        createMiniConsole("mini", 0, 0, 200, 100)
        assert(#seen == 1, "moving a mini console is no event")

        assert(setFontSize("mini", 9) and #seen == 2 and seen[2].size == 9)
        assert(setFontSize("mini", 9) and setMiniConsoleFontSize("mini", 9))
        assert(setFont("mini", getFont("mini")) and #seen == 2, "an unchanged font is no event")
        assert(setMiniConsoleFontSize("mini", 10) and #seen == 3 and seen[3].size == 10)
        local other
        for name in pairs(getAvailableFonts()) do
            if name ~= getFont("mini") then other = name break end
        end
        assert(setFont("mini", other) and #seen == 4 and seen[4].family == other)

        assert(createBuffer("buf") and setFontSize("buf", 9))
        setFontSize("nowhere", 9)
        assert(#seen == 4, "no event for a buffer or a missing window")
        assert(setFontSize("main", getFontSize("main") + 1))
        assert(#seen == 5 and seen[5].name == "main")

        setProfileStyleSheet("TTextEdit { font-size: 21pt; }")
        assert(#seen == 5, "a sheet raises nothing")
        assert(setFontSize("mini", 11) and #seen == 6 and seen[6].size == 11 and getFontSize("mini") == 21)
        assert(setFontSize("mini", 11) and #seen == 6)
    "#,
    )
    .exec()
    .unwrap();
}

// Mudlet keeps a deleted user window's children, and its sheet over them,
// until they are destroyed.
#[test]
fn a_deleted_user_windows_mini_consoles_keep_its_sheet_font() {
    let (lua, p) = setup();
    lua.load(
        r#"
        openUserWindow("dock", false)
        createMiniConsole("dock", "inside", 0, 0, 200, 100)
        createScrollBox("dock", "box", 0, 0, 200, 100)
        createMiniConsole("box", "boxed", 0, 0, 100, 50)
        setUserWindowStyleSheet("dock", "font-size: 17pt;")
        assert(deleteMiniConsole("dock"))
        setProfileStyleSheet("TTextEdit { font-size: 21pt; }")
        setMiniConsoleFontSize("boxed", 9)
        assert(getFontSize("inside") == 17 and getFontSize("boxed") == 17)
        setWindow("main", "inside")
        assert(getFontSize("inside") == 21)
    "#,
    )
    .exec()
    .unwrap();
    p.windows.borrow_mut().destroy_doomed();
    lua.load(r#"assert(windowType("boxed") == nil and getFontSize("inside") == 21)"#)
        .exec()
        .unwrap();
}

#[test]
fn only_new_mini_consoles_start_at_twelve_points() {
    let (lua, _profile) = setup();
    lua.load(
        r#"
        local main = getFontSize()
        openUserWindow("dock")
        createBuffer("buffer")
        local buffer = getFontSize("buffer")
        createMiniConsole("mini", 0, 0, 300, 200)
        createMiniConsole("dock", "inside", 0, 0, 300, 200)
        assert(getFontSize("mini") == 12 and getFontSize("inside") == 12, getFontSize("mini"))
        setFontSize("mini", 9)
        createMiniConsole("mini", 0, 0, 310, 200)
        assert(getFontSize("mini") == 9)
        setWindow("dock", "mini", 5, 5, true)
        assert(getFontSize("mini") == 9)
        deleteMiniConsole("mini")
        createMiniConsole("mini", 0, 0, 300, 200)
        assert(getFontSize("mini") == 12)
        assert(getFontSize() == main and getFontSize("buffer") == buffer and getFontSize("dock") == 10)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn creation_event_precedes_the_pane_overlay_and_can_replace_the_mini() {
    let (lua, _profile) = setup();
    lua.load(
        r#"
        setProfileStyleSheet("TTextEdit {font-size: 21pt;}")
        local observed, calls = {}, 0
        registerAnonymousEventHandler("sysFontChangeEvent", function(_, name, family, size)
            if name == "held" or name == "gone" then
                calls = calls + 1
                observed[calls] = {name, size, getFontSize(name)}
                if name == "gone" then
                    deleteMiniConsole("gone")
                    createLabel("gone", 0, 0, 100, 20, 1)
                end
            end
        end)
        createMiniConsole("held", 0, 0, 200, 100)
        assert(calls == 1 and observed[1][2] == 12 and observed[1][3] == 12)
        assert(getFontSize("held") == 21)
        setMiniConsoleFontSize("held", 11)
        assert(calls == 2 and observed[2][2] == 11 and observed[2][3] == 21)
        createMiniConsole("gone", 0, 0, 200, 100)
        assert(calls == 3 and windowType("gone") == "label")
    "#,
    )
    .exec()
    .unwrap();
}

// AProfileStyleSheetReach_spec.lua 49–102.
#[test]
fn labels_take_the_profile_sheet_on_creation_and_on_each_application() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        local function hint(name) return table.concat({getLabelSizeHint(name)}, "x") end
        assert(openUserWindow("dock", false, false))
        local function make(where, name)
            assert(createLabel(where, name, 0, 0, 100, 20, 1))
            echo(name, "label text")
        end
        make("main", "own")
        make("main", "plain")
        make("dock", "inside")
        assert(setLabelStyleSheet("own", "QLabel { font-size: 23pt; }"))
        local big = hint("own")
        assert(setProfileStyleSheet("QLabel { font-size: 23pt; }"))
        assert(hint("plain") == big and hint("inside") == big)
        make("main", "late")
        make("dock", "alsoLate")
        assert(hint("late") == big and hint("alsoLate") == big)
        assert(setLabelStyleSheet("own", "font-size: 7pt;"))
        local small = hint("own")
        assert(small ~= big)
        assert(setProfileStyleSheet("QPushButton { font-size: 5pt; } TLabel, QLabel:enabled { font-size: 23pt; }"))
        assert(hint("own") == small and hint("plain") == big and hint("inside") == big)
        assert(setProfileStyleSheet("QLabel { min-width: 311px; min-height: 87px; }"))
        assert(hint("plain") == "311x87" and hint("inside") == "311x87")
        local sheet = 'QLabel { qproperty-text: "from the profile"; }'
        assert(setProfileStyleSheet(sheet))
        for _, name in ipairs({"own", "plain", "inside"}) do
            assert(getLabelText(name) == "from the profile")
        end
        echo("plain", "changed")
        assert(setProfileStyleSheet(sheet))
        assert(getLabelText("plain") == "from the profile")
        echo("plain", "echoed since")
        assert(setProfileStyleSheet(""))
        assert(getLabelText("plain") == "echoed since")
        assert(getLabelText("inside") == "from the profile" and hint("inside") ~= big)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn label_sheets_override_inherited_properties_individually() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        assert(openUserWindow("dock", false, false))
        local sheet = [[QLabel { font: 23pt serif; min-width: 311px; min-height: 87px; qproperty-text: "dock"; }]]
        assert(setUserWindowStyleSheet("dock", sheet))
        assert(createLabel("dock", "lab", 0, 0, 10, 10, 1))
        assert(getLabelText("lab") == "dock" and getFontSize("lab") == 23)
        assert(getFont("lab") == "serif")
        local own = [[font-size: 7pt; min-width: 0px; qproperty-text: "local";]]
        assert(setLabelStyleSheet("lab", own))
        assert(getLabelStyleSheet("lab") == own)
        assert(getLabelText("lab") == "local" and getFontSize("lab") == 7 and getFont("lab") == "serif")
        assert(resizeWindow("lab", 12, 12))
        local _, _, w, h = getWindowGeometry("lab")
        assert(w == 12 and h == 87)
        local hintW, hintH = getLabelSizeHint("lab")
        assert(hintW < 311 and hintH == 87)
        assert(setFontSize("lab", 15) and setFont("lab", "monospace"))
        assert(setLabelStyleSheet("lab", "font-family: sans-serif; min-height: 11px;"))
        assert(getFont("lab") == "sans-serif" and getFontSize("lab") == 23)
        assert(getLabelText("lab") == "dock")
        assert(resizeWindow("lab", 12, 12))
        _, _, w, h = getWindowGeometry("lab")
        assert(w == 311 and h == 12)
        assert(setLabelStyleSheet("lab", ""))
        assert(setUserWindowStyleSheet("dock", ""))
        assert(getFont("lab") == "monospace" and getFontSize("lab") == 15)
        assert(getLabelText("lab") == "dock")
        assert(resizeWindow("lab", 12, 12))
        _, _, w, h = getWindowGeometry("lab")
        assert(w == 12 and h == 12)
    "#,
    )
    .exec()
    .unwrap();
}

// AProfileStyleSheetReach_spec.lua 145–178.
#[test]
fn moving_a_label_or_its_scroll_box_reapplies_only_the_affected_sheets() {
    let (lua, _p) = setup();
    lua.load(
        r#"
        local function hint(name) return table.concat({getLabelSizeHint(name)}, "x") end
        assert(openUserWindow("dock", false, false))
        assert(createLabel("own", 0, 0, 100, 20, 1))
        assert(createLabel("plain", 0, 0, 100, 20, 1))
        assert(createLabel("dock", "inside", 0, 0, 100, 20, 1))
        local sheet = [[QLabel { font-size: 23pt; qproperty-text: "from the window"; } TTextEdit { font-size: 20pt; }]]
        assert(setLabelStyleSheet("own", sheet))
        local big = hint("own")
        echo("own", "keep me")
        echo("plain", "from the window")
        local plain = hint("plain")
        assert(setUserWindowStyleSheet("dock", sheet))
        assert(hint("inside") == big and hint("plain") == plain and plain ~= big)
        assert(getLabelText("own") == "keep me")
        echo("inside", "unchanged")
        echo("plain", "old")
        assert(setWindow("dock", "plain", 0, 0, true))
        assert(hint("plain") == big and getLabelText("plain") == "from the window")
        assert(setWindow("main", "plain", 0, 0, true))
        assert(hint("plain") == plain)
        createScrollBox("main", "box", 0, 60, 300, 200)
        createScrollBox("box", "inner", 0, 0, 200, 100)
        assert(createLabel("inner", "label", 0, 0, 100, 20, 1))
        createMiniConsole("box", "mini", 0, 30, 200, 100)
        setMiniConsoleFontSize("mini", 8)
        assert(setWindow("dock", "box", 0, 0, true))
        assert(hint("label") == big and getLabelText("label") == "from the window")
        assert(getFontSize("mini") == 20)
        assert(setWindow("main", "box", 0, 60, true))
        assert(hint("label") == plain and getFontSize("mini") == 8)
        assert(not createScrollBox("dock", "box", 0, 60, 300, 200))
        assert(hint("label")==plain)
        assert(setWindow("dock","box",0,60,true))
        assert(hint("label") == big)
        assert(getLabelText("inside") == "unchanged" and getLabelText("own") == "keep me")
        assert(setUserWindowStyleSheet("dock", sheet))
        assert(getLabelText("inside") == "from the window")
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_retired_docks_labels_keep_its_sheet_until_moved_or_destroyed() {
    let (lua, p) = setup();
    lua.load(
        r#"
        assert(openUserWindow("dock", false, false))
        createScrollBox("dock", "box", 0, 0, 200, 100)
        assert(createLabel("box", "kept", 0, 0, 100, 20, 1))
        assert(createLabel("box", "moved", 0, 0, 100, 20, 1))
        assert(setUserWindowStyleSheet("dock", 'QLabel { font-size: 17pt; qproperty-text: "old"; }'))
        echo("kept", "changed")
        assert(deleteMiniConsole("dock"))
        assert(openUserWindow("dock", false, false))
        assert(setProfileStyleSheet('QLabel { font-size: 21pt; qproperty-text: "new"; }'))
        assert(getLabelText("kept") == "changed" and getFontSize("kept") == 17)
        assert(setWindow("dock", "moved"))
        assert(getLabelText("moved") == "new" and getFontSize("moved") == 21)
    "#,
    )
    .exec()
    .unwrap();
    p.windows.borrow_mut().destroy_doomed();
    lua.load(r#"assert(windowType("kept") == nil and getFontSize("moved") == 21)"#)
        .exec()
        .unwrap();
}

#[test]
fn moved_box_keeps_script_text_without_window_styles() {
    let (lua, _profile) = setup();
    lua.load(
        r##"
        createScrollBox("main","a",0,0,200,200)
        createLabel("a","l",0,0,100,20,1)
        setLabelStyleSheet("l", [[qproperty-text: "x";]])
        echo("l","keep")
        createScrollBox("main","b",0,0,200,200)
        setWindow("b","a")
        assert(getLabelText("l")=="keep")
        setWindow("main","l")
        assert(getLabelText("l")=="x")
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn duplicate_scroll_box_moves_geometry_without_changing_its_parent() {
    let (lua, _profile) = setup();
    lua.load(
        r##"
        openUserWindow("dock",false,false)
        createScrollBox("main","box",0,0,100,100)
        createLabel("box","l",0,0,100,20,1)
        setUserWindowStyleSheet("dock",[[QLabel { qproperty-text: "wrong"; }]])
        echo("l","keep")
        assert(not createScrollBox("dock","box",2,3,80,80))
        assert(getLabelText("l")=="keep")
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn leading_imports_and_charset_leave_the_first_selector_intact() {
    let (lua, _profile) = setup();
    lua.load(
        r##"
        createLabel("l",0,0,100,20,1)
        for _,sheet in ipairs({
            [[@import "x"; QLabel {font-size: 17pt;}]],
            [[@charset "UTF-8"; QLabel {font-size: 17pt;}]],
            [[@charset "UTF-8"; @import "a;b" screen, print; @import url("b"); QLabel {font-size: 17pt;}]],
        }) do
            setProfileStyleSheet("QLabel {font-size: 11pt;}")
            setProfileStyleSheet(sheet)
            assert(getFontSize("l")==17)
        end
        setProfileStyleSheet([[QLabel {font-size: 19pt;} @import "x"; QLabel {font-size: 21pt;}]])
        assert(getFontSize("l")==19)
        setProfileStyleSheet([[QLabel {font-size: 19pt;} @media screen {QLabel {font-size: 21pt;}}]])
        assert(getFontSize("l")==19)
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn complete_at_rules_are_skipped_before_the_next_selector() {
    let (lua, _profile) = setup();
    lua.load(
        r##"
        createLabel("l",0,0,100,20,1)
        setProfileStyleSheet([[@media screen { QLabel { font-size: 9pt; } } QLabel { font-size: 23pt; }]])
        assert(getFontSize("l")==23)
        setProfileStyleSheet([[QLabel { font-size: 17pt; } @media screen { QLabel { font-size: 9pt; } ]])
        assert(getFontSize("l")==17)
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn comments_separate_descendant_selectors() {
    let (lua, _profile) = setup();
    lua.load(
        r##"
        createLabel("l",0,0,100,20,1)
        setProfileStyleSheet([[QWidget/**/QLabel {font-size: 23pt;} ]])
        assert(getFontSize("l")==23)
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn nested_blocks_stop_an_ordinary_sheet_at_the_last_complete_rule() {
    let (lua, _profile) = setup();
    lua.load(
        r##"
        createLabel("l",0,0,100,20,1)
        setProfileStyleSheet([[QLabel { font-size: 17pt; } QLabel { broken { x: 1; } } QLabel { font-size: 23pt; }]])
        assert(getFontSize("l")==17)
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn sheet_selectors_follow_ancestors_and_properties_after_moving() {
    let (lua, _profile) = setup();
    lua.load(
        r##"
        openUserWindow("dock", false, false)
        createLabel("a", 0, 0, 100, 20, 1)
        createLabel("dock", "b", 0, 0, 100, 20, 1)
        echo("b", "ready")
        setProfileStyleSheet([[TMainConsole #MainFrame > QLabel {min-width: 311px;}
            QDockWidget > TConsole > QLabel[text="ready"] {min-width: 182px;}
            QLabel {min-width: 113px;} QLabel + QLabel {min-width: 999px;}]])
        assert(getLabelSizeHint("a") == 311)
        assert(getLabelSizeHint("b") == 182)
        createScrollBox("main","box",0,0,100,100)
        setWindow("box","a",0,0,true)
        assert(getLabelSizeHint("a") == 113)
        setProfileStyleSheet("QDockWidget TTextEdit {font-size: 19pt;}")
        assert(getFontSize("main") ~= 19 and getFontSize("dock") == 19)
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn command_minima_follow_the_container_and_release_on_reparenting() {
    let (lua, _profile) = setup();
    lua.load(r##"
        assert(openUserWindow("win", false, false))
        assert(createCommandLine("win","line",0,0,100,20))
        assert(setCmdLineStyleSheet("line","QMainWindow > QDockWidget > TConsole > QPlainTextEdit:editable {min-height:80px;}"))
        local function height() return select(4,getWindowGeometry("line")) end
        assert(height()>=80)
        assert(createScrollBox("main","box",0,0,100,100))
        assert(setWindow("box","line",0,0,true))
        assert(resizeWindow("line",100,20))
        assert(height()==20)
        assert(setCmdLineStyleSheet("line","TScrollBox TCommandLine {min-height:75px;}"))
        assert(height()>=75)
        assert(setWindow("main","line",0,0,true))
        assert(height()>=75)
        assert(resizeWindow("line",100,20))
        assert(height()==20)
    "##).exec().unwrap();
}

#[test]
fn console_widget_font_outlives_the_sheet_until_a_different_request() {
    let (lua, _profile) = setup();
    lua.load(
        r##"
        setFontSize("main", 12)
        setProfileStyleSheet("TConsole { font-size: 21pt; }")
        assert(getFontSize("main") == 12)
        createMiniConsole("mini", 0, 0, 200, 100)
        assert(getFontSize("mini") == 21)
        setFontSize("main", 9)
        setMiniConsoleFontSize("mini", 9)
        setProfileStyleSheet("")
        assert(getFontSize("main") == 21 and getFontSize("mini") == 21)
        setMiniConsoleFontSize("mini", 9)
        assert(getFontSize("mini") == 21)
        setMiniConsoleFontSize("mini", 10)
        assert(getFontSize("mini") == 10)
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn a_bare_dock_sheet_styles_the_console_beneath_the_pane() {
    let (lua, _profile) = setup();
    lua.load(
        r##"
        assert(openUserWindow("win",false,false))
        assert(setUserWindowStyleSheet("win","font-size: 17pt; font-family: monospace;"))
        local last
        registerAnonymousEventHandler("sysFontChangeEvent",function(_,name,family,size)
            last={name,family,size}
        end)
        assert(setFontSize("win",12))
        assert(table.concat(last,"|")=="win|monospace|17")
        assert(setFont("win","serif"))
        assert(setUserWindowStyleSheet("win",""))
        assert(getFontSize("win")==17 and getFont("win")=="monospace")
        assert(setFontSize("win",13))
        assert(getFontSize("win")==13 and getFont("win")=="serif")
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn unchanged_size_does_not_latch_the_sheet() {
    let (lua, _profile) = setup();
    lua.load(
        r##"
        assert(openUserWindow("dock",false,false))
        assert(setFontSize("dock",12))
        assert(setUserWindowStyleSheet("dock","font-size: 17pt;"))
        assert(setFontSize("dock",12))
        assert(setUserWindowStyleSheet("dock",""))
        assert(getFontSize("dock")==12)
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn unchanged_family_does_not_latch_the_sheet() {
    let (lua, _profile) = setup();
    lua.load(
        r##"
        assert(openUserWindow("dock",false,false))
        assert(setFont("dock","serif"))
        assert(setUserWindowStyleSheet("dock","font-family: monospace;"))
        assert(setFont("dock","serif"))
        assert(setUserWindowStyleSheet("dock",""))
        assert(getFont("dock")=="serif")
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn new_family_recovers_script_size_after_sheet_removal() {
    let (lua, _profile) = setup();
    lua.load(
        r##"
        assert(openUserWindow("dock",false,false))
        assert(setFont("dock","serif"))
        assert(setUserWindowStyleSheet("dock","font-size: 17pt;"))
        assert(setFontSize("dock",12))
        assert(setUserWindowStyleSheet("dock",""))
        assert(getFontSize("dock")==17)
        assert(setFont("dock","monospace"))
        assert(getFontSize("dock")==12)
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn new_family_adopts_the_current_console_rule_size() {
    let (lua, _profile) = setup();
    lua.load(
        r##"
        assert(openUserWindow("dock",false,false))
        assert(setFont("dock","serif"))
        assert(setUserWindowStyleSheet("dock","font-size: 17pt;"))
        assert(setFont("dock","monospace"))
        assert(setUserWindowStyleSheet("dock",""))
        local count=0
        registerAnonymousEventHandler("sysFontChangeEvent",function() count=count+1 end)
        assert(setFontSize("dock",17))
        assert(count==0)
        assert(setFont("dock","serif"))
        assert(getFontSize("dock")==17)
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn console_selectors_and_pane_selectors_leave_different_sizes() {
    let (lua, _profile) = setup();
    lua.load(
        r##"
        assert(openUserWindow("dock",false,false))
        for i,selector in ipairs({"TConsole","QWidget","TTextEdit"}) do
            assert(setUserWindowStyleSheet("dock",selector.." {font-size: 17pt;}"))
            assert(setFontSize("dock",10+i))
            assert(getFontSize("dock")==17)
            assert(setUserWindowStyleSheet("dock",""))
            assert(getFontSize("dock")==(i==3 and 13 or 17))
        end
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn font_event_uses_console_rule_before_pane_rule() {
    let (lua, _profile) = setup();
    lua.load(r##"
        assert(openUserWindow("dock",false,false))
        local seen={}
        registerAnonymousEventHandler("sysFontChangeEvent",function(_,name,family,size)
            seen[#seen+1]={name,family,size}
        end)
        assert(setUserWindowStyleSheet("dock","TConsole {font-size: 17pt; font-family: monospace;} TTextEdit {font-size: 23pt;}"))
        assert(setFontSize("dock",12))
        assert(getFontSize("dock")==23)
        assert(#seen==1 and table.concat(seen[1],"|")=="dock|monospace|17")
    "##).exec().unwrap();
}

#[test]
fn user_window_starts_with_the_console_font_under_the_pane() {
    let (lua, _profile) = setup();
    lua.load(
        r##"
        local seen={}
        registerAnonymousEventHandler("sysFontChangeEvent",function(_,name,family,size)
          if name=="w" then seen={family,size} end
        end)
        setProfileStyleSheet("TConsole { font-size: 17pt; font-family: serif; }")
        assert(openUserWindow("w",false,false))
        assert(seen[1]=="serif" and seen[2]==17)
        assert(getFontSize("w")==17)
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn user_window_keeps_the_bare_font_after_clearing_the_sheet() {
    let (lua, _profile) = setup();
    lua.load(
        r##"
        setProfileStyleSheet("font-size: 17pt;")
        assert(openUserWindow("w",false,false))
        assert(getFontSize("w")==17)
        setProfileStyleSheet("")
        assert(getFontSize("w")==17)
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn user_window_font_event_reports_console_beneath_pane() {
    let (lua, _profile) = setup();
    lua.load(
        r##"
        local seen={}
        registerAnonymousEventHandler("sysFontChangeEvent",function(_,name,family,size)
          seen[name]=size
        end)
        assert(openUserWindow("plain",false,false))
        assert(seen.plain==10)
        setProfileStyleSheet("TConsole { font-size: 17pt; } TTextEdit {font-size: 22pt;}")
        assert(openUserWindow("w",false,false))
        assert(seen.w==17 and getFontSize("w")==22)
        setProfileStyleSheet("")
        assert(getFontSize("w")==17)
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn names_are_never_run_as_code() {
    let (lua, p) = setup();
    lua.load(
        r#"
        for _,name in ipairs{'Bob','x")PWN="yes"--','back\\','new\nline'} do
            local label=Geyser.Label:new{name=name,x=0,y=0,width=50,height=20}
            label:flash(0)
        end
        -- A colour link puts the colour's name on the command line.
        local put = {}
        function appendCmdLine(text) put[#put+1]=text end
        printCmdLine = appendCmdLine
        function cechoLink(_,cmd) if type(cmd)=="string" then loadstring(cmd)() else cmd() end end
        color_table = {['x")PWN="yes"--']={1,2,3},['ansi_001")PWN="yes"--']={1,2,3}}
        showColors(1)
        showAnsiColors(1)
        assert(put[1]=='x")PWN="yes"--' and put[2]=='ansi_001")PWN="yes"--' and #put==2)
    "#,
    )
    .exec()
    .unwrap();
    let flashes = |p: &Profile| {
        let w = p.windows.borrow();
        let items = w.widgets.items.iter();
        items
            .filter(|(name, w)| name.ends_with("_dimensions_flash") && w.visible)
            .count()
    };
    assert_eq!(flashes(&p), 4);
    mud_lua::automation::run_timers(&lua, &p.automation);
    assert_eq!(flashes(&p), 0);
    lua.load("assert(PWN==nil)").exec().unwrap();
}
