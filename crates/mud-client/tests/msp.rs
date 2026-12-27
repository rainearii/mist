use mud_client::Session;
use std::fs;

#[test]
fn negotiated_msp_handles_partial_lines_media_options_and_disconnect() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::create_dir(root.join("media")).unwrap();
    fs::write(root.join("media/bell.wav"), b"RIFF....WAVE").unwrap();
    fs::write(root.join("outside.wav"), b"RIFF....WAVE").unwrap();
    let mut s = Session::new("demo", root).unwrap();
    s.profile.automation.borrow_mut().media.home = Some(root.into());
    s.connect("localhost", 4000);
    s.lua
        .load(
            r#"
        assert(not receiveMSP("!!SOUND(bell.wav)"))
        seen=0
        tempTrigger("!!SOUND",function() seen=seen+1 end)
        registerAnonymousEventHandler("sysProtocolEnabled",function(_,p) if p=="MSP" then active=true end end)
        registerAnonymousEventHandler("sysProtocolDisabled",function(_,p) if p=="MSP" then active=false end end)
    "#,
        )
        .exec()
        .unwrap();
    let mut out = String::new();
    for byte in b"hello\r\n\xff\xfb\x5a!!SOUND(bell.wav  P=9 V=40 L=2 T=Notice U=https://invalid/)\r\n!!MUSIC(bell.wav L=-1)\r\nbye\n" {
        s.receive(&[*byte]).unwrap();
        out.push_str(&s.take_display());
    }
    assert_eq!(s.take_output(), b"\xff\xfd\x5a");
    assert_eq!(out, "hello\nbye\n");
    assert_eq!(s.profile.windows.borrow().main.buffer.lines.len(), 3);
    s.lua
        .load(
            r#"
        assert(active and seen==0)
        local sound=getPlayingSounds()[1]
        assert(sound.tag=="notice" and sound.priority==9 and sound.volume==40)
        assert(getPlayingMusic()[1].volume==100)
        assert(receiveMSP("!!SOUND(Off)"))
        assert(#getPlayingSounds()==0 and #getPlayingMusic()==1)
        assert(receiveMSP("!!SOUND(../outside.wav)"))
        assert(receiveMSP("!!SOUND(bell.wav V=0)"))
        assert(#getPlayingSounds()==0)
        assert(playSoundFile("bell.wav"))
        assert(receiveMSP("!!SOUND(Off)"))
        assert(#getPlayingSounds()==1)
        setConfig("muteMediaGame",true)
        assert(#getPlayingMusic()==0 and #getPlayingSounds()==1)
    "#,
        )
        .exec()
        .unwrap();
    s.receive(b"!!MUSIC(bell.wav)\n").unwrap();
    s.lua.load("assert(#getPlayingMusic()==0)").exec().unwrap();
    s.disconnect();
    s.lua
        .load("assert(not active and not receiveMSP('!!SOUND(Off)'))")
        .exec()
        .unwrap();
}

#[test]
fn disabled_or_unnegotiated_msp_stays_visible() {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::new("demo", home.path()).unwrap();
    s.connect("localhost", 4000);
    s.receive(b"!!MUSIC(off)\n").unwrap();
    s.lua.load("setConfig('enableMSP',false)").exec().unwrap();
    s.receive(b"\xff\xfb\x5a!!SOUND(bell.wav)\n").unwrap();
    assert_eq!(s.take_output(), b"\xff\xfe\x5a");
    assert_eq!(s.take_display(), "!!MUSIC(off)\n!!SOUND(bell.wav)\n");
}

#[test]
fn msp_negotiation_tracks_both_directions() {
    let home = tempfile::tempdir().unwrap();
    let mut s = Session::new("demo", home.path()).unwrap();
    s.connect("localhost", 4000);
    s.receive(b"\xff\xfd\x5a\xff\xfb\x5a\xff\xfe\x5a").unwrap();
    assert_eq!(s.take_output(), b"\xff\xfb\x5a\xff\xfd\x5a\xff\xfc\x5a");
    s.lua.load("assert(receiveMSP('!!SOUND(Off)'))").exec().unwrap();
    s.receive(b"\xff\xfc\x5a!!MUSIC(Off)\n").unwrap();
    assert_eq!(s.take_display(), "!!MUSIC(Off)\n");
    s.lua.load("assert(not receiveMSP('!!SOUND(Off)'))").exec().unwrap();
}

#[test]
fn wildcard_selects_one_local_audio_file_per_directive() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let clips = root.join("media/weather");
    fs::create_dir_all(&clips).unwrap();
    for name in ["rain1.wav", "rain2.wav", ".hidden.wav", "rain.avi", "雷.ogg"] {
        fs::write(clips.join(name), b"OggS").unwrap();
    }
    fs::write(root.join("escape.wav"), b"OggS").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(root, clips.join("outside")).unwrap();
        symlink(root.join("escape.wav"), clips.join("escape.wav")).unwrap();
        symlink(clips.join("rain1.wav"), clips.join("alias.wav")).unwrap();
    }
    let mut s = Session::new("demo", root).unwrap();
    s.profile.automation.borrow_mut().media.home = Some(root.into());
    s.connect("localhost", 4000);
    s.receive(b"\xff\xfb\x5a!!SOUND(weather/rain*.wav V=37 L=3 T=Storm)\r\n")
        .unwrap();
    assert_eq!(s.take_display(), "");
    s.lua
        .load(
            r#"
        local sounds = getPlayingSounds()
        assert(#sounds == 1)
        assert(sounds[1].name == "weather/rain1.wav" or sounds[1].name == "weather/rain2.wav")
        assert(sounds[1].volume == 37 and sounds[1].tag == "storm")
        assert(receiveMSP("!!SOUND(Off)"))
        for _, name in ipairs({"../*.wav", "*/rain1.wav", "weather/outside/*.wav",
                              "weather/esc*.wav", "weather/ali*.wav", "weather/.*.wav",
                              "weather/rain*.avi", "/weather/*.wav", "weather/*/x.wav"}) do
            assert(receiveMSP("!!SOUND("..name..")"))
        end
        assert(#getPlayingSounds() == 0)
        assert(receiveMSP("!!MUSIC(weather/?.ogg V=0)"))
        assert(#getPlayingMusic() == 0)
    "#,
        )
        .exec()
        .unwrap();
    // V=0 should have preloaded the concrete name into the normal cache.
    fs::remove_file(clips.join("雷.ogg")).unwrap();
    s.lua
        .load(
            r#"
        assert(receiveMSP("!!MUSIC(weather/雷.ogg)"))
        assert(getPlayingMusic()[1].name == "weather/雷.ogg")
        assert(receiveMSP("!!MUSIC(weather/rain?.wav C=0)"))
        assert(getPlayingMusic()[1].name:match("^weather/rain[12]%.wav$"))
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn valid_missing_sound_request_does_not_create_a_track() {
    let temp = tempfile::tempdir().unwrap();
    let s = Session::new("demo", temp.path()).unwrap();
    for home in [None, Some(temp.path().to_owned())] {
        s.profile.automation.borrow_mut().media.home = home;
        s.lua
            .load(
                r#"
            assert(playSoundFile({[1]="ignored",name="absent.wav"}))
            assert(stopSounds({[1]="ignored",key="none"}))
            assert(type(getPlayingMusic({[1]="ignored",name="absent.mp3"}))=="table")
            assert(type(getPausedVideos({[1]="ignored",key="none"}))=="table")
            assert(#getPlayingSounds()==0)
            assert(not playSoundFile("../absent.wav"))
            assert(not loadSoundFile("absent.wav"))
            assert(not playSoundFile("other.mp4"))
            assert(not playSoundFile({name="absent.wav",url="https://example.invalid/"}))
        "#,
            )
            .exec()
            .unwrap();
    }
    assert!(!temp.path().join("media").exists());
}

#[test]
fn msp_refuses_remote_audio_locally_without_disclosing_sensitive_urls() {
    let temp = tempfile::tempdir().unwrap();
    let mut s = Session::new("demo", temp.path()).unwrap();
    fs::create_dir(temp.path().join("media")).unwrap();
    fs::write(temp.path().join("media/local.wav"), b"RIFF....WAVE").unwrap();
    s.profile.automation.borrow_mut().media.home = Some(temp.path().into());
    s.connect("example.invalid", 4000);
    s.receive(b"\xff\xfb\x5a").unwrap();
    s.lua
        .load(
            r#"
        errors={}
        registerAnonymousEventHandler("sysDownloadError", function(_,reason,file,url)
            table.insert(errors,url or false)
            assert(getConfig("enableMSP"))
            assert(reason:find('"'..url..'"',1,true))
            assert(file:match("absent.wav$"))
        end)
        assert(receiveMSP('!!SOUND(absent.wav  V=50   U="ftp://example.invalid/path/")'))
        assert(errors[1]=="ftp://example.invalid/path/absent.wav")
        for _,u in ipairs({"ftp://user:secret@example.invalid","ftp://example.invalid/a?q=x",
                          "ftp://example.invalid/#token","https://example.invalid"}) do
            receiveMSP("!!SOUND(absent.wav U="..u..")")
        end
        for _,name in ipairs({"../absent.wav","Off","local.wav"}) do
            receiveMSP("!!SOUND("..name.." U=ftp://example.invalid/)")
        end
        assert(#errors==1)
    "#,
        )
        .exec()
        .unwrap();
    s.receive(b"!!SOUND(absent.wav U=ftp://example.invalid/wire/)\r\n")
        .unwrap();
    s.lua
        .load("assert(#errors==2 and errors[2]=='ftp://example.invalid/wire/absent.wav')")
        .exec()
        .unwrap();
    s.mark_remote_echo(true);
    s.receive(b"!!SOUND(absent.wav U=ftp://example.invalid/hidden/)\r\n")
        .unwrap();
    s.mark_remote_echo(false);
    s.lua
        .load("receiveMSP('!!SOUND(Off)'); assert(#errors==2)")
        .exec()
        .unwrap();
    assert!(s.profile.automation.borrow().errors.is_empty());
    assert!(!temp.path().join("media/absent.wav").exists());
}
