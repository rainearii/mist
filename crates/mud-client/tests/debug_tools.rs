use mud_client::Session;
use std::path::Path;

#[test]
fn library_errors_prefer_the_external_caller_and_keep_a_tail_call_fallback() {
    let session = Session::new("Mudlet self-test", Path::new(".")).unwrap();
    session
        .lua
        .load(
            r#"
        local header
        errorc = function(_, source) header = source end
        assert(createLabel("taken",0,0,10,10,1))
        assert(Geyser.MiniConsole:new({name="taken"}) == nil)
        assert(header and header:find("caller.lua:line 5)",1,true), tostring(header))
        header = nil
        local ok, err = coroutine.resume(coroutine.create(function()
            return Geyser.MiniConsole:new({name="taken"})
        end))
        assert(ok, err)
        assert(header and header:match("GeyserMiniConsole%.lua:line %d+%)$"), tostring(header))
    "#,
        )
        .set_name("@caller.lua")
        .exec()
        .unwrap();
}

#[test]
fn shortened_line_skips_enclosing_groups_that_no_longer_fit() {
    let session = Session::new("Mudlet self-test", Path::new(".")).unwrap();
    session
        .lua
        .load(
            r#"
        local calls = 0
        local fg = setFgColor
        tempRegexTrigger("^(aa) (bb cc)$", function()
            selectString("cc",1)
            replace("")
            setFgColor = function(...) calls = calls + 1; return fg(...) end
            showCaptureGroups()
            setFgColor = fg
            assert(selectCaptureGroup(1)==0)
            assert(selectCaptureGroup(2)==1 and getSelection()=="aa")
            assert(selectCaptureGroup(3)==0 and getSelection()=="aa")
            done = true
        end)
        feedTriggers("aa bb cc\n")
        assert(calls==1, tostring(calls))
        assert(done)
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn capture_width_distinguishes_prior_triggers_from_the_current_callback() {
    let session = Session::new("test", Path::new(".")).unwrap();
    session.lua.load(r#"
        local selected,tail
        tempRegexTrigger("^tag red orc$",function() selectString("red",1); replace("r"); deselect() end)
        tempRegexTrigger("(red orc)$",function() selectCaptureGroup(2); selected=getSelection() end)
        feedTriggers("tag red orc\n")
        tempRegexTrigger("^(aa (bb)) cc$",function() selectCaptureGroup(3); replace(""); selectCaptureGroup(2); tail=getSelection() end)
        feedTriggers("aa bb cc\n")
        assert(selected=="r orc" and tail=="aa  c", tostring(selected).." / "..tostring(tail))
    "#).exec().unwrap();
}
