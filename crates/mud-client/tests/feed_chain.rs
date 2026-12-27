use mud_client::Session;

#[test]
fn a_stopped_feed_refuses_its_pending_branches_but_allows_the_next_trigger() {
    let home = tempfile::tempdir().unwrap();
    let session = Session::new("test", home.path()).unwrap();
    session
        .lua
        .load(
            r#"
        local calls, errors, refused, reached = 0, 0, 0, 0
        tempRegexTrigger("^(start|again)$", function()
            calls = calls + 1
            if calls > 80 then return end
            local ok, result, message = pcall(feedTriggers, "again\nagain\n")
            if not ok then
                errors = errors + 1
            elseif result == nil and message:find("already stopped", 1, true) then
                refused = refused + 1
            end
        end)
        tempExactMatchTrigger("start", function() feedTriggers("independent\n") end)
        tempExactMatchTrigger("independent", function() reached = reached + 1 end)
        assert(feedTriggers("start\n"))
        assert(calls <= 32, calls)
        assert(errors == 1 and refused > 0)
        assert(reached == 1)
    "#,
        )
        .exec()
        .unwrap();
    assert!(session.profile.automation.borrow().errors.is_empty());
}

#[test]
fn deferred_telnet_rows_share_the_feed_limit_and_release_the_stream() {
    let home = tempfile::tempdir().unwrap();
    let session = Session::new("test", home.path()).unwrap();
    session
        .lua
        .load(
            r#"
        assert(setConfig("undoServerWrapWidth",20))
        assert(setConfig("undoServerWrap",true))
        local calls, stopped, marker, fresh = 0, 0, 0, 0
        tempExactMatchTrigger("Repeat this", function()
            calls = calls + 1
            if calls > 32 then return end -- fail safely if the limit regresses
            local ok, err = pcall(feedTelnet, "Repeat this\r\n")
            if not ok and tostring(err):find("recursive game data feed stopped",1,true) then
                stopped = stopped + 1
            end
        end)
        tempExactMatchTrigger("2. Break.", function() marker = marker + 1 end)
        tempExactMatchTrigger("Fresh.", function() fresh = fresh + 1 end)
        assert(feedTelnet("Repeat this\r\n"))
        assert(calls == 0)
        -- Each callback returns before its held row is offered to the next callback.
        assert(feedTelnet("2. Break.\r\n"))
        assert(calls > 1 and calls <= 16 and stopped == 1, calls)
        local before = calls
        assert(feedTelnet("Fresh.\r\n"))
        assert(calls == before and marker == 1 and fresh == 1)
    "#,
        )
        .exec()
        .unwrap();
    assert!(session.profile.automation.borrow().errors.is_empty());
}
