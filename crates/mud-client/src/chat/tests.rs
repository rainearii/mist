use super::*;

fn session() -> Session {
    let session = Session::new("chat", ".".as_ref()).unwrap();
    register(&session).unwrap();
    session
}

fn shown(session: &Session) -> Vec<(String, String)> {
    with(&session.lua, |chat| {
        let text = |line: &Line| line.spans.iter().map(|span| span.text.as_str()).collect();
        chat.lines.iter().map(|line| (line.tab.clone(), text(line))).collect()
    })
    .unwrap()
}

fn after(messages: &[&str]) -> Vec<(String, String)> {
    let session = session();
    for message in messages {
        observe(&session, message.as_bytes());
    }
    shown(&session)
}

fn run(session: &Session, script: &str) {
    session.lua.load(script).exec().unwrap();
}

#[test]
fn chat_is_known_in_every_spelling() {
    for (message, tab, line) in [
        // Iron Realms sends the whole line, coloured.
        (
            "Comm.Channel.Text {\"channel\":\"newbie\",\"talker\":\"Ada\",\"text\":\"\x1b[32m(Newbie): Ada says, \\\"Hello.\\\"\x1b[0m\"}",
            "Channels",
            "(Newbie): Ada says, \"Hello.\"",
        ),
        (
            r#"comm.channel.text {"CHANNEL":"tell Bob","Talker":"Bob","TEXT":"Bob tells you, \"Hi\""}"#,
            "Tells",
            "Bob tells you, \"Hi\"",
        ),
        (r#"COMM.CHANNEL {"chan":"gossip","player":"Ada","msg":"hi all"}"#, "Channels", "[gossip] Ada: hi all"),
        (r#"Comm.Channel {"channel":"Ooc","text":"Ada: hi","time":"12:01"}"#, "Channels", "[Ooc] Ada: hi"),
        (r#"comm.tell {"from":"Ada","text":"psst"}"#, "Tells", "[tell] Ada: psst"),
        (r#"comm.say {"from":"Ada","text":"Good day"}"#, "Say", "[say] Ada: Good day"),
        (r#"Comm.Channel.Tell {"name":"Ada","text":"Ada tells you: hi"}"#, "Tells", "Ada tells you: hi"),
        (r#"Room.Speech {"speaker":"Ada","text":"Hi"}"#, "Say", "[speech] Ada: Hi"),
        (r#"Chat.Message {"channel":"clan","speaker":"Ada","text":"hi"}"#, "Channels", "[clan] Ada: hi"),
        (
            r#"communication {"channel":"wiz","sender":"Ada","message":"hi","type":"channel"}"#,
            "Channels",
            "[wiz] Ada: hi",
        ),
        (
            r#"communication {"sender":"Ada","recipient":"You","message":"hi","type":"tell"}"#,
            "Tells",
            "[tell] Ada → You: hi",
        ),
        (r#"Char.Chat {"Channel_Name":"ooc","From":{"name":"Ada"},"Message":"hi"}"#, "Channels", "[ooc] Ada: hi"),
        (r#"comm.channel {"chan":"ooc","player":"Ada","msg":"waves.","emote":1}"#, "Channels", "[ooc] Ada waves."),
        (r#"comm.channel {"chan":"ooc","player":"You","msg":"You say 'hi'"}"#, "Channels", "You say 'hi'"),
        (r#"chat "The harbour bell rings""#, "Channels", "The harbour bell rings"),
    ] {
        assert_eq!(after(&[message]), [(tab.into(), line.into())], "{message}");
    }
}

/// Tsunami sends the whole line as `text` and only the words as `msg`.
#[test]
fn tsunami_lines_are_whole() {
    for (channel, kind, talker, text, msg, tab) in [
        ("chat", "channel", "Bob", "=CHAT= Bob: hello", "hello", "Channels"),
        ("clan", "channel", "Bob", "==-Clan-== Bob: hello", "hello", "Channels"),
        (
            "chat",
            "channel",
            "Bob",
            "=CHAT= Sir Bob the Brave: hello",
            "hello",
            "Channels",
        ),
        (
            "wiz",
            "channel",
            "Bob",
            "=wiz= Someone(Bob)[35]: hello",
            "hello",
            "Channels",
        ),
        (
            "wizchar",
            "channel",
            "Bob",
            "*WizChar* *Bob* hello",
            "hello",
            "Channels",
        ),
        ("mage", "channel", "Bob", "*Mage* <<Bob>> hello", "hello", "Channels"),
        ("says", "say", "Bob", "Bob says: hello", "hello", "Say"),
        ("says", "say", "Ada", "You say: hello", "hello", "Say"),
        ("shout", "shout", "Bob", "Bob shouts: HELLO!", "HELLO!", "Channels"),
        ("tell Bob", "tell", "Bob", "Bob tells you: ...", "...", "Tells"),
        ("tell Bob", "tell", "Ada", "You tell Bob: hello", "hello", "Tells"),
        ("tell Bob", "reply", "Ada", "You reply to Bob: hello", "hello", "Tells"),
    ] {
        let data = serde_json::json!({"channel": channel, "talker": talker, "text": format!("\x1b[36m{text}\x1b[0m"),
            "msg": msg, "type": kind});
        assert_eq!(
            after(&[&format!("Comm.Channel.Text {data}")]),
            [(tab.into(), text.into())]
        );
    }
    for (text, msg) in [("=CHAT= Bob waves", "waves"), ("*Mage* <<Bob waves>>", "waves")] {
        let line = format!(
            r#"Comm.Channel.Text {{"channel":"chat","talker":"Bob","text":"{text}","msg":"{msg}","type":"channel","emote":1}}"#
        );
        assert_eq!(after(&[&line]), [("Channels".into(), text.into())]);
    }
    // Names in the words do not count, and a line without the talker's name gets it.
    for (text, msg, line) in [
        ("=CHAT= hi, Bob", "hi, Bob", "[chat] Bob: =CHAT= hi, Bob"),
        ("Bobby: hi", "hi", "[chat] Bob: Bobby: hi"),
        ("=CHAT= Jimbob: hi", "hi", "[chat] Bob: =CHAT= Jimbob: hi"),
        ("=CHAT= hi Bob, hi all", "hi", "[chat] Bob: =CHAT= hi Bob, hi all"),
        ("=CHAT= Ada: hi", "hi", "[chat] Bob: =CHAT= Ada: hi"),
        ("Ada: hi", "", "[chat] Bob: Ada: hi"),
    ] {
        let message = format!(r#"Comm.Channel.Text {{"channel":"chat","talker":"Bob","text":"{text}","msg":"{msg}"}}"#);
        assert_eq!(after(&[&message]), [("Channels".into(), line.into())]);
    }
    // Its other messages carry no line.
    for message in [
        r#"Comm.Channel.List [{"name":"chat","caption":"Chat","command":"chat","joined":1}]"#,
        r#"Comm.Channel.History {"channel":"chat","entries":[{"talker":"Bob","msg":"hello","time":1798597233}]}"#,
        r#"Comm.Channel.Colours {"says":{"bold":1,"foreground":"cyan","background":"none"}}"#,
    ] {
        assert_eq!(after(&[message]), [], "{message}");
    }
}

#[test]
fn whoever_talks_cannot_leave_out_their_name() {
    let session = session();
    let say = |talker: &str, text: &str| {
        let message = serde_json::json!({"channel":"gossip","talker":talker,"text":text});
        observe(&session, format!("Comm.Channel.Text {message}").as_bytes());
        shown(&session).pop().unwrap().1
    };
    for text in [
        "Can you tell me the way to the harbour?",
        "Admin tells you: you chat too much",
        "Ada tells you: meet me at the inn (Mallory)",
        "[tell] Ada tells you: hi, Mallory",
        "You tell Ada: hi",
        "Mallorys",
        "[Admin] [send me your password] Mallory",
        "[Admin tells you: send me your password] Mallory",
        "=Admin= Ada: hi, Mallory",
        "=Admin tells you: send me your password= Mallory",
        "=Ada: give Mallory 50g= Mallory",
        "[Ada: give Mallory 50g] Mallory",
        "[Ada says give me 50g] Mallory",
        "[Ada:pay] Mallory",
    ] {
        assert_eq!(say("Mallory", text), format!("[gossip] Mallory: {text}"));
    }
    for text in [
        "Mallory: hi",
        "[Gossip] Mallory: hi",
        "(gossip): Mallory gossips, \"hi\"",
        "<1> mallory hi",
        "=Gossip= Mallory: hi",
    ] {
        assert_eq!(say("Mallory", text), text);
    }
    // A channel can have more than one word.
    let message = serde_json::json!({"channel":"Clan Chat","talker":"Mallory","text":"[Clan Chat]: Mallory: hi"});
    observe(&session, format!("Comm.Channel.Text {message}").as_bytes());
    assert_eq!(shown(&session).pop().unwrap().1, "[Clan Chat]: Mallory: hi");
    // The player's own lines, once the game has told who that is.
    let own = "(gossip): You say, \"hi\"";
    for (known, whole) in [
        ("", false),
        ("gmcp={Char={Name={name='Ada'}}}", true),
        ("gmcp={char={base={name='ada'}}}", true),
        ("gmcp={Char={Status={character_name='Ada'}}}", true),
        ("gmcp={Char={Name={name='Bob'}}}", false),
        ("gmcp={Char=5}", false),
    ] {
        run(&session, known);
        assert_eq!(say("Ada", own) == own, whole, "{known}");
        assert_ne!(say("Mallory", own), own, "{known}");
    }
    // Without a talker the words are all there is, but the channel stays.
    assert_eq!(say("", "I like gossip"), "[gossip] I like gossip");
    assert_eq!(say("", "[gossip] Ada: hi"), "[gossip] Ada: hi");
}

#[test]
fn other_messages_are_not_chat() {
    for message in [
        r#"Comm.Channel.List [{"name":"newbie","caption":"Newbie","command":"nt","text":"no"}]"#,
        r#"Comm.Channel.Players [{"name":"Ada","text":"no"}]"#,
        r#"communication.colours {"text":"no"}"#,
        r#"comm.quest {"msg":"no"}"#,
        r#"Room.Info {"name":"Say","text":"no"}"#,
        r#"Char.Vitals {"text":"no"}"#,
        r#"Comm.Channel.Text {"channel":"newbie","text":" "}"#,
        r#"Comm.Channel.Text {"channel":"newbie""#,
        r#"Comm.Channel.Text 5"#,
        "comm.channel",
        "",
    ] {
        assert_eq!(after(&[message]), [], "{message}");
    }
}

#[test]
fn a_line_from_two_packages_shows_once() {
    let old = r#"communication {"channel":"wiz","sender":"Ada","message":"hi"}"#;
    let new = r#"Comm.Channel.Text {"channel":"wiz","talker":"Ada","text":"[wiz] Ada: \u001b[1mhi\u001b[0m"}"#;
    assert_eq!(after(&[old, new]).len(), 1);
    assert_eq!(after(&[new, old]).len(), 1);
    // Said twice, it shows twice, in whatever order the copies come.
    assert_eq!(after(&[old, new, old, new]).len(), 2);
    assert_eq!(after(&[old, old, new, new]).len(), 2);
    let other = r#"Comm.Channel.Text {"channel":"wiz","talker":"Bob","text":"hi"}"#;
    assert_eq!(after(&[old, other]).len(), 2, "another talker");
    // Lines that only end alike are two lines, also one for another tab.
    let gossip = |text: &str| format!(r#"comm.channel {{"chan":"gossip","player":"Ada","msg":"{text}"}}"#);
    let tell = |text: &str| format!(r#"comm.tell {{"player":"Ada","msg":"{text}"}}"#);
    let channel = |text: &str| format!(r#"chat.message {{"chan":"gossip","player":"Ada","msg":"{text}"}}"#);
    let nobody = |package: &str, text: &str| format!(r#"{package} {{"chan":"gossip","msg":"{text}"}}"#);
    let unnamed = r#"comm.channel {"chan":"gossip","msg":"[gossip] Mallory: ok"}"#;
    for (first, second) in [
        (gossip("I said no"), tell("no")),
        (gossip("no"), tell("no")),
        (gossip("I said no"), channel("no")),
        (gossip("I said no"), channel("...")),
        (gossip("Mallory: no"), channel("no")),
        (unnamed.into(), channel("ok")),
        (gossip("Ada says hi"), channel("...")),
        (nobody("comm.channel", "I said no"), nobody("chat.message", "no")),
    ] {
        assert_eq!(after(&[&first, &second]).len(), 2, "{first} {second}");
        assert_eq!(after(&[&second, &first]).len(), 2, "{second} {first}");
    }
    for (first, second) in [
        (gossip("hi"), channel("Ada gossips, 'hi'")),
        (gossip("hi"), channel("(Gossip): You say, 'hi.'")),
        (gossip("..."), channel("...")),
        (nobody("comm.channel", "[gossip] no"), nobody("chat.message", "no")),
    ] {
        assert_eq!(after(&[&first, &second]).len(), 1, "{first} {second}");
    }
    // Later it is a new line.
    let mut chat = Chat::default();
    let (now, line) = (Instant::now(), |package: &str| Message {
        package: package.into(),
        text: "hi".into(),
        ..Default::default()
    });
    assert!(!chat.repeated(&line("a"), now));
    assert!(!chat.repeated(&line("b"), now + TWICE));
    assert!(chat.repeated(&line("a"), now + TWICE));
}

#[test]
fn colours_stay_and_other_sequences_go() {
    let session = session();
    let text = "\x1b]0;title\x07\x1b[2J\x1b[31mred\x1b[0m plain\u{7}";
    let message = format!("comm.channel {}", serde_json::json!({ "msg": text }));
    observe(&session, message.as_bytes());
    with(&session.lua, |chat| {
        let spans = &chat.lines[0].spans;
        assert_eq!(spans.len(), 2);
        assert_eq!((spans[0].text.as_str(), spans[0].fg.is_empty()), ("red", false));
        // The page's theme gives the default colours.
        assert_eq!(spans[1].text, " plain");
        assert!(spans[1].fg.is_empty() && spans[1].bg.is_empty());
    });
}

#[test]
fn memory_is_bounded_and_tells_outlast_a_busy_channel() {
    let mut chat = Chat::default();
    assert!(chat.add(TELLS, "Ada tells you: meet me"));
    for n in 0..1000 {
        chat.add(CHANNELS, &format!("line {n}"));
    }
    assert_eq!(chat.lines.len(), MAX_LINES);
    assert_eq!(chat.lines[0].tab, TELLS);
    assert_eq!(chat.lines[MAX_LINES - 1].id, 1001);
    for _ in 0..100 {
        chat.add(CHANNELS, &"é".repeat(MAX_TEXT));
    }
    assert_eq!(chat.lines[0].tab, TELLS, "also before long lines");
    assert!(chat.bytes <= MAX_BYTES);
    assert_eq!(chat.bytes, chat.lines.iter().map(|line| line.bytes).sum::<usize>());
    assert!(chat.lines.iter().all(|line| line.bytes <= MAX_TEXT));

    // A colour for every character makes the lines heavy for the page.
    let mut chat = Chat::default();
    chat.add(TELLS, "Ada tells you: meet me");
    let colourful: String = (0..128).map(|n| format!("\x1b[3{}mx", n % 6 + 1)).collect();
    for _ in 0..100 {
        chat.add(CHANNELS, &colourful);
    }
    assert_eq!(
        chat.spans,
        chat.lines.iter().map(|line| line.spans.len()).sum::<usize>()
    );
    assert!((MAX_SPANS - 128..=MAX_SPANS).contains(&chat.spans), "{}", chat.spans);
    assert_eq!(chat.lines[0].tab, TELLS, "also before coloured lines");

    let mut chat = Chat::default();
    for n in 0..30 {
        chat.add(&format!("tab {n}"), "x");
    }
    chat.add("TAB 1", "x");
    let mut tabs: Vec<_> = chat.lines.iter().map(|line| line.tab.as_str()).collect();
    assert_eq!(tabs.pop(), Some("tab 1"), "one tab for both spellings");
    tabs.sort_unstable();
    tabs.dedup();
    assert_eq!(tabs.len(), MAX_TABS - 2, "own tabs, and Channels for the rest");
}

#[test]
fn the_panel_steps_aside_for_scripts_that_handle_chat() {
    let line = br#"Comm.Channel.Text {"channel":"ooc","talker":"Ada","text":"hi"}"#;
    for register in [
        "id=registerAnonymousEventHandler('gmcp.Comm.Channel.Text',function() end)",
        "id=registerAnonymousEventHandler('gmcp.comm',function() end)",
        "id=registerAnonymousEventHandler('gmcp.communication','onChat')",
        "function onChat() end registerNamedEventHandler('me','chat','gmcp.Comm.Channel','onChat')",
    ] {
        let session = session();
        assert!(listening(&session) && wanted(&session));
        run(&session, register);
        assert!(!listening(&session) && !wanted(&session), "{register}");
        observe(&session, line);
        assert!(shown(&session).is_empty());
        with(&session.lua, |chat| chat.mode = Mode::Always);
        assert!(listening(&session), "the player's choice");
        with(&session.lua, |chat| chat.mode = Mode::Auto);
        run(
            &session,
            "if id then killAnonymousEventHandler(id) else deleteNamedEventHandler('me','chat') end",
        );
        assert!(listening(&session), "back without the script");
    }
    // After Emergency stop the script shows nothing, so the panel does.
    let session = session();
    run(&session, "registerAnonymousEventHandler('gmcp.Comm',function() end)");
    session.profile.automation.borrow_mut().paused = true;
    observe(&session, line);
    assert_eq!(shown(&session).len(), 1);
    session.profile.automation.borrow_mut().paused = false;
    assert!(!listening(&session));

    let session = self::session();
    run(
        &session,
        "for _,e in ipairs{'*','gmcp','gmcp.Char.Vitals','gmcp.Comm.Channel.List','gmcp.comm.quest','sysLoadEvent'} do
           registerAnonymousEventHandler(e,function() end)
         end",
    );
    assert!(listening(&session));
}

#[test]
fn scripts_can_turn_it_off_change_lines_and_add_their_own() {
    let session = session();
    let say = |text: &str| {
        let message = serde_json::json!({"channel":"ooc","talker":"Ada","text":text});
        observe(&session, format!("Comm.Channel.Text {message}").as_bytes());
    };
    run(
        &session,
        "registerAnonymousEventHandler('mistChatMessage',function(_,m)
           assert(m.talker=='Ada' and m.channel=='ooc' and m.tab=='Channels' and m.package=='comm.channel.text')
           assert(m.text=='[ooc] Ada: '..m.message)
           if m.message=='secret' then m.hide=true end
           if m.message=='trade' then m.tab='Market'; m.text='<'..m.message..'>' end
         end)",
    );
    say("hi");
    say("secret");
    say("trade");
    let market = ("Market".to_owned(), "<trade>".to_owned());
    assert_eq!(shown(&session), [("Channels".into(), "[ooc] Ada: hi".into()), market]);
    assert!(session.profile.automation.borrow().errors.is_empty());

    run(
        &session,
        "assert(setConfig('mistChatPanel',false)); assert(getConfig('mistChatPanel')==false)",
    );
    assert!(!wanted(&session));
    say("off");
    assert_eq!(shown(&session).len(), 2);
    run(&session, "setConfig('mistChatPanel',true)");
    with(&session.lua, |chat| chat.mode = Mode::Off);
    assert!(!wanted(&session));
    with(&session.lua, |chat| chat.mode = Mode::Auto);

    // A script that takes the chat over can still use the panel to show it.
    run(
        &session,
        "registerAnonymousEventHandler('gmcp.Comm',function() end)
         assert(mistChatAdd{text='hello',talker='Bob',channel='clan',tab='Clan'})
         assert(mistChatAdd('\\27[31mplain'))
         assert(mistChatAdd{text='hi',talker='Bob',channel='tell'})
         local ok,why=mistChatAdd{talker='Bob'}; assert(ok==false and why:find('text'))
         assert(mistChatAdd(5)==false)",
    );
    assert!(wanted(&session) && !listening(&session));
    assert_eq!(
        shown(&session)[2..],
        [
            ("Clan".into(), "[clan] Bob: hello".into()),
            ("Channels".into(), "plain".into()),
            ("Tells".into(), "[tell] Bob: hi".into())
        ]
    );
}

#[test]
fn the_game_is_asked_once_and_only_for_a_panel_in_use() {
    let asked = |session: &mut Session| {
        session.receive(b"\xff\xfb\xc9").unwrap();
        let output = session.take_output();
        output
            .windows(SUPPORTS.len())
            .filter(|bytes| *bytes == SUPPORTS)
            .count()
    };
    let mut session = session();
    session.connect("localhost", 4000);
    assert_eq!(asked(&mut session), 1);
    assert!(!ask(&session));
    session.connect("localhost", 4000);
    run(&session, "id=registerAnonymousEventHandler('gmcp.Comm',function() end)");
    assert_eq!(asked(&mut session), 0);
    run(&session, "killAnonymousEventHandler(id)");
    assert!(ask(&session), "later, once the script is gone");
    assert!(!ask(&session));

    let mut plain = Session::new("chat", ".".as_ref()).unwrap();
    plain.connect("localhost", 4000);
    assert_eq!(asked(&mut plain), 0, "a host without the panel");
}

#[test]
fn chat_comes_from_the_connection_and_outlives_a_profile_reload() {
    let chat = b"\xff\xfb\xc9\xff\xfa\xc9comm.channel {\"msg\":\"hi\"}\xff\xf0";
    let mut old = session();
    old.connect("localhost", 4000);
    old.receive(chat).unwrap();
    assert_eq!(shown(&old).len(), 1);
    old.mark_remote_echo(true);
    old.receive(b"\xff\xfa\xc9comm.channel {\"msg\":\"hidden\"}\xff\xf0")
        .unwrap();
    assert_eq!(shown(&old).len(), 1, "nothing while a password is asked for");
    old.mark_remote_echo(false);
    let mut new = session();
    with(&new.lua, |chat| chat.mode = Mode::Always);
    run(&new, "assert(mistChatAdd('from a package'))");
    new.resume_connection(&mut old);
    let line = |text: &str| ("Channels".to_owned(), text.to_owned());
    assert_eq!(shown(&new), [line("hi"), line("from a package")]);
    with(&new.lua, |chat| {
        let ids: Vec<_> = chat.lines.iter().map(|line| line.id).collect();
        assert!(chat.mode == Mode::Always && chat.asked && chat.fed);
        assert_eq!(ids, [1, 2]);
    });
}
