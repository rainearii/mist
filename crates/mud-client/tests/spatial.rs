use mud_client::Session;
use std::fs;

fn tracks(s: &Session) -> Vec<serde_json::Value> {
    s.profile
        .automation
        .borrow()
        .media
        .tracks
        .values()
        .map(|t| serde_json::to_value(t).unwrap())
        .collect()
}

#[test]
fn listener_rotates_absolute_sounds_and_restores_script_heading_on_disconnect() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("media")).unwrap();
    fs::write(root.join("media/bell.wav"), b"RIFF....WAVE").unwrap();
    let mut s = Session::new("demo", root).unwrap();
    s.profile.automation.borrow_mut().media.home = Some(root.into());
    s.connect("localhost", 4000);
    s.lua
        .load(
            r#"
        assert(getMediaListener().facing == "north")
        assert(setMediaListener{Facing=" NE "})
        assert(getMediaListener().facing == "northeast")
        assert(setMediaListener{facing="-270.2"})
        assert(getMediaListener().facing == 90)
        for _,bad in ipairs({"up","right",false,0/0,math.huge}) do
          assert(not pcall(setMediaListener,{facing=bad}))
        end
        assert(not pcall(setMediaListener,"s") and not pcall(setMediaListener,{}))
        assert(getMediaListener().facing == 90)
        assert(playSoundFile{Name="bell.wav",Key="first",Direction="NW"})
        assert(playSoundFile{name="bell.wav",key="rel",direction="right"})
        assert(playSoundFile{name="bell.wav",key="up",direction="u"})
        assert(playSoundFile{name="bell.wav",key="fixed",direction=360.6,pan=-200})
        local rows = getPlayingSounds()
        assert(rows[1].direction == "northwest" and rows[1].pan == nil)
        assert(rows[3].direction=="up")
        assert(rows[4].direction == 1 and rows[4].pan == -100)
        assert(pauseSounds{key="first"})
        registerAnonymousEventHandler("gmcp.Client.Media.Listener",function()
          seen = getMediaListener().facing
        end)
    "#,
        )
        .exec()
        .unwrap();
    let before = tracks(&s);
    assert_eq!(before[0]["pan"], -71);
    assert_eq!(before[1]["pan"], 100);
    assert!(before[2]["pan"].is_null());
    assert_eq!(before[3]["pan"], -100);
    s.receive(b"\xff\xfb\xc9\xff\xfa\xc9Client.Media.Listener {\"facing\":\"S\"}\xff\xf0")
        .unwrap();
    s.lua
        .load(
            r#"
        assert(seen == "south")
        assert(getPausedSounds()[1].direction=="northwest")
        assert(not pcall(updateSounds,{key="first",duration=-10,pan=0}))
        assert(not pcall(updateSounds,{key="first",direction="oops"}))
        assert(not pcall(playSoundFile,{name="bell.wav",pan=0/0}))
        assert(updateSounds{key="fixed",direction=270,duration=250,volume=30})
        local fixed=getPlayingSounds{key="fixed"}[1]
        assert(fixed.pan==nil and fixed.direction==270 and fixed.volume==30)
        assert(updateSounds{key="fixed"})
    "#,
        )
        .exec()
        .unwrap();
    let after = tracks(&s);
    assert_eq!(after[0]["pan"], 71);
    assert_eq!(after[1]["pan"], 100);
    assert_eq!(after[3]["pan"], 100);
    assert_eq!(after[3]["pan_duration"], 250);
    assert_eq!(after[3]["volume_duration"], 250);
    s.disconnect();
    s.lua.load("assert(getMediaListener().facing==90)").exec().unwrap();
    assert_eq!(tracks(&s)[0]["pan"], -71);
}

#[test]
fn media_errors_identify_the_field_or_position_before_accessing_files() {
    let home = tempfile::tempdir().unwrap();
    let s = Session::new("demo", home.path()).unwrap();
    s.lua
        .load(
            r#"
        local function rejects(fn, part, ...)
            local ok, why = pcall(fn, ...)
            assert(not ok and tostring(why):find(part, 1, true), tostring(why))
        end
        for _, fn in ipairs({playSoundFile, playMusicFile, playVideoFile, loadSoundFile,
                              loadMusicFile, loadVideoFile}) do
            rejects(fn, "need at least one argument")
            rejects(fn, "missing name", {})
            rejects(fn, "value for name as string expected, got boolean!", {NAME=false})
            rejects(fn, "table keys as string expected, got boolean!", {[false]="x"})
        end
        rejects(playSoundFile, "bad argument #9 type (priority as number expected, got string!)",
                nil,nil,nil,nil,nil,nil,nil,nil,"loud")
        rejects(playMusicFile, "bad argument range for finish", "x",nil,nil,nil,nil,nil,nil,nil,false,nil,-1)
        rejects(stopMusic, "fadeaway as boolean expected", nil,nil,nil,"yes")
        rejects(stopVideos, "value for fadeaway as boolean expected", {fadeaway=1})
        rejects(playVideoFile, "value for close as boolean expected", {close={}})
        rejects(updateSounds, "value for pan as number expected", {pan=false})
        rejects(playSoundFile, "bad argument type for direction", {name="x",direction=true})
        rejects(getPlayingMusic, "key as string expected", nil, {})
        rejects(getPausedSounds, "needs to be a table", 5)
        rejects(pauseVideos, "value for tag as string expected", {tag={}})
        rejects(playMusicFile, "value for caption as string expected", {caption=true})
        local ok, why=playSoundFile(nil)
        assert(ok==nil and why:find("missing argument 1",1,true))
        assert(updateMusic({key="nothing",volume=10,pan="left"}))
        assert(not playSoundFile({name="x",url="https://example.invalid/"}))
    "#,
        )
        .exec()
        .unwrap();
    assert!(tracks(&s).is_empty());
}

#[test]
fn explicit_sound_priorities_and_loop_counts_are_normalized() {
    let home = tempfile::tempdir().unwrap();
    fs::create_dir(home.path().join("media")).unwrap();
    fs::write(home.path().join("media/bell.wav"), b"RIFF....WAVE").unwrap();
    let s = Session::new("demo", home.path()).unwrap();
    s.profile.automation.borrow_mut().media.home = Some(home.path().into());
    s.lua
        .load(
            r#"
        assert(playSoundFile{name="bell.wav",priority=500,loops=0})
        assert(getPlayingSounds()[1].priority==100)
        assert(stopSounds())
        assert(playSoundFile{name="bell.wav",priority=-5,loops=-2})
        assert(getPlayingSounds()[1].priority==1)
    "#,
        )
        .exec()
        .unwrap();
    assert_eq!(tracks(&s)[0]["loops"], 1);
}
