//! Legacy game text through the actual Telnet decoder, Lua and command queue.
use mud_client::Session;
use std::path::Path;

#[test]
fn cp437_distinguishes_escaped_iac_from_ga_and_preserves_command_encoding() {
    // An escaped 0xff is a nonbreaking space, including just before GA.
    let wire =
        b"\xff\xfb\x2a\xff\xfa\x2a\x01;UTF-8;cp437\xff\xf0\x1b[31m\xda\xc4\xbf\x1b[0m\xff\xff\xff\xf9\x86\x92\r\n";
    for width in [1, 2, 7, wire.len()] {
        let mut s = Session::new("test", Path::new(".")).unwrap();
        s.connect("example.invalid", 4000);
        s.lua
            .load(
                r#"
            local codecs = {}
            for _, name in ipairs(getServerEncodingsList()) do codecs[name] = true end
            assert(codecs.CP437 and codecs.CP667 and codecs.CP737 and codecs.CP869 and codecs.MEDIEVIA)
            assert(setServerEncoding("M_CP437") and getServerEncoding()=="CP437")
            tempPromptTrigger(function()
                send(getCurrentLine(),false)
                assert(setServerEncoding("mazovia") and getServerEncoding()=="CP667")
            end)
            tempExactMatchTrigger("ął",function() send("Łódź",false) end)
        "#,
            )
            .exec()
            .unwrap();
        for chunk in wire.chunks(width) {
            s.receive(chunk).unwrap();
        }
        assert_eq!(s.take_display(), "┌─┐\u{a0}ął\n", "chunk {width}");
        assert_eq!(
            s.take_output(),
            b"\xff\xfd\x2a\xff\xfa\x2a\x02cp437\xff\xf0\xda\xc4\xbf\xff\xff\r\n\x9c\xa2d\xa6\r\n",
            "chunk {width}"
        );
        assert!(s.profile.automation.borrow().errors.is_empty());
    }
}

#[test]
fn medievia_map_tiles_and_undefined_slots_survive_telnet() {
    let mut s = Session::new("test", Path::new(".")).unwrap();
    s.connect("example.invalid", 4000);
    s.lua.load("assert(setServerEncoding('medievia'))").exec().unwrap();
    s.receive(b"\x84\x91\xe3\xff\xff\n").unwrap();
    assert_eq!(s.take_display(), "\u{e100}�☠�\n");
    s.input("look \u{e100}").unwrap();
    s.input("look �").unwrap();
    assert_eq!(s.take_output(), b"look \x84\r\n");
    assert_eq!(s.profile.automation.borrow().errors.len(), 1);
}
