use mud_lua::{automation::speech, profile::Profile};

#[test]
fn speech_queue_events_limits_and_late_completions() {
    let lua = mlua::Lua::new();
    let p = Profile::new("test", ".");
    p.register(&lua).unwrap();
    let s = &p.automation;
    s.borrow_mut().speech.voices(vec!["Alice".into(), "Bob".into()]);
    lua.load(
        r#"
        assert(ttsGetState()=="ttsSpeechReady" and not ttsGetCurrentLine())
        assert(ttsSetPitch(2) and ttsGetPitch()==1)
        assert(ttsSetRate(-2) and ttsGetRate()==-1)
        assert(ttsSetVolume(-1) and ttsGetVolume()==0)
        assert(not ttsSetPitch(0/0))
        assert(ttsGetVoices()[1]=="Alice" and not ttsSetVoiceByIndex(0))
        assert(ttsSetVoiceByName("Bob") and ttsGetCurrentVoice()=="Bob")
        assert(ttsSetVoiceByIndex(1) and not ttsSetVoiceByName("Invalid"))
        registerAnonymousEventHandler("ttsSpeechStarted",function(_,line)
            started=line
            ttsPause()
        end)
        assert(not ttsSpeak(" ") and not ttsQueue(string.rep("x",8193)))
        ttsSpeak("one")
        ttsQueue("three")
        ttsQueue("two",1)
        assert(ttsGetQueue(1)=="two" and ttsGetQueue()[2]=="three")
        ttsClearQueue(2)
        assert(not ttsGetQueue(2))
    "#,
    )
    .exec()
    .unwrap();
    let first = s.borrow().speech.id;
    speech::report(&lua, s, first, "start");
    lua.load(
        r#"
        assert(started=="one" and ttsGetState()=="ttsSpeechPaused")
        ttsSpeak("interrupt")
    "#,
    )
    .exec()
    .unwrap();
    speech::report(&lua, s, first, "end");
    lua.load(
        r#"
        assert(ttsGetCurrentLine()=="interrupt")
        ttsSkip()
        assert(ttsGetCurrentLine()=="two")
    "#,
    )
    .exec()
    .unwrap();
    let last = s.borrow().speech.id;
    speech::report(&lua, s, last, "error");
    lua.load(
        r#"
        assert(ttsGetState()=="ttsSpeechError")
        ttsSpeak("start")
        for i=1,128 do ttsQueue("next") end
        local ok,message=ttsQueue("overflow")
        assert(not ok and message and #ttsGetQueue()==128)
        ttsClearQueue()
        assert(#ttsGetQueue()==0)
    "#,
    )
    .exec()
    .unwrap();
}
