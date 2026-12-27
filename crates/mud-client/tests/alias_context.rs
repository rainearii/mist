use mud_client::Session;

#[test]
fn each_fire_owns_its_tables_and_nested_commands_settle_after_the_alias() {
    let home = tempfile::tempdir().unwrap();
    let session = Session::new("test", home.path()).unwrap();
    session
        .lua
        .load(
            r#"
        local saved = {}
        tempRegexTrigger("^line (.)$", function()
            table.insert(saved, {matches, multimatches})
        end)
        feedTriggers("line a\nline b\n")
        assert(#saved == 2 and saved[1][1][2] == "a" and saved[2][1][2] == "b")
        assert(saved[1][2] ~= saved[2][2])

        local own, later
        tempAlias("^outer$", function()
            local before, multi = matches, multimatches
            expandAlias("first;;second", false)
            expandAlias("", false)
            own = command
            assert(before == matches and multi == multimatches)
        end)
        tempAlias("^second$", function()
            expandAlias("final", false)
            later = command
        end)
        expandAlias("outer", false)
        assert(own == "outer" and later == "second" and command == "final")
        tempAlias("^assign$", function()
            expandAlias("inner", false)
            command = "explicit"
        end)
        expandAlias("assign", false)
        assert(command == "explicit")
    "#,
        )
        .exec()
        .unwrap();
    assert!(session.profile.automation.borrow().errors.is_empty());
}

#[test]
fn trigger_and_event_callbacks_inside_aliases_keep_their_expansions() {
    let home = tempfile::tempdir().unwrap();
    let session = Session::new("test", home.path()).unwrap();
    session
        .lua
        .load(
            r#"
        local event, trigger, after
        registerAnonymousEventHandler("nested", function()
            expandAlias("raised", false)
            event = command
        end)
        tempTrigger("text", function()
            expandAlias("fed", false)
            trigger = command
        end)
        tempAlias("^run$", function()
            raiseEvent("nested")
            feedTriggers("text\n")
            after = command
        end)
        expandAlias("run", false)
        assert(event == "raised" and trigger == "fed" and after == "fed" and command == "fed")
    "#,
        )
        .exec()
        .unwrap();
    assert!(session.profile.automation.borrow().errors.is_empty());
}

#[test]
fn a_single_line_fire_accepts_explicit_multimatches_without_sharing_its_own() {
    let home = tempfile::tempdir().unwrap();
    let session = Session::new("test", home.path()).unwrap();
    session
        .lua
        .load(
            r#"
        local seen, mine = {}, {}
        tempRegexTrigger("^item (.)$", function()
            seen[matches[2]] = {matches, multimatches}
        end)
        feedTriggers("item a\n")
        collectgarbage("collect")
        feedTriggers("item b\n")
        assert(not rawequal(seen.a[1], seen.b[1]))
        assert(not rawequal(seen.a[2], seen.b[2]))
        assert(seen.a[1][2] == "a")
        _G.multimatches = mine
        feedTriggers("\nitem c\nitem d\n")
        assert(rawequal(mine, seen.c[2]))
        assert(not rawequal(mine, seen.d[2]))
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn outer_feeds_keep_the_last_line_and_nested_feeds_restore_the_caller() {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::new("test", home.path()).unwrap();
    s.lua
        .load(
            r#"
        local nested
        tempRegexTrigger("^inner (.+)$", function()
            nested = matches[2]
            line = "inner edit"
        end)
        tempRegexTrigger("^outer (.+)$", function()
            local first, second = matches, multimatches
            line = "outer edit"
            feedTriggers("inner child\n")
            assert(nested == "child" and line == "outer edit")
            assert(matches == first and multimatches == second and matches[2] == "parent")
        end)
        feedTriggers("outer parent\n")
        assert(line == "outer edit")
        feedTriggers("no match\n")
        assert(line == "no match")
        tempExactMatchTrigger("clear", function() line = nil end)
        feedTriggers("clear\n")
        assert(line == nil)
        feedTelnet("offline\r\n")
        assert(line == "offline")
        tempAlias("^probe (.*)$", function()
            local before = matches
            feedTriggers("inner alias\n")
            assert(nested == "alias" and matches == before and matches[2] == "kept")
        end)
        expandAlias("probe kept", false)
        assert(nested == "alias")
    "#,
        )
        .exec()
        .unwrap();
    // A transport callback can nest a feed even when no feed call is active.
    s.connect("example.invalid", 4000);
    s.receive(b"outer parent\n").unwrap();
    s.lua
        .load("assert(line == 'outer edit' and next(matches) == nil)")
        .exec()
        .unwrap();
    assert!(s.profile.automation.borrow().errors.is_empty());
}

#[test]
fn each_capture_scope_leaves_plain_tables_without_mutating_saved_values() {
    let home = tempfile::tempdir().unwrap();
    let s = Session::new("test", home.path()).unwrap();
    s.lua
        .load(
            r#"
        local old = setmetatable({tag="old"}, {})
        matches = old
        local saved, between
        tempRegexTrigger("^read (.+)$", function()
            saved = matches
            matches = nil
            multimatches = "mine"
        end)
        tempLineTrigger(0, 1, function()
            between = matches
            assert(next(matches) == nil and next(multimatches) == nil)
        end)
        feedTriggers("read first\n")
        assert(saved[2] == "first" and old.tag == "old")
        assert(matches == between and matches ~= old and getmetatable(matches) == nil)
        local function add(pattern)
            return tempComplexRegexTrigger("pair", pattern, [[kept = multimatches]], 1,0,0,0,0,0,0,0,0,3)
        end
        assert(add("^one (.+)$"))
        assert(add("^two (.+)$"))
        feedTriggers("one left\ntwo right\n")
        assert(kept[1][2] == "left" and kept[2][2] == "right")
        assert(next(matches) == nil and next(multimatches) == nil and multimatches ~= kept)
    "#,
        )
        .exec()
        .unwrap();
    assert!(s.profile.automation.borrow().errors.is_empty());
}

#[test]
fn quiet_matches_preserve_script_tables_and_still_filter_and_expire() {
    let home = tempfile::tempdir().unwrap();
    let s = Session::new("test", home.path()).unwrap();
    s.lua
        .load(
            r#"
        local first, second = {count=0}, {tag="kept"}
        matches, multimatches = first, second
        local quiet = tempRegexTrigger("^silent$", "", 1)
        tempLineTrigger(0, 2, function() matches.count = matches.count + 1 end)
        feedTriggers("before\nsilent\n")
        assert(first.count == 2 and matches == first and multimatches == second)
        assert(not killTrigger(quiet))
        tempComplexRegexTrigger("filter", "^quiet (.+)$", "", 0,0,0,1,0,0,0,0,0,0)
        permRegexTrigger("child","filter",{"^(.+)$"}, [=[filtered = matches[2]]=])
        feedTriggers("quiet value\n")
        assert(filtered == "value" and next(matches) == nil)
    "#,
        )
        .exec()
        .unwrap();
    assert!(s.profile.automation.borrow().errors.is_empty());
}

#[test]
fn a_failed_callback_releases_its_captures() {
    let home = tempfile::tempdir().unwrap();
    let s = Session::new("test", home.path()).unwrap();
    s.lua
        .load(
            r#"
        tempRegexTrigger("^error (.+)$", function()
            kept = matches
            multimatches.note = "for this callback"
            error("expected failure")
        end)
        feedTriggers("error retained\n")
        assert(kept[2] == "retained" and next(matches) == nil and next(multimatches) == nil)
    "#,
        )
        .exec()
        .unwrap();
    assert_eq!(s.profile.automation.borrow().errors.len(), 1);
}
