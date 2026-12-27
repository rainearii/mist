use mud_client::Session;
use std::path::Path;

fn exchange(config: &str, request: &[u8]) -> Vec<u8> {
    let mut client = Session::new("terminal", Path::new(".")).unwrap();
    client.lua.load(config).exec().unwrap();
    client.connect("example.invalid", 4000);
    for byte in request {
        client.receive(&[*byte]).unwrap();
    }
    client.take_output()
}

#[test]
fn profile_preferences_control_offers_before_connection() {
    let response = exchange(
        r#"
        setConfig("specialForceCharsetNegotiationOff",true)
        setConfig("enableNEWENVIRON",false)
        setConfig("specialForceCompressionOff",true)
    "#,
        b"\xff\xfb\x2a\xff\xfd\x27\xff\xfb\x55\xff\xfb\x56",
    );
    assert_eq!(response, b"\xff\xfe\x2a\xff\xfc\x27\xff\xfe\x55\xff\xfe\x56");
}

#[test]
fn terminal_version_is_opt_in_and_mtts_can_be_disabled() {
    let mut send = vec![255, 253, 24];
    send.extend(b"\xff\xfa\x18\x01\xff\xf0".repeat(3));
    let first = b"\xff\xfb\x18";
    let version = concat!("\0MIST ", env!("CARGO_PKG_VERSION"));
    let single = [b"\xff\xfa\x18".as_slice(), version.as_bytes(), b"\xff\xf0"].concat();
    assert_eq!(
        exchange(
            r#"setConfig("enableMTTS",false);setConfig("versionInTTYPE",true)"#,
            &send
        ),
        [first.as_slice(), &single.repeat(3)].concat()
    );
    assert!(exchange("", &send).ends_with(b"\0MTTS 2317\xff\xf0"));
    assert!(exchange(r#"setConfig("enableMNES",true)"#, &send).ends_with(b"\0MTTS 2829\xff\xf0"));
}

#[test]
fn new_environ_distinguishes_user_variables_from_mnes_without_exposing_process_data() {
    let query = b"\xff\xfd\x27\xff\xfa\x27\x01\0USER\x03HOME\x03UTF-8\x03256_COLORS\x03CHARSET\xff\xf0";
    assert_eq!(
        exchange("", query),
        b"\xff\xfb\x27\xff\xfa\x27\0\0USER\x03HOME\x03UTF-8\x011\x03256_COLORS\x011\x03CHARSET\x01UTF-8\xff\xf0"
    );
    assert_eq!(exchange(r#"setConfig("enableMNES",true)"#, query), b"\xff\xfb\x27");
    assert_eq!(
        exchange(
            r#"setConfig("enableMNES",true)"#,
            b"\xff\xfd\x27\xff\xfa\x27\x01\0CHARSET\xff\xf0"
        ),
        b"\xff\xfb\x27\xff\xfa\x27\0\0CHARSET\x01UTF-8\xff\xf0"
    );
}

#[test]
fn new_environ_updates_requested_fields_once_per_change() {
    let mut client = Session::new("dynamic", Path::new(".")).unwrap();
    client.connect("example.invalid", 4000);
    client.receive(b"\xff\xfd\x27").unwrap();
    assert_eq!(client.take_output(), b"\xff\xfb\x27");
    // Unknown standard VAR and an unnamed USERVAR together.
    let request = b"\xff\xfa\x27\x01\0USER\x03\xff\xf0";
    for &byte in request {
        client.receive(&[byte]).unwrap();
    }
    let answer = client.take_output();
    assert!(answer.starts_with(b"\xff\xfa\x27\0\0USER\x03CLIENT_NAME\x01MIST"));
    assert!(answer.ends_with(b"\x03TRUECOLOR\x011\x03TLS\x011\xff\xf0"));
    client.lua.load("assert(setServerEncoding('latin1'))").exec().unwrap();
    assert_eq!(
        client.take_output(),
        b"\xff\xfa\x27\x02\x03MTTS\x012313\x03CHARSET\x01ISO-8859-1\x03UTF-8\x010\xff\xf0"
    );
    assert!(client.take_output().is_empty());
    client.lua.load("assert(setServerEncoding('CP437'))").exec().unwrap();
    assert_eq!(client.take_output(), b"\xff\xfa\x27\x02\x03CHARSET\x01CP437\xff\xf0");
    client.disconnect();
    client.connect("another.invalid", 4000);
    client.receive(b"\xff\xfd\x27").unwrap();
    client.lua.load("assert(setServerEncoding('UTF-8'))").exec().unwrap();
    assert_eq!(client.take_output(), b"\xff\xfb\x27");
}

#[test]
fn mnes_ignores_malformed_subscriptions_and_stops_on_refusal() {
    let mut client = Session::new("dynamic", Path::new(".")).unwrap();
    client.lua.load("setConfig('enableMNES',true)").exec().unwrap();
    client.connect("example.invalid", 4000);
    client
        .receive(b"\xff\xfd\x27\xff\xfa\x27\x01\0MTTS\0BAD\x01VALUE\xff\xf0")
        .unwrap();
    assert_eq!(client.take_output(), b"\xff\xfb\x27");
    client.receive(b"\xff\xfa\x27\x01\0CHARSET\xff\xf0").unwrap();
    assert_eq!(client.take_output(), b"\xff\xfa\x27\0\0CHARSET\x01UTF-8\xff\xf0");
    client.lua.load("assert(setServerEncoding('CP437'))").exec().unwrap();
    assert_eq!(client.take_output(), b"\xff\xfa\x27\x02\0CHARSET\x01CP437\xff\xf0");
    client.receive(b"\xff\xfe\x27\xff\xfd\x27").unwrap();
    client.lua.load("assert(setServerEncoding('UTF-8'))").exec().unwrap();
    assert_eq!(client.take_output(), b"\xff\xfc\x27\xff\xfb\x27");
}

#[test]
fn screen_reader_disclosure_is_opt_in_across_terminal_queries() {
    let query = b"\xff\xfd\x27\xff\xfa\x27\x01\x03MTTS\xff\xf0";
    let enabled = r#"setConfig("advertiseScreenReader",true)"#;
    assert!(exchange("", query).ends_with(b"MTTS\x012317\xff\xf0"));
    assert!(exchange(enabled, query).ends_with(b"MTTS\x012381\xff\xf0"));
    let mut send = vec![255, 253, 24];
    send.extend(b"\xff\xfa\x18\x01\xff\xf0".repeat(3));
    assert!(exchange(enabled, &send).ends_with(b"MTTS 2381\xff\xf0"));
}
