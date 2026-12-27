use super::*;
use crate::package_manager::{self, run};
use mud_package::Package;

const RULES: &str = r#"
    permGroup("Combat", "trigger")
    permRegexTrigger("dragon", "Combat", {"^A dragon (.+)$"}, [[send("flee "..matches[2], false)]])
    permRegexTrigger("secret", "", {"^never$"}, [[send("password hunter2", false)]])
    permAlias("travel", "", "^walk (.+)$", [[send("go "..matches[2], false)]])
    permScript("startup", "", [[greeting = "a <b> & ]] .. "\\n" .. [[ c"]])
    permKey("attack", "", 0, 65, [[send("kill", false)]])
    permTimer("tick", "", 3600, [[send("save", false)]])
    enableTimer("tick")
    enableScript("startup")
"#;

fn open(home: &Path) -> Session {
    let mut options = crate::parse(["example.invalid", "1234", "--web"].into_iter().map(Into::into))
        .unwrap()
        .unwrap();
    options.home = home.to_owned();
    let session = Session::new("demo", home).unwrap();
    let mut downloads = crate::downloads::Downloads::new(&session, home, None).unwrap();
    package_manager::load(&session, &options, &mut downloads, &crate::art::Art::new(home)).unwrap();
    session
}

fn author() -> (tempfile::TempDir, Session) {
    let home = tempfile::tempdir().unwrap();
    let session = open(home.path());
    session.lua.load(RULES).exec().unwrap();
    (home, session)
}

const BUTTONS: &str = r#"[
    {"name":"Tools","parent":null,"enabled":true,"source":"","data":{"group":true,"location":3,"vertical":true,"columns":2,"offset":1,"css":"color: red"}},
    {"name":"Travel","parent":0,"enabled":true,"source":"opened=(opened or 0)+1","data":{"group":true,"rotation":2}},
    {"name":"North","parent":1,"enabled":true,"source":"","data":{"down":"north","icon":"N"}},
    {"name":"Guard","parent":0,"enabled":true,"source":"pressed=getButtonState()","data":{"toggle":true,"down":"guard <on> & \"up\"","up":"rest","rotation":1}},
    {"name":"Spare","parent":0,"enabled":false,"source":"","data":{}}
]"#;

fn add_buttons(session: &Session) {
    let state = &session.profile.automation;
    let mut file: Value = serde_json::from_slice(&state.borrow().export_named().unwrap()).unwrap();
    file["buttons"] = serde_json::from_str(BUTTONS).unwrap();
    mud_lua::automation::replace_named(&session.lua, state, file.to_string().as_bytes(), || Ok(())).unwrap();
}

/// Indexes of the named rules.
fn named(session: &Session, names: &[&str]) -> Value {
    let (_, data) = crate::edit_automation::rules(session).unwrap();
    let mut chosen = serde_json::Map::new();
    for (key, _) in SECTIONS {
        let Some(list) = data[key].as_array() else {
            continue; // No buttons.
        };
        let picked: Vec<_> = (0..list.len())
            .filter(|i| names.contains(&list[*i]["name"].as_str().unwrap()))
            .collect();
        chosen.insert(key.into(), json!(picked));
    }
    chosen.into()
}

fn request(session: &Session, rules: Value, change: Value, files: &[(&str, &[u8])]) -> Request {
    let mut spec = json!({
        "revision": crate::edit_automation::rules(session).unwrap().0,
        "name": "My package",
        "rules": rules,
        "files": files.iter().map(|(n, b)| json!({"name": n, "size": b.len()})).collect::<Vec<_>>(),
    });
    spec.as_object_mut()
        .unwrap()
        .extend(change.as_object().unwrap().clone());
    let spec = spec.to_string();
    let mut body = (spec.len() as u32).to_le_bytes().to_vec();
    body.extend(spec.bytes());
    for (_, bytes) in files {
        body.extend(*bytes);
    }
    Request::read(&body).unwrap()
}

fn export(session: &Session, request: Request) -> std::result::Result<Value, String> {
    run(session, package_manager::Request::Export(Box::new(request))).map(|(value, reload)| {
        assert!(!reload);
        value
    })
}

fn bytes(reply: &Value) -> Vec<u8> {
    use base64::Engine;
    let saved = std::fs::read(reply["path"].as_str().unwrap_or_else(|| panic!("{reply}"))).unwrap();
    let copy = base64::engine::general_purpose::STANDARD
        .decode(reply["archive"].as_str().unwrap())
        .unwrap();
    assert_eq!(saved, copy);
    saved
}

fn failure(session: &Session, rules: Value, change: Value, files: &[(&str, &[u8])]) -> String {
    let error = export(session, request(session, rules, change, files)).unwrap_err();
    let folder = Path::new(&session.lua.load("return getMudletHomeDir()").eval::<String>().unwrap()).join(FOLDER);
    assert!(!folder.exists(), "a refused package left something behind");
    error
}

fn install(session: &Session, bytes: Vec<u8>) {
    let review = run(
        session,
        package_manager::Request::Review {
            filename: "My package.mpackage".into(),
            bytes,
        },
    )
    .unwrap()
    .0;
    let install = package_manager::Request::Install {
        sha256: review["candidate"]["sha256"].as_str().unwrap().into(),
        revision: review["revision"].as_str().unwrap().into(),
    };
    assert!(run(session, install).unwrap().1);
}

#[test]
fn a_made_package_works_in_a_fresh_profile() {
    let (_home, session) = author();
    let rules = named(&session, &["Combat", "dragon", "travel", "startup", "attack", "tick"]);
    let description = "Two lines:\nwith [brackets] and \"quotes\"";
    let details = json!({"title": "Dragon help [v2]", "version": "1.2", "author": "Sam", "description": description});
    let reply = export(&session, request(&session, rules, details, &[("sound.wav", b"RIFF")])).unwrap();
    assert_eq!(reply["notes"], json!([]), "{reply}");
    let bytes = bytes(&reply);

    let package = Package::from_bytes(&bytes).unwrap();
    assert_eq!(package.name, "My package");
    for (key, value) in [
        ("title", "Dragon help [v2]"),
        ("version", "1.2"),
        ("author", "Sam"),
        ("description", description),
    ] {
        assert_eq!(package.info.get(key).map(String::as_str), Some(value), "{key}");
    }
    assert_eq!(
        (
            package.triggers.len(),
            package.aliases.len(),
            package.keys.len(),
            package.timers.len()
        ),
        (1, 1, 1, 1)
    );
    let everything = package
        .files
        .values()
        .map(|b| String::from_utf8_lossy(b))
        .collect::<String>();
    assert!(
        !everything.contains("hunter2"),
        "a rule that was not chosen was included"
    );

    let other = tempfile::tempdir().unwrap();
    let fresh = open(other.path());
    install(&fresh, bytes);
    let mut fresh = open(other.path());
    fresh.profile.automation.borrow_mut().connected = true;
    fresh
        .lua
        .load(
            r#"
            assert(greeting == "a <b> & \n c", greeting)
            local file = assert(io.open(getMudletHomeDir().."/My package/sound.wav"))
            assert(file:read("*a") == "RIFF")
        "#,
        )
        .exec()
        .unwrap();
    fresh.take_output();
    fresh.receive(b"A dragon north\r\n").unwrap();
    assert_eq!(fresh.take_output(), b"flee north\r\n");
    fresh.input("walk east").unwrap();
    assert_eq!(fresh.take_output(), b"go east\r\n");
}

// The names are those XMLimport.cpp reads. It reports anything else as unknown.
#[test]
fn the_xml_has_the_structure_mudlet_reads() {
    let (_home, session) = author();
    add_buttons(&session);
    let chosen = [
        "Combat", "dragon", "travel", "startup", "attack", "tick", "Tools", "Travel", "North", "Guard",
    ];
    let rules = named(&session, &chosen);
    let reply = export(&session, request(&session, rules, json!({}), &[])).unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes(&reply))).unwrap();
    let names: Vec<_> = zip.file_names().map(|name| name.unwrap().into_owned()).collect();
    assert_eq!(names, ["config.lua", "My package.xml"]);
    let mut xml = String::new();
    std::io::Read::read_to_string(&mut zip.by_name("My package.xml").unwrap(), &mut xml).unwrap();

    let known: BTreeMap<&str, (&str, &str)> = [
        ("Trigger", ("isActive isFolder isTempTrigger isMultiline isPerlSlashGOption isColorizerTrigger isFilterTrigger isSoundTrigger isColorTrigger isColorTriggerFg isColorTriggerBg", "name script triggerType conditonLineDelta mStayOpen mCommand packageName mFgColor mBgColor mSoundFile colorTriggerFgColor colorTriggerBgColor regexCodeList regexCodePropertyList")),
        ("Timer", ("isActive isFolder isTempTimer isOffsetTimer", "name script command packageName time")),
        ("Alias", ("isActive isFolder", "name packageName script command regex")),
        ("Action", ("isActive isFolder isPushButton isFlatButton useCustomLayout", "name packageName script css commandButtonUp commandButtonDown icon orientation location posX posY mButtonState sizeX sizeY buttonColumn buttonFillerOffset buttonRotation buttonColor")),
        ("Script", ("isActive isFolder", "name packageName script eventHandlerList")),
        ("Key", ("isActive isFolder", "name packageName script command keyCode keyModifier")),
    ]
    .into();
    let mut stack: Vec<String> = Vec::new();
    let mut found = BTreeSet::new();
    for tag in xml.split('<').skip(1) {
        let tag = tag.split('>').next().unwrap();
        if tag.starts_with(['?', '!']) {
            continue;
        }
        if let Some(name) = tag.strip_prefix('/') {
            assert_eq!(stack.pop().as_deref(), Some(name));
            continue;
        }
        let name = tag.split([' ', '/']).next().unwrap();
        let kind = name.trim_end_matches("Group");
        match stack.len() {
            0 => assert_eq!(tag, "MudletPackage version=\"1.001\""),
            1 => assert!(known.contains_key(name.strip_suffix("Package").unwrap()), "{name}"),
            _ if known.contains_key(kind) => {
                let parent = stack.last().unwrap();
                assert!(*parent == format!("{kind}Package") || parent.trim_end_matches("Group") == kind);
                for attribute in tag.split_whitespace().skip(1) {
                    let (key, value) = attribute.split_once('=').unwrap();
                    assert!(known[kind].0.split(' ').any(|k| k == key), "{name} {key}");
                    assert!(matches!(value, "\"yes\"" | "\"no\""));
                }
                found.insert(name.to_owned());
            }
            _ => {
                let parent = stack.last().unwrap().trim_end_matches("Group");
                if let Some((_, fields)) = known.get(parent) {
                    assert!(fields.split(' ').any(|k| k == name), "{parent} {name}");
                } else {
                    assert!(parent.ends_with("List") && matches!(name, "string" | "integer"));
                }
            }
        }
        if !tag.ends_with('/') {
            stack.push(name.to_owned());
        }
    }
    assert!(stack.is_empty());
    let found: Vec<_> = found.iter().map(String::as_str).collect();
    assert_eq!(
        found,
        [
            "Action",
            "ActionGroup",
            "Alias",
            "Key",
            "Script",
            "Timer",
            "Trigger",
            "TriggerGroup"
        ]
    );
}

#[test]
fn an_existing_file_is_replaced_only_after_asking() {
    let (_home, session) = author();
    let first = export(
        &session,
        request(&session, named(&session, &["travel"]), json!({}), &[]),
    )
    .unwrap();
    let before = bytes(&first);
    let again = |replace: bool| {
        let rules = named(&session, &["attack"]);
        export(&session, request(&session, rules, json!({"replace": replace}), &[])).unwrap()
    };
    assert_eq!(again(false), json!({"exists": "My package.mpackage"}));
    assert_eq!(std::fs::read(first["path"].as_str().unwrap()).unwrap(), before);
    assert_ne!(bytes(&again(true)), before);
}

#[cfg(unix)]
#[test]
fn a_link_never_moves_the_file_elsewhere() {
    let (home, session) = author();
    let away = tempfile::tempdir().unwrap();
    let make = || {
        export(
            &session,
            request(&session, named(&session, &["travel"]), json!({"replace": true}), &[]),
        )
    };
    std::os::unix::fs::symlink(away.path(), home.path().join(FOLDER)).unwrap();
    assert!(make().is_err());
    std::fs::remove_file(home.path().join(FOLDER)).unwrap();
    std::fs::create_dir(home.path().join(FOLDER)).unwrap();
    let target = away.path().join("target");
    std::fs::write(&target, "keep").unwrap();
    std::os::unix::fs::symlink(&target, home.path().join(FOLDER).join("My package.mpackage")).unwrap();
    assert!(make().is_err());
    assert_eq!(std::fs::read_dir(away.path()).unwrap().count(), 1);
    assert_eq!(std::fs::read(&target).unwrap(), b"keep");
}

#[test]
fn private_and_clashing_files_are_refused() {
    let (_home, session) = author();
    let rules = || named(&session, &["travel"]);
    for name in [
        "known_hosts",
        "mist-automation.json",
        "Mist-Login.JSON",
        "id_ed25519",
        "today.log",
        "key.pem",
        ".env",
    ] {
        let error = failure(&session, rules(), json!({}), &[(name, b"x")]);
        assert!(error.contains(name), "{error}");
    }
    for name in [
        "config.lua",
        "Other.XML",
        "old.trigger",
        "../up.png",
        "a/b.png",
        "C:\\x.png",
    ] {
        failure(&session, rules(), json!({}), &[(name, b"x")]);
    }
    let error = failure(&session, rules(), json!({}), &[("a.png", b"x"), ("A.png", b"y")]);
    assert!(error.contains("Two files"), "{error}");
}

#[test]
fn the_reviewed_rules_are_the_saved_rules() {
    let (_home, session) = author();
    // A child without its group.
    let error = failure(&session, named(&session, &["dragon"]), json!({}), &[]);
    assert!(error.contains("group"), "{error}");
    failure(&session, json!({"aliases": [99]}), json!({}), &[]);
    failure(&session, json!({"stopwatches": [0]}), json!({}), &[]);
    let error = failure(&session, json!({}), json!({}), &[]);
    assert!(error.contains("at least one"), "{error}");
    // Changed after the player looked.
    let old = request(&session, named(&session, &["travel"]), json!({}), &[]);
    session.lua.load(r#"permAlias("new", "", "^new$", "")"#).exec().unwrap();
    assert!(export(&session, old).unwrap_err().contains("changed"));
}

#[test]
fn names_and_details_are_checked() {
    let (_home, session) = author();
    for change in [
        json!({"name": ""}),
        json!({"name": "../up"}),
        json!({"name": "a/b"}),
        json!({"name": ".hidden"}),
        json!({"name": "a\nb"}),
        json!({"title": "a\nb"}),
        json!({"author": "x".repeat(201)}),
        json!({"description": "\u{1}"}),
    ] {
        failure(&session, named(&session, &["travel"]), change, &[]);
    }
    let mut rules = named(&session, &["travel"]);
    rules["logins"] = json!([0]);
    failure(&session, rules, json!({}), &[]);
}

#[test]
fn an_icon_is_stored_where_mudlet_looks() {
    let (_home, session) = author();
    let make = |icon: &str| {
        let rules = named(&session, &["travel"]);
        let mut request = request(&session, rules, json!({}), &[]);
        request.icon = Some((icon.into(), b"image".to_vec()));
        export(&session, request)
    };
    assert!(make("script.lua").is_err());
    let package = Package::from_bytes(&bytes(&make("me.png").unwrap())).unwrap();
    assert_eq!(package.info["icon"], "me.png");
    assert_eq!(package.files[".mudlet/Icon/me.png"], b"image");
}

#[test]
fn one_time_timers_are_saved_off_and_said_so() {
    let (home, _) = author();
    let rule = json!({"name": "later", "parent": null, "enabled": true, "source": "send('x')", "data": {"once": 5000}});
    let session = open(home.path());
    let data = json!({"triggers": [], "aliases": [], "scripts": [], "keys": [], "timers": [rule]});
    let rules = json!({"timers": [0]});
    let (_, bytes, notes) = build(&request(&session, rules, json!({}), &[]), &data).unwrap();
    assert!(notes[0].contains("later"), "{notes:?}");
    assert!(Package::from_bytes(&bytes).unwrap().timers.is_empty());
}

#[test]
fn damaged_requests_are_refused() {
    let spec = br#"{"revision":"r","name":"n","rules":{},"files":[{"name":"a","size":3}]}"#;
    let body = |len: u32, tail: &[u8]| [&len.to_le_bytes(), &spec[..], tail].concat();
    let len = spec.len() as u32;
    assert!(Request::read(&body(len, b"abc")).is_ok());
    for bad in [
        body(len, b"ab"),
        body(len, b"abcd"),
        body(u32::MAX, b"abc"),
        body(len + 9, b"abc"),
        vec![1],
    ] {
        assert!(Request::read(&bad).is_err());
    }
}

#[test]
fn awkward_values_survive_config_lua() {
    let (_home, session) = author();
    for text in ["]]", "a]", "[[x", "back\\slash \"q\" ]]\nline", "it's = [fine]"] {
        let rules = named(&session, &["travel"]);
        let details = json!({"description": text, "replace": true});
        let reply = export(&session, request(&session, rules, details, &[])).unwrap();
        let package = Package::from_bytes(&bytes(&reply)).unwrap();
        assert_eq!(package.info["description"], text);
        assert_eq!(package.info["mpackage"], "My package");
        let config = String::from_utf8(package.files["config.lua"].clone()).unwrap();
        let value: String = mlua::Lua::new()
            .load(format!("{config}\nreturn description"))
            .eval()
            .unwrap();
        assert_eq!(value, text);
    }
}

#[test]
fn a_switched_off_rule_is_pointed_out() {
    let (_home, session) = author();
    session.lua.load(r#"disableAlias("travel")"#).exec().unwrap();
    let reply = export(
        &session,
        request(&session, named(&session, &["travel"]), json!({}), &[]),
    )
    .unwrap();
    assert!(reply["notes"][0].as_str().unwrap().contains("switched off"), "{reply}");
}

#[test]
fn buttons_survive_a_made_package() {
    let (_home, session) = author();
    add_buttons(&session);
    let check = |package: &Package| {
        let b = &package.buttons;
        let names: Vec<_> = b.iter().map(|b| (b.name.as_str(), b.parent, b.group)).collect();
        assert_eq!(
            names[..4],
            [
                ("Tools", None, true),
                ("Travel", Some(0), true),
                ("North", Some(1), false),
                ("Guard", Some(0), false)
            ]
        );
        assert_eq!(
            (b[0].location, b[0].vertical, b[0].columns, b[0].offset),
            (3, true, 2, 1)
        );
        assert_eq!(
            (b[0].css.as_str(), b[1].rotation, b[1].code.as_str()),
            ("color: red", 2, "opened=(opened or 0)+1")
        );
        assert_eq!((b[3].down.as_str(), b[3].up.as_str()), ("guard <on> & \"up\"", "rest"));
        assert!(b[3].toggle && !b[3].checked && b[3].rotation == 1 && !b[2].toggle);
    };
    let rules = named(&session, &["Tools", "Travel", "North", "Guard"]);
    let reply = export(&session, request(&session, rules, json!({}), &[])).unwrap();
    let bytes = bytes(&reply);
    check(&Package::from_bytes(&bytes).unwrap());

    let home = tempfile::tempdir().unwrap();
    install(&open(home.path()), bytes);
    let fresh = open(home.path());
    let views = serde_json::to_value(fresh.profile.automation.borrow().button_views()).unwrap();
    assert_eq!(views.as_array().unwrap().len(), 4, "{views}");
    assert_eq!(views[1]["script"], true);
    assert_eq!(views[0]["columns"], 2);
}
