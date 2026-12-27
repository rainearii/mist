//! Keep hot window calls independent of unrelated labels and styles.
//! Count work instead of depending on host speed.
use super::Lua;
use crate::profile::Profile;

thread_local! {
    pub(super) static VISITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(super) static FONTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn setup() -> (Lua, Profile) {
    let profile = Profile::new("test", ".");
    profile.windows.borrow_mut().main_window_size = Some((600, 400));
    let lua = Lua::new();
    profile.register(&lua).unwrap();
    (lua, profile)
}

#[test]
fn resizing_a_pane_does_not_walk_labels() {
    let (lua, _profile) = setup();
    lua.load(
        r#"
        for i=1,64 do assert(createLabel("label"..i,0,0,10,10,1)) end
        assert(createMiniConsole("pane",0,0,200,100))
    "#,
    )
    .exec()
    .unwrap();
    VISITS.set(0);
    lua.load("assert(resizeWindow('pane',400,200))").exec().unwrap();
    assert_eq!(VISITS.get(), 1);
}

#[test]
fn a_call_on_one_console_does_not_check_every_pane() {
    let (lua, profile) = setup();
    lua.load(
        r#"
        for i=1,8 do
            assert(createMiniConsole("pane"..i,0,0,200,100))
            for n=1,40 do echo("pane"..i,n.."\n") end
        end
        seen={}
        registerAnonymousEventHandler("sysConsoleSizeChanged",function(_,name,cols,rows,stamps)
            assert(cols==getColumnCount(name) and rows==getRowCount(name))
            table.insert(seen,name..":"..stamps)
        end)
    "#,
    )
    .exec()
    .unwrap();
    for (call, visits, seen) in [
        ("deleteLine()", 0, ""),
        ("clearWindow()", 0, ""),
        ("deleteLine('main')", 0, ""),
        ("scrollTo(1)", 0, ""),
        ("scrollTo()", 0, ""),
        ("clearWindow('pane2')", 1, ""),
        ("deleteLine('pane3')", 1, ""),
        ("enableTimeStamps('pane4')", 1, "pane4:13"),
        ("disableTimeStamps('pane4')", 1, "pane4:0"),
        // While a pane is scrolled back, output can also change it unseen.
        ("scrollTo('pane5',3)", 1, "pane5:0"),
        ("deleteLine()", 8, ""),
        ("scrollTo('pane5')", 8, "pane5:0"),
        ("deleteLine()", 0, ""),
    ] {
        VISITS.set(0);
        lua.load(format!("seen={{}} {call}")).exec().unwrap();
        assert_eq!(VISITS.get(), visits, "{call}");
        assert_eq!(
            lua.load("table.concat(seen,',')").eval::<String>().unwrap(),
            seen,
            "{call}"
        );
    }
    assert!(profile.automation.borrow().errors.is_empty());
}

#[test]
fn a_change_made_by_a_handler_is_still_reported() {
    let (lua, profile) = setup();
    lua.load(
        r#"
        for i=1,2 do assert(createMiniConsole("pane"..i,0,0,200,100)) end
        seen={}
        registerAnonymousEventHandler("sysConsoleSizeChanged",function(_,name)
            table.insert(seen,name)
            if name=="pane1" then enableTimeStamps("pane2") end
        end)
        enableTimeStamps("pane1")
        assert(table.concat(seen,",")=="pane1,pane2",table.concat(seen,","))
    "#,
    )
    .exec()
    .unwrap();
    assert!(profile.automation.borrow().errors.is_empty());
}

#[test]
fn direct_resize_reports_the_same_grid_as_queries() {
    let (lua, profile) = setup();
    lua.load(
        r#"
        assert(createMiniConsole("pane",0,0,200,100))
        enableTimeStamps("pane")
        enableCommandLine("pane")
        local count=0
        registerAnonymousEventHandler("sysConsoleSizeChanged",function(_,name,cols,rows,stamps)
            assert(name=="pane" and cols==getColumnCount(name) and rows==getRowCount(name) and stamps==13)
            count=count+1
            if count==1 then resizeWindow(name,600,400) end
        end)
        resizeWindow("pane",400,300)
        assert(count==2)
        resizeWindow("pane",600,400)
        assert(count==2)
        hideWindow("pane")
        resizeWindow("pane",300,200)
        assert(count==2)
        showWindow("pane")
        assert(count==3)
    "#,
    )
    .exec()
    .unwrap();
    assert!(profile.automation.borrow().errors.is_empty());
}

#[test]
fn showing_a_container_reports_pending_panes_in_widget_order() {
    let (lua, profile) = setup();
    lua.load(
        r#"
        assert(createScrollBox("box",0,0,500,400))
        hideWindow("box")
        seen={}
        registerAnonymousEventHandler("sysConsoleSizeChanged",function(_,name) table.insert(seen,name) end)
        for i=1,8 do assert(createMiniConsole("box","pane"..i,0,0,200,100)) end
        assert(#seen==0)
    "#,
    )
    .exec()
    .unwrap();
    let expected: Vec<_> = profile
        .windows
        .borrow()
        .widgets
        .items
        .iter()
        .filter(|(_, item)| item.kind == "miniconsole")
        .map(|(name, _)| name.clone())
        .collect();
    lua.load("showWindow('box')").exec().unwrap();
    assert_eq!(lua.globals().get::<Vec<String>>("seen").unwrap(), expected);
}

#[test]
fn only_moved_panes_and_descendants_need_new_fonts() {
    let (lua, _profile) = setup();
    lua.load(
        r#"
        assert(openUserWindow("dock",false))
        setUserWindowStyleSheet("dock","font-size: 19pt")
        assert(createLabel("label",0,0,10,10,1))
        assert(createScrollBox("outer",0,0,400,300))
        assert(createScrollBox("outer","inner",0,0,300,200))
        assert(createMiniConsole("inner","nested",0,0,200,100))
        assert(createMiniConsole("single",0,0,200,100))
        assert(createMiniConsole("unrelated",0,0,200,100))
    "#,
    )
    .exec()
    .unwrap();
    for (name, count) in [("label", 0), ("outer", 1), ("single", 1)] {
        FONTS.set(0);
        lua.load(format!("assert(setWindow('dock','{name}'))")).exec().unwrap();
        assert_eq!(FONTS.get(), count, "moving {name}");
    }
    lua.load(
        r#"
        assert(getFontSize("single")==19 and getFontSize("nested")==19)
        assert(getFontSize("unrelated")==12)
        assert(setWindow("main","outer"))
        assert(getFontSize("nested")==12 and getFontSize("single")==19)
    "#,
    )
    .exec()
    .unwrap();
}
