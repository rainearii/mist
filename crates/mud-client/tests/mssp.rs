use mud_client::Session;

fn setup() -> Session {
    let mut s = Session::new("status", ".".as_ref()).unwrap();
    s.connect("example.invalid", 4000);
    s.lua
        .load(
            r#"
        enabled,disabled,hits=0,0,{}
        registerAnonymousEventHandler("sysProtocolEnabled",function(_,p)
            if p=="MSSP" then enabled=enabled+1 end
        end)
        registerAnonymousEventHandler("sysProtocolDisabled",function(_,p)
            if p=="MSSP" then disabled=disabled+1; last=mssp.NAME end
        end)
        registerAnonymousEventHandler("mssp.PORT", function(event,token)
            table.insert(hits,{event,token,mssp.PORT,msspValues.PORT[1]})
        end)
    "#,
        )
        .exec()
        .unwrap();
    s
}

#[test]
fn repeated_values_flat_keys_events_and_shutdown() {
    let mut s = setup();
    for b in b"hi\xff\xfb\x46\xff\xfa\x46\x01NAME\x02Harbour\x01PORT\x024000\x024001\x01PORT\x024002\x01foo.Bar\x02\r\nLine 1\r\nLine 2\n\xff\xf0!\n" {
        s.receive(&[*b]).unwrap();
    }
    assert_eq!(s.take_display(), "hi!\n");
    assert_eq!(s.take_output(), b"\xff\xfd\x46");
    s.lua
        .load(
            r#"
      assert(enabled==1 and disabled==0)
      assert(#hits==2 and hits[1][1]=="mssp.PORT" and hits[1][2]=="mssp.PORT")
      assert(hits[1][3]=="4001" and hits[1][4]=="4000")
      assert(mssp.PORT=="4002" and #msspValues.PORT==1)
      assert(mssp["foo.Bar"]=="Line 1\nLine 2" and mssp.foo==nil)
    "#,
        )
        .exec()
        .unwrap();
    s.receive(b"\xff\xfc\x46").unwrap();
    s.disconnect();
    s.lua
        .load("assert(disabled==1 and last=='Harbour' and next(mssp)==nil and next(msspValues)==nil)")
        .exec()
        .unwrap();
}

#[test]
fn disabled_option_cannot_be_forced_by_custom_registration() {
    let mut s = setup();
    s.lua
        .load("addSupportedTelnetOption(70); setConfig('enableMSSP', false)")
        .exec()
        .unwrap();
    s.receive(b"\xff\xfb\x46\xff\xfd\x46\xff\xfa\x46\x01NAME\x02ignored\xff\xf0")
        .unwrap();
    assert_eq!(s.take_output(), b"\xff\xfe\x46\xff\xfc\x46");
    s.lua.load("assert(enabled==0 and next(mssp)==nil)").exec().unwrap();
}

#[test]
fn malformed_packet_does_not_partially_publish_and_connection_survives() {
    let mut s = setup();
    s.receive(b"\xff\xfb\x46\xff\xfa\x46\x01PORT\x02333\x01bad\xff\xf0")
        .unwrap();
    s.lua.load("assert(#hits==0 and next(mssp)==nil)").exec().unwrap();
    assert!(s
        .profile
        .automation
        .borrow()
        .errors
        .iter()
        .any(|e| e.contains("MSSP decoder")));
    s.lua.load("setServerEncoding('ISO-8859-1')").exec().unwrap();
    s.receive(b"\xff\xfa\x46\x01NAME\x02Caf\xe9\xff\xf0").unwrap();
    s.lua.load("assert(mssp.NAME=='Café')").exec().unwrap();
    s.disconnect();
    s.lua
        .load("assert(last=='Café' and disabled==1 and next(mssp)==nil)")
        .exec()
        .unwrap();
}

#[test]
fn profile_restart_keeps_negotiation_and_starts_with_empty_tables() {
    let mut old = setup();
    old.receive(b"\xff\xfb\x46\xff\xfa\x46\x01NAME\x02old\xff\xf0").unwrap();
    let mut fresh = Session::new("status", ".".as_ref()).unwrap();
    fresh.resume_connection(&mut old);
    fresh.lua.load("assert(next(mssp)==nil)").exec().unwrap();
    fresh.receive(b"\xff\xfa\x46\x01NAME\x02new\xff\xf0").unwrap();
    fresh.lua.load("assert(mssp.NAME=='new')").exec().unwrap();
}
