use mlua::Lua;
use mud_lua::profile::Profile;

#[test]
fn recursive_expansion_stops_each_branch_without_sending_private_input() {
    // Allow a full 50 nested Lua/Rust callback pairs on debug builds.
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(|| {
            let lua = Lua::new();
            let profile = Profile::new("test", ".");
            profile.register(&lua).unwrap();
            lua.load(
                r#"
            local calls, depth, outgoing = 0, 0, {}
            registerAnonymousEventHandler("sysDataSendRequest", function(_, text)
                table.insert(outgoing, text)
            end)
            tempAlias("^(start|private)$", function()
                calls, depth = calls + 1, depth + 1
                -- Bound the regression even before a guard is installed.
                if calls < 110 and depth < 55 then
                    expandAlias("private", false)
                    expandAlias("private", false)
                end
                depth = depth - 1
            end)
            tempAlias("^start$", function() expandAlias("after", false) end)
            expandAlias("start", false)
            expandAlias("finished", false)
            assert(calls == 99, calls)
            assert(table.concat(outgoing, ",") == "after,finished")
        "#,
            )
            .exec()
            .unwrap();
            let state = profile.automation.borrow();
            assert_eq!(state.outbox.len(), 2);
            assert_eq!(state.errors.len(), 2);
            assert!(state
                .errors
                .iter()
                .all(|error| error.contains("50") && !error.contains("private")));
        })
        .unwrap()
        .join()
        .unwrap();
}
