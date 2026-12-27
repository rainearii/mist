//! Trusted portable settings and permanent Lua actions. Snapshots never
//! select an endpoint, change CLI permissions or load external scripts.
#[path = "snapshot_format.rs"]
mod format;
#[path = "profile_xml.rs"]
mod xml;
pub(crate) use format::review;
use format::{checked_snapshot, Snapshot};
pub(crate) use xml::rules;

use crate::{storage::Storage, Result, Session};
use mlua::{Function, Lua, LuaSerdeExt};
use mud_lua::{ret, warn, Args, Registrar, Ret};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    path::{Path, PathBuf},
    rc::Rc,
};

impl review::Scope {
    pub fn includes_rules(&self) -> bool {
        review::CATEGORIES[1..].iter().any(|key| self.includes(key))
    }
}

struct State {
    home: PathBuf,
    profile: mud_lua::profile::Profile,
}

fn snapshot(state: &State) -> Result<Snapshot> {
    let console = {
        let windows = state.profile.windows.borrow();
        let main = &windows.main;
        review::ConsoleSettings {
            family: main.font_family.clone(),
            points: main.font_size,
            borders: windows.borders,
            border_color: windows.border_color,
            wrap: windows.chosen_wrap(),
            indent: main.buffer.wrap_indent,
            hanging_indent: main.buffer.wrap_hanging_indent,
        }
    };
    console.validate()?;
    Ok(Snapshot {
        version: 1,
        console: Some(console),
        config: state.profile.config.borrow().snapshot(),
        automation: serde_json::from_slice(&state.profile.automation.borrow().export_named()?)?,
    })
}

fn save_json(file: &Path, snapshot: &Snapshot) -> Result<()> {
    let mut storage = Storage::open(file)?;
    if let Some(existing) = storage.contents() {
        if !matches!(
            serde_json::from_slice::<Snapshot>(existing),
            Ok(Snapshot { version: 1, .. })
        ) {
            return Err("refusing to replace a file that is not a supported profile snapshot".into());
        }
    }
    storage.save(&serde_json::to_vec_pretty(snapshot)?)?;
    Ok(())
}

fn save(lua: &Lua, state: &State, folder: &str, name: Option<&str>) -> Result<PathBuf> {
    // Keep Mist's existing named snapshot shorthand. A folder or an
    // explicit XML suffix selects Mudlet; the default save produces both.
    let json = name.is_some_and(|n| {
        let ext = Path::new(n).extension();
        ext.is_some_and(|x| x.eq_ignore_ascii_case("json")) || (folder.is_empty() && ext.is_none())
    });
    let stamp = xml::timestamp();
    let file = xml::destination(&state.home, folder, name.unwrap_or(&stamp), !json)?;
    let snapshot = snapshot(state)?;
    if json {
        save_json(&file, &snapshot)?;
    } else {
        let mut storage = Storage::open_xml(&file)?;
        let xml = xml::encode(lua, state, &snapshot)?;
        let header = xml.split_once("<HostPackage>").ok_or("missing profile header")?.0;
        if storage.contents().is_some_and(|bytes| {
            !bytes.starts_with(header.as_bytes()) || !bytes[header.len()..].starts_with(b"<HostPackage>")
        }) {
            return Err("refusing to replace an unrelated XML file".into());
        }
        if folder.is_empty() && name.is_none() {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            let copy = xml::destination(&state.home, "", &format!("profile-{}.json", now.as_nanos()), false)?;
            save_json(&copy, &snapshot)?;
        }
        storage.save(xml.as_bytes())?;
    }
    Ok(file)
}

// Script-chosen destinations are confined to the active profile so a
// package cannot overwrite files belonging to other profiles or programs.
fn save_profile(lua: &Lua, state: &mut State, a: &Args) -> Ret {
    let folder = if a.is_none_or_nil(1) {
        String::new()
    } else {
        a.string_optional(1, "folder")?
    };
    let name = if a.is_none_or_nil(2) {
        None
    } else {
        Some(a.string(2, "file name")?)
    };
    match save(lua, state, &folder, name.as_deref()) {
        Ok(file) => ret(lua, (true, mud_core::script_path(&file))),
        Err(e) => warn(lua, e.to_string()),
    }
}

/// Fails on the first setting that is unknown or refused.
pub fn restore_settings(s: &Session, settings: BTreeMap<String, serde_json::Value>) -> Result<()> {
    // Apply only at startup before any user handlers or globals exist.
    let set: Function = s.lua.globals().get("setConfig")?;
    for (key, value) in settings {
        if value.is_null() || value.is_object() || value.is_array() {
            return Err(format!("invalid setting {key}").into());
        }
        let (ok, reason): (bool, Option<String>) = set.call((key.as_str(), s.lua.to_value(&value)?))?;
        if !ok {
            return Err(format!("invalid setting {key}: {}", reason.unwrap_or_default()).into());
        }
    }
    Ok(())
}

pub fn register(
    s: &Session,
    home: &Path,
    source: Option<&Path>,
    scope: &review::Scope,
    baseline: Option<&[u8]>,
) -> Result<()> {
    if let Some(source) = source {
        let storage = Storage::open(source)?;
        let snapshot = checked_snapshot(
            storage.contents().ok_or("profile snapshot not found")?,
            std::env::var_os(review::REVISION_ENV).as_deref(),
        )?;
        scope.validate()?;
        if scope.includes("settings") {
            restore_settings(s, snapshot.config)?;
            if let Some(console) = snapshot.console {
                // Validate family against the destination's installed fonts. A missing
                // font leaves the destination default intact on a different machine.
                let font: Function = s.lua.globals().get("setFont")?;
                let _: Option<bool> = font.call(("main", console.family))?;
                let mut windows = s.profile.windows.borrow_mut();
                windows.main.font_size = console.points;
                windows.borders = console.borders;
                windows.border_color = console.border_color;
                windows.main.buffer.wrap_at = console.wrap;
                // The default is what a snapshot holds when nothing was chosen.
                windows.wrap_fixed = console.wrap != mud_core::console::DEFAULT_WRAP_AT;
                windows.main.buffer.wrap_indent = console.indent;
                windows.main.buffer.wrap_hanging_indent = console.hanging_indent;
            }
        }
        if scope.includes_rules() {
            let mut rules = snapshot.automation;
            if rules["version"] != 1 {
                return Err("unsupported snapshot automation version".into());
            }
            if !scope.replaces_all_rules() {
                let mut normal = match baseline {
                    Some(bytes) => serde_json::from_slice::<serde_json::Value>(bytes)?,
                    None => serde_json::json!({"version":1}),
                };
                if normal["version"] != 1 {
                    return Err("unsupported profile automation version".into());
                }
                // Parent indices are local to a category. Always move its entire tree.
                for &key in &review::CATEGORIES[1..] {
                    if !scope.includes(key) {
                        rules[key] = normal
                            .as_object_mut()
                            .unwrap()
                            .remove(key)
                            .unwrap_or_else(|| serde_json::json!([]));
                    }
                }
            }
            s.profile
                .automation
                .borrow_mut()
                .import_named(&s.lua, &serde_json::to_vec(&rules)?)?;
        }
    }
    let state = Rc::new(RefCell::new(State {
        home: std::path::absolute(home)?,
        profile: s.profile.clone(),
    }));
    Registrar::new(&s.lua)?.add("saveProfile", &state, save_profile)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restored_osc_permissions_apply_before_the_first_packet() {
        let dir = tempfile::tempdir().unwrap();
        let source = Session::new("source", dir.path()).unwrap();
        register(&source, dir.path(), None, &review::Scope::default(), None).unwrap();
        source
            .lua
            .load("assert(setConfig('enableOSC8Hyperlinks',false)); assert(setConfig('serverMayRedefineColors',true)); assert(saveProfile(nil,'osc.json'))")
            .exec()
            .unwrap();
        let file = dir.path().join("snapshots/osc.json");
        let target = Session::new("restored", dir.path()).unwrap();
        let scope = review::Scope(vec!["settings".into()]);
        register(&target, dir.path(), Some(&file), &scope, None).unwrap();
        let mut windows = target.profile.windows.borrow_mut();
        let b = &mut windows.main.buffer;
        b.feed(b"\x1b]P1010203\x07\x1b]8;;https://example.org/\x07link\n", true);
        assert_eq!(b.palette.ansi[1], mud_core::Color::rgb(1, 2, 3));
        assert_eq!(b.lines[0].format[0].uri_hint, 0);
    }

    #[test]
    fn restore_requires_the_reviewed_contents_when_launched_with_a_revision() {
        let original = br#"{"version":1,"config":{},"automation":{}}"#;
        let changed = br#"{"version":1,"config":{"enableGMCP":false},"automation":{}}"#;
        let revision = review::revision(original);
        assert!(checked_snapshot(original, Some(revision.as_ref())).is_ok());
        assert!(checked_snapshot(changed, Some(revision.as_ref())).is_err());
        assert!(checked_snapshot(changed, None).is_ok());
    }

    #[test]
    fn a_wrap_that_follows_the_window_is_not_saved() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new("demo", dir.path()).unwrap();
        register(&session, dir.path(), None, &review::Scope::default(), None).unwrap();
        session.fit_window(175, 40);
        session.lua.load(r#"assert(saveProfile(nil, "fit"))"#).exec().unwrap();
        let file = dir.path().join("snapshots/fit.json");
        let mut restored = Session::new("demo", dir.path()).unwrap();
        register(&restored, dir.path(), Some(&file), &review::Scope::default(), None).unwrap();
        assert_eq!(restored.profile.windows.borrow().main.buffer.wrap_at, 100);
        restored.fit_window(160, 40);
        assert_eq!(restored.profile.windows.borrow().main.buffer.wrap_at, 160);
    }

    #[test]
    fn console_snapshot_is_bounded_and_scoped_to_settings() {
        let dir = tempfile::tempdir().unwrap();
        let session = Session::new("demo", dir.path()).unwrap();
        register(&session, dir.path(), None, &review::Scope::default(), None).unwrap();
        session
            .lua
            .load(
                r#"
            assert(setProfileStyleSheet("TTextEdit { font-family: serif; font-size: 28pt; }"))
            assert(setFont("monospace"))
            assert(setFontSize(21))
            assert(getFontSize() == 28)
            assert(setBorderSizes(1,2,3,4))
            assert(setBorderColor(5,6,7))
            assert(setWindowWrap("main", 86))
            assert(setWindowWrapIndent("main", 8))
            assert(setWindowWrapHangingIndent("main", 6))
            echo("private transcript")
            assert(saveProfile(nil, "console"))
        "#,
            )
            .exec()
            .unwrap();
        let file = dir.path().join("snapshots/console.json");
        let json = std::fs::read_to_string(&file).unwrap();
        assert!(!json.contains("private transcript"));
        for key in ["scripts", "settings"] {
            let restored = Session::new("demo", dir.path()).unwrap();
            let scope = review::Scope(vec![key.into()]);
            register(&restored, dir.path(), Some(&file), &scope, None).unwrap();
            let w = restored.profile.windows.borrow();
            if key == "settings" {
                assert_eq!(w.main.font_family, "monospace");
                assert_eq!(w.main.font_size, 21);
                assert_eq!(w.borders, [1, 2, 3, 4]);
                assert_eq!(w.border_color, Some([5, 6, 7]));
                assert_eq!(w.main.buffer.wrap_at, 86);
                assert!(w.wrap_fixed);
                assert_eq!(w.main.buffer.wrap_indent, 8);
                assert_eq!(w.main.buffer.wrap_hanging_indent, 6);
            } else {
                assert_ne!(w.main.font_size, 21);
                assert_ne!(w.borders, [1, 2, 3, 4]);
            }
        }
        let mut doc: serde_json::Value = serde_json::from_str(&json).unwrap();
        for (field, value) in [
            ("family", serde_json::json!("bad\nfont")),
            ("wrap", 0.into()),
            ("indent", 4097.into()),
            ("points", 1001.into()),
        ] {
            let old = doc["console"][field].take();
            doc["console"][field] = value;
            assert!(checked_snapshot(&serde_json::to_vec(&doc).unwrap(), None).is_err());
            doc["console"][field] = old;
        }
    }

    #[test]
    fn round_trip_and_reject_foreign_files() {
        let dir = tempfile::tempdir().unwrap();
        let session = Session::new("demo", dir.path()).unwrap();
        register(&session, dir.path(), None, &review::Scope::default(), None).unwrap();
        let file: String = session
            .lua
            .load(
                r#"
            assert(setConfig("showSentText","always"))
            assert(setConfig("mapExitSize",1.25))
            assert(setConfig("commandSeparator","~~"))
            assert(setConfig("enableGMCP",false))
            permAlias("travel","","^walk$","send('north')")
            assert(not saveProfile(nil,"../escape"))
            assert(saveProfile(nil,"named.xml"))
            local ok,file=saveProfile(nil,"test")
            assert(ok and file:match("test%.json$"))
            return file
        "#,
            )
            .eval()
            .unwrap();
        let xml = std::fs::read(dir.path().join("current/named.xml")).unwrap();
        let pkg = mud_package::Package::from_xml("named", &xml).unwrap();
        assert_eq!(pkg.aliases[0].name, "travel");
        assert_eq!(pkg.aliases[0].regex, "^walk$");
        let restored = Session::new("new", dir.path()).unwrap();
        register(
            &restored,
            dir.path(),
            Some(Path::new(&file)),
            &review::Scope::default(),
            None,
        )
        .unwrap();
        restored
            .lua
            .load(
                r#"
            assert(getConfig("showSentText",true)=="always")
            assert(getConfig("mapExitSize")==1.25 and getCommandSeparator()=="~~")
            assert(getConfig("enableGMCP")==false)
            assert(exists("travel","alias")==1)
            assert(saveProfile(nil,"test"))
        "#,
            )
            .exec()
            .unwrap();
        std::fs::write(&file, "unrelated").unwrap();
        restored.lua.load("assert(not saveProfile(nil,'test'))").exec().unwrap();
        assert_eq!(std::fs::read_to_string(file).unwrap(), "unrelated");
    }
    #[test]
    fn restore_only_selected_categories_without_mixing_parents_or_executing_scripts() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("snapshot.json");
        let snapshot = serde_json::json!({"version":1,"config":{"commandSeparator":"~~"},"automation":{
            "version":1,"aliases":[{"name":"Travel","enabled":true,"source":"","data":null},
            {"name":"walk","parent":0,"enabled":true,"source":"send('n')","data":"^walk$"}],
            "scripts":[{"name":"unwanted","enabled":true,"source":"error('do not load')","data":null}],
            "timers":[],"triggers":[] }});
        std::fs::write(&file, snapshot.to_string()).unwrap();
        let normal =
            serde_json::json!({"version":1,"aliases":[{"name":"old","enabled":true,"source":"","data":"^old$"}],
            "scripts":[{"name":"usual","enabled":true,"source":"usual=true","data":null}],
            "timers":[],"triggers":[]})
            .to_string();
        for (keys, alias_count, scripts, settings) in [
            (vec!["aliases"], 2, 1, false),
            (vec!["scripts", "settings"], 1, 1, true),
            (vec!["triggers", "timers", "keys", "stopwatches"], 1, 1, false),
            (vec!["settings"], 0, 0, true),
        ] {
            let s = Session::new("demo", dir.path()).unwrap();
            let scope = review::Scope(keys.iter().map(|s| s.to_string()).collect());
            register(&s, dir.path(), Some(&file), &scope, Some(normal.as_bytes())).unwrap();
            let data: serde_json::Value =
                serde_json::from_slice(&s.profile.automation.borrow().export_named().unwrap()).unwrap();
            assert_eq!(data["aliases"].as_array().unwrap().len(), alias_count);
            if alias_count == 2 {
                assert_eq!(data["aliases"][1]["parent"], 0);
            }
            if scripts > 0 {
                assert_eq!(
                    data["scripts"][0]["name"],
                    if keys.contains(&"scripts") { "unwanted" } else { "usual" }
                );
            } else {
                assert!(data["scripts"].is_null());
            }
            assert_eq!(
                s.lua.load("return getCommandSeparator()=='~~'").eval::<bool>().unwrap(),
                settings
            );
            assert!(s.lua.load("return usual==nil").eval::<bool>().unwrap());
        }
        for invalid in [vec![], vec!["settings".to_owned(); 2], vec!["invented".to_owned()]] {
            assert!(review::Scope(invalid).validate().is_err());
        }
    }

    /// The launcher's tests review the same file.
    #[test]
    fn every_category_is_restored_alone_or_kept_from_the_profile() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/every-category.json");
        let written: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        let written = written["automation"].as_object().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let restore = |scope: review::Scope, baseline: Option<&[u8]>| -> serde_json::Value {
            let s = Session::new("demo", dir.path()).unwrap();
            register(&s, dir.path(), Some(&file), &scope, baseline).unwrap();
            let saved = s.profile.automation.borrow().export_named().unwrap();
            serde_json::from_slice(&saved).unwrap()
        };
        let saved = restore(review::Scope::default(), None);
        assert_eq!(saved.as_object().unwrap(), written, "the fixture is what Mist writes");
        let mut keys: Vec<_> = review::CATEGORIES[1..].to_vec();
        keys.push("version");
        keys.sort_unstable();
        assert!(
            written.keys().eq(keys),
            "a category is missing in CATEGORIES or the fixture"
        );

        let renamed = saved.to_string().replace("\"name\":\"", "\"name\":\"usual ");
        for &chosen in &review::CATEGORIES[1..] {
            let mixed = restore(review::Scope(vec![chosen.into()]), Some(renamed.as_bytes()));
            for &key in &review::CATEGORIES[1..] {
                let name = mixed[key][0]["name"].as_str().unwrap();
                assert_eq!(
                    name.starts_with("usual "),
                    key != chosen,
                    "{key} with only {chosen} chosen"
                );
            }
        }
    }
}
