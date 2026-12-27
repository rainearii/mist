//! Translate the portable Mist snapshot into Mudlet's profile format.
//! Only explicitly mapped settings and user-defined rules enter the export.
use super::{Result, Snapshot, State};
use mlua::Lua;
use mud_package::profile::{Host, Item, Kind, Profile, Variable, Variables};
use serde_json::Value;
use std::{
    collections::HashSet,
    fs,
    path::{Component, Path, PathBuf},
};

pub(super) fn timestamp() -> String {
    let zone = jiff::tz::TimeZone::try_system().unwrap_or(jiff::tz::TimeZone::UTC);
    let now = jiff::Timestamp::now().to_zoned_datetime(zone);
    format!(
        "{:04}-{:02}-{:02}#{:02}-{:02}-{:02}",
        now.year(),
        now.month(),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    )
}

// Walk components in order. Canonicalizing the final path alone would
// allow a symlink followed by ".." to redirect the write.
pub(super) fn destination(home: &Path, folder: &str, name: &str, xml: bool) -> Result<PathBuf> {
    let file = Path::new(name);
    let base = if file.is_absolute() {
        if !folder.is_empty() {
            return Err("cannot combine an absolute path with a folder".into());
        }
        file.parent().ok_or("invalid filename")?.to_owned()
    } else {
        if file.file_name() != Some(file.as_os_str()) {
            return Err("provide the folder separately from the filename".into());
        }
        if folder.is_empty() {
            home.join(if xml { "current" } else { "snapshots" })
        } else {
            home.join(folder)
        }
    };
    let leaf = file.file_name().ok_or("invalid filename")?;
    let parts = base
        .strip_prefix(home)
        .map_err(|_| "save must stay within the profile")?;
    let mut dir = home.to_owned();
    fs::create_dir_all(home)?;
    if !home.symlink_metadata()?.is_dir() {
        return Err("expected a profile directory".into());
    }
    for part in parts.components() {
        match part {
            Component::Normal(n) => dir.push(n),
            Component::CurDir => continue,
            Component::ParentDir if dir != home => {
                dir.pop();
                continue;
            }
            _ => return Err("save must stay within the profile".into()),
        }
        match dir.symlink_metadata() {
            Ok(m) if m.is_dir() => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => fs::create_dir(&dir)?,
            _ => return Err("profile folder must not be a link or file".into()),
        }
    }
    let mut path = dir.join(leaf);
    let ext = if xml { "xml" } else { "json" };
    if !path.extension().is_some_and(|v| v.eq_ignore_ascii_case(ext)) {
        path.as_mut_os_string().push(format!(".{ext}"));
    }
    Ok(path)
}

fn host(state: &State, snapshot: &Snapshot) -> Host {
    let mut h = Host::default();
    let out = &mut h.0;
    let config = &snapshot.config;
    for (key, tag) in [
        ("autoClearInputLine", "autoClearCommandLineAfterSend"),
        ("highlightHistory", "HighlightHistory"),
        ("fixUnnecessaryLinebreaks", "USE_IRE_DRIVER_BUGFIX"),
        ("inputLineStrictUnixEndings", "mUSE_UNIX_EOL"),
        ("echoLuaErrors", "mEchoLuaErrors"),
        ("logInHTML", "mRawStreamDump"),
        ("logTimestamps", "mIsLoggingTimestamps"),
        ("alertOnNewData", "mAlertOnNewData"),
        ("specialForceCompressionOff", "mFORCE_NO_COMPRESSION"),
        ("specialForceGAOff", "mFORCE_GA_OFF"),
        ("undoServerWrap", "mUndoServerWrap"),
        ("acceptServerGUI", "mAcceptServerGUI"),
        ("acceptServerMedia", "mAcceptServerMedia"),
        ("mapShowGrid", "mMapperShowGrid"),
        ("mapStitchAreas", "mMapperStitchAreas"),
        ("mapDeletedRoomExitsAsStubs", "mMapperDeletedRoomExitsAsStubs"),
        ("mapShowRoomBorders", "mMapperShowRoomBorders"),
        ("mapShowSpecialExitMarkers", "mMapperShowSpecialExitMarkers"),
        ("versionInTTYPE", "mVersionInTTYPE"),
        ("promptForVersionInTTYPE", "mPromptedForVersionInTTYPE"),
        ("specialForceMXPProcessorOn", "mForceMXPProcessorOn"),
        ("promptForMXPProcessorOn", "mPromptedForMXPProcessorOn"),
        ("mapRoundRooms", "mBubbleMode"),
        ("showRoomIdsOnMap", "mShowRoomIDs"),
        ("mapperPanelVisible", "mShowPanel"),
        ("show3dMapView", "mShow3DView"),
        ("editorAutoComplete", "mEditorAutoComplete"),
        ("askTlsAvailable", "mAskTlsAvailable"),
        ("serverMayRedefineColors", "mServerMayRedefineColors"),
        ("compactInputLine", "CompactInputLine"),
        ("mapLargeAreaExitArrows", "Large2DMapAreaExitArrows"),
        ("mapRoomSize", "mRoomSize"),
        ("mapExitSize", "mLineSize"),
        ("mapRoomBorderSize", "mRoomBorderSize"),
        ("commandSeparator", "mCommandSeparator"),
        ("commandLineHistorySaveSize", "CommandLineHistorySaveSize"),
    ]
    .into_iter()
    .chain(
        [
            "lazyCaptureGlobals",
            "announceIncomingText",
            "advertiseScreenReader",
            "accessibleLabels",
            "enableOSC8Hyperlinks",
            "f3SearchEnabled",
            "enableClosedCaption",
            "mapStyle",
            "undoServerWrapWidth",
            "consoleBufferSize",
            "useMaxConsoleBufferSize",
        ]
        .into_iter()
        .map(|key| (key, key)),
    ) {
        if let Some(value) = config.get(key) {
            let text = match value {
                Value::Bool(true) => "yes".into(),
                Value::Bool(false) => "no".into(),
                Value::String(s) => s.clone(),
                _ => value.to_string(),
            };
            out.insert(tag.into(), text);
        }
    }
    for proto in [
        "GMCP",
        "MSSP",
        "MSDP",
        "MSP",
        "MTTS",
        "MNES",
        "MXP",
        "NAWS",
        "CHARSET",
        "NEWENVIRON",
    ] {
        if let Some(value) = config.get(&format!("enable{proto}")).and_then(Value::as_bool) {
            out.insert(format!("mEnable{proto}"), if value { "yes" } else { "no" }.into());
        }
    }
    let string = |key: &str| config.get(key).and_then(Value::as_str).unwrap_or_default();
    let echo = match string("showSentText") {
        "never" => "0",
        "always" => "2",
        _ => "1",
    };
    out.insert("commandEchoMode".into(), echo.into());
    out.insert("printCommand".into(), if echo == "0" { "no" } else { "yes" }.into());
    out.insert(
        "AmbigousWidthGlyphsToBeWide".into(),
        match string("ambiguousEAsianWidthCharacters") {
            "wide" => "yes",
            "narrow" => "no",
            _ => "auto",
        }
        .into(),
    );
    out.insert(
        "caretShortcut".into(),
        match string("caretShortcut") {
            "tab" => "Tab",
            "ctrltab" => "CtrlTab",
            "f6" => "F6",
            _ => "None",
        }
        .into(),
    );
    out.insert(
        "ControlCharacterHandling".into(),
        match string("controlCharacterHandling") {
            "oem" => "2",
            "picture" => "1",
            _ => "0",
        }
        .into(),
    );
    out.insert("name".into(), state.profile.map.borrow().profile_name.clone());
    if let Some(c) = &snapshot.console {
        for (tag, value) in [
            "borderTopHeight",
            "borderRightWidth",
            "borderBottomHeight",
            "borderLeftWidth",
        ]
        .into_iter()
        .zip(c.borders)
        {
            out.insert(tag.into(), value.to_string());
        }
        out.insert("wrapAt".into(), c.wrap.to_string());
        out.insert("wrapIndentCount".into(), c.indent.to_string());
        out.insert("wrapHangingIndentCount".into(), c.hanging_indent.to_string());
        out.insert(
            "mDisplayFont".into(),
            format!("{},{},-1,5,400,0,0,0,0,0", c.family, c.points),
        );
    }
    let windows = state.profile.windows.borrow();
    let palette = &windows.main.buffer.palette;
    out.insert("mFgColor".into(), palette.fg.hex_rgb());
    out.insert("mBgColor".into(), palette.bg.hex_rgb());
    for (index, name) in ["Black", "Red", "Green", "Yellow", "Blue", "Magenta", "Cyan", "White"]
        .iter()
        .enumerate()
    {
        out.insert(format!("m{name}"), palette.ansi[index].hex_rgb());
        out.insert(format!("mLight{name}"), palette.ansi[index + 8].hex_rgb());
    }
    h
}

fn pattern(value: &Value) -> Result<(String, u8)> {
    if value == "prompt" {
        return Ok((String::new(), 7));
    }
    for (key, kind) in [
        ("substring", 0),
        ("regex", 1),
        ("begin", 2),
        ("exact", 3),
        ("lua_condition", 4),
    ] {
        if let Some(s) = value[key].as_str() {
            return Ok((s.into(), kind));
        }
    }
    if let Some(n) = value["spacer"].as_u64() {
        return Ok((n.to_string(), 5));
    }
    if let Some(pair) = value["color"].as_array() {
        let legacy = |n: i64| match n {
            -1 => -2,
            -2 => 0,
            0..=7 => 2 * n + 2,
            8..=15 => 2 * (n - 8) + 1,
            _ => n,
        };
        return Ok((
            format!(
                "FG{}BG{}",
                legacy(pair[0].as_i64().ok_or("invalid foreground")?),
                legacy(pair[1].as_i64().ok_or("invalid background")?)
            ),
            6,
        ));
    }
    Err("unknown saved trigger pattern".into())
}

fn trigger(item: &mut Item, entry: &Value) -> Result<()> {
    let options = &entry["options"];
    let patterns = entry["data"].as_array().ok_or("expected trigger patterns")?;
    let mut codes = Vec::new();
    let mut kinds = Vec::new();
    for p in patterns {
        let (text, kind) = pattern(p)?;
        codes.push(text);
        kinds.push(kind.to_string());
        if kind == 6 {
            item.flags.insert("isColorTrigger".into());
            let palette = mud_core::Palette::default();
            for (index, suffix) in ["Fg", "Bg"].iter().enumerate() {
                let n = p["color"][index].as_i64().unwrap_or(-1);
                if n != -1 {
                    item.flags.insert(format!("isColorTrigger{suffix}"));
                }
                let color = match n {
                    -2 if index == 0 => palette.fg,
                    -2 => palette.bg,
                    0..=255 => palette.indexed(n as u8),
                    _ => mud_core::Color::BLACK,
                };
                item.values
                    .insert(format!("colorTrigger{suffix}Color"), color.hex_rgb());
            }
        }
    }
    item.lists.insert("regexCodeList".into(), codes);
    item.lists.insert("regexCodePropertyList".into(), kinds);
    for (tag, enabled) in [
        ("isFolder", patterns.is_empty()),
        (
            "isMultiline",
            patterns.len() > 1 && options["sequence"].as_bool().unwrap_or(entry["parent"].is_null()),
        ),
        ("isPerlSlashGOption", options["match_all"] == true),
        ("isFilterTrigger", options["filter"] == true),
        ("isSoundTrigger", options["sound"].is_string()),
        ("isColorizerTrigger", options["colorizer"].is_array()),
    ] {
        if enabled {
            item.flags.insert(tag.into());
        }
    }
    let fields = &mut item.values;
    fields.insert("triggerType".into(), "0".into());
    for (tag, key) in [("conditonLineDelta", "delta"), ("mStayOpen", "stay_open")] {
        fields.insert(tag.into(), options[key].as_u64().unwrap_or(0).to_string());
    }
    for (tag, key) in [("mCommand", "command"), ("mSoundFile", "sound")] {
        fields.insert(tag.into(), options[key].as_str().unwrap_or_default().into());
    }
    for (index, tag) in ["mFgColor", "mBgColor"].iter().enumerate() {
        let color = match &options["colorizer"][index] {
            Value::Array(channels) => format!(
                "#{:02x}{:02x}{:02x}",
                channels[0].as_u64().unwrap_or(0),
                channels[1].as_u64().unwrap_or(0),
                channels[2].as_u64().unwrap_or(0)
            ),
            _ => "transparent".into(),
        };
        fields.insert((*tag).into(), color);
    }
    Ok(())
}

/// Fills in a button bar, menu or button; true for the first two. The state
/// of a push-down button is not saved, and Mist's icon is no file for Mudlet.
fn action(item: &mut Item, data: &Value) -> bool {
    let number = |key: &str| data[key].as_u64().unwrap_or(0);
    let location = match number("location") {
        0 => 0,
        // Mudlet's 1 was the bottom.
        n => n + 1,
    };
    for (tag, value) in [
        ("orientation", u64::from(data["vertical"] == true)),
        ("location", location),
        ("buttonColumn", number("columns")),
        ("buttonFillerOffset", number("offset")),
        ("buttonRotation", number("rotation")),
        ("mButtonState", 1),
        ("posX", 0),
        ("posY", 0),
        ("sizeX", 0),
        ("sizeY", 0),
    ] {
        item.values.insert(tag.into(), value.to_string());
    }
    for (tag, key) in [("css", "css"), ("commandButtonUp", "up"), ("commandButtonDown", "down")] {
        item.values
            .insert(tag.into(), data[key].as_str().unwrap_or_default().into());
    }
    if data["toggle"] == true {
        item.flags.insert("isPushButton".into());
    }
    data["group"] == true
}

pub(crate) fn rules(kind: Kind, entries: &[Value]) -> Result<Vec<Item>> {
    // Snapshot parents precede their children. Attach in reverse order,
    // reversing each sibling list once to restore dispatch order.
    let mut items: Vec<_> = entries.iter().map(|_| Item::default()).collect();
    let mut roots = Vec::new();
    for entry in entries.iter().rev() {
        let mut item = items.pop().ok_or("missing automation entry")?;
        item.children.reverse();
        let data = &entry["data"];
        let source = entry["source"].as_str().unwrap_or_default();
        let parent = entry["parent"].as_u64().map(|n| n as usize);
        item.values
            .insert("name".into(), entry["name"].as_str().unwrap_or_default().into());
        item.values.insert("script".into(), source.to_owned());
        if entry["enabled"] == true {
            item.flags.insert("isActive".into());
        }
        let folder = match kind {
            Kind::Alias => {
                item.values
                    .insert("regex".into(), data.as_str().unwrap_or_default().into());
                data.is_null()
            }
            Kind::Trigger => {
                trigger(&mut item, entry)?;
                false
            }
            Kind::Key => {
                let code = data[0].as_i64().unwrap_or_default();
                item.values.insert("keyCode".into(), code.to_string());
                item.values
                    .insert("keyModifier".into(), data[1].as_i64().unwrap_or_default().to_string());
                code == -1
            }
            Kind::Script => source.is_empty(),
            Kind::Timer => {
                if parent.is_some_and(|i| entries.get(i).is_some_and(|p| !p["data"].is_null())) {
                    item.flags.insert("isOffsetTimer".into());
                }
                // A one-shot or wall-clock schedule must never become an active repeating timer.
                let ms = data.as_u64().unwrap_or_else(|| {
                    item.flags.remove("isActive");
                    ["once", "interval", "at"]
                        .iter()
                        .find_map(|k| data[*k].as_u64())
                        .unwrap_or(0)
                });
                if data.is_null() && entry["enabled"] == true {
                    item.flags.insert("isActive".into());
                }
                if ms >= 86_400_000 {
                    // QTime::toString is empty for an invalid time. Do not
                    // turn it into an active zero-delay or wrapped timer.
                    item.flags.remove("isActive");
                    item.values.insert("time".into(), String::new());
                } else {
                    item.values.insert(
                        "time".into(),
                        format!(
                            "{:02}:{:02}:{:02}.{:03}",
                            ms / 3600000,
                            ms / 60000 % 60,
                            ms / 1000 % 60,
                            ms % 1000
                        ),
                    );
                }
                data.is_null()
            }
            Kind::Action => action(&mut item, data),
        };
        if folder {
            item.flags.insert("isFolder".into());
        }
        if let Some(p) = parent {
            items.get_mut(p).ok_or("invalid rule parent")?.children.push(item);
        } else {
            roots.push(item);
        }
    }
    roots.reverse();
    Ok(roots)
}

// Mudlet's XML variable tree has no representation for links or cycles.
// Inspect only globals selected by remember(), using raw reads without
// invoking user metamethods. Do not walk the global environment or libraries.
fn sensitive(key: &str) -> bool {
    let folded = key.to_ascii_lowercase().replace(['-', '_'], "");
    [
        "password",
        "passwd",
        "passphrase",
        "secret",
        "token",
        "apikey",
        "accesskey",
        "privatekey",
        "credential",
        "authorization",
        "cookie",
        "proxy",
        "sessionid",
    ]
    .iter()
    .any(|word| folded.contains(word))
        || matches!(folded.as_str(), "pass" | "pwd" | "auth" | "key")
}

struct Walk {
    truncated: bool,
    remaining: usize,
    bytes: usize,
    tables: HashSet<usize>,
    path: HashSet<usize>,
    copies: usize,
}
impl Walk {
    fn entries(
        &mut self,
        table: &mlua::Table,
        globals: Option<&mlua::Table>,
        depth: usize,
        copying: bool,
    ) -> Result<Vec<Variable>> {
        use mlua::Value as V;
        // LuaInterface::iterateTable retains the table, omitting its contents.
        if depth > mud_package::profile::MAX_TABLE_DEPTH {
            self.truncated = true;
            return Ok(Vec::new());
        }
        let address = table.to_pointer() as usize;
        self.path.insert(address);
        let mut vars = Vec::new();
        for pair in table.pairs::<V, V>() {
            if self.remaining == 0 {
                self.truncated = true;
                break;
            }
            self.remaining -= 1;
            let (k, mut v) = pair?;
            let (name, key_type) = match k {
                V::String(s) => {
                    if s.as_bytes().len() > self.bytes {
                        self.truncated = true;
                        continue;
                    }
                    let Ok(text) = s.to_str() else { continue };
                    (text.to_string(), 4)
                }
                V::Integer(i) if globals.is_none() => (i.to_string(), 3),
                V::Number(n) if globals.is_none() && n.is_finite() => (n.to_string(), 3),
                _ => continue,
            };
            if sensitive(&name) {
                continue;
            }
            if let Some(g) = globals {
                self.tables.clear();
                self.copies = 0;
                v = g.raw_get(name.as_str())?;
            }
            let mut children = Vec::new();
            let (value, value_type) = match v {
                V::Boolean(b) => (b.to_string(), 1),
                V::Integer(i) => (i.to_string(), 3),
                V::Number(n) if n.is_finite() => (n.to_string(), 3),
                V::String(s) => {
                    if s.as_bytes().len() > self.bytes {
                        self.truncated = true;
                        continue;
                    }
                    let Ok(text) = s.to_str() else { continue };
                    (text.to_string(), 4)
                }
                V::Table(t) => {
                    let ptr = t.to_pointer() as usize;
                    if self.path.contains(&ptr) {
                        continue;
                    }
                    // LuaInterface::savedWalkCanCopyAlias duplicates plain tables
                    // within each root. Never copy a metatable-bearing object.
                    let alias = !self.tables.insert(ptr);
                    if alias && t.metatable().is_some() {
                        continue;
                    }
                    if alias || copying {
                        if self.copies >= 10_000 {
                            self.truncated = true;
                            continue;
                        }
                        self.copies += 1;
                    }
                    children = self.entries(&t, None, depth + 1, alias || copying)?;
                    (String::new(), 5)
                }
                _ => continue,
            };
            if copying && value_type != 5 {
                if self.copies >= 10_000 {
                    self.truncated = true;
                    continue;
                }
                self.copies += 1;
            }
            let Some(bytes) = self.bytes.checked_sub(name.len() + value.len()) else {
                self.truncated = true;
                continue;
            };
            self.bytes = bytes;
            vars.push(Variable {
                name,
                key_type,
                value,
                value_type,
                children,
            });
        }
        self.path.remove(&address);
        vars.sort_by(|a, b| (a.key_type, &a.name).cmp(&(b.key_type, &b.name)));
        Ok(vars)
    }
}
fn variables(lua: &Lua, state: &State) -> Result<Variables> {
    let globals = lua.globals();
    let mut vars = Variables::default();
    if let mlua::Value::Table(selected) = globals.raw_get::<mlua::Value>("_saveTable")? {
        let mut walk = Walk {
            truncated: false,
            remaining: 32768,
            bytes: 8 * 1024 * 1024,
            tables: HashSet::new(),
            path: HashSet::new(),
            copies: 0,
        };
        for key in [
            "_G",
            "package",
            "debug",
            "os",
            "io",
            "math",
            "table",
            "string",
            "coroutine",
            "mudlet",
            "gmcp",
            "msdp",
            "mssp",
        ] {
            if let mlua::Value::Table(t) = globals.raw_get::<mlua::Value>(key)? {
                walk.path.insert(t.to_pointer() as usize);
            }
        }
        vars.saved = walk.entries(&selected, Some(&globals), 0, false)?;
        if walk.truncated {
            state
                .profile
                .automation
                .borrow_mut()
                .errors
                .push("saveProfile: some saved variables exceeded XML export limits and were omitted".into());
        }
    }
    Ok(vars)
}

pub(super) fn encode(lua: &Lua, state: &State, snapshot: &Snapshot) -> Result<String> {
    let mut p = Profile {
        host: Some(host(state, snapshot)),
        variables: Some(variables(lua, state)?),
        ..Profile::default()
    };
    for (kind, field) in [
        (Kind::Trigger, "triggers"),
        (Kind::Timer, "timers"),
        (Kind::Alias, "aliases"),
        (Kind::Script, "scripts"),
        (Kind::Key, "keys"),
        (Kind::Action, "buttons"),
    ] {
        if let Some(entries) = snapshot.automation[field].as_array() {
            p.items.insert(kind, rules(kind, entries)?);
        }
    }
    Ok(p.xml()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn unsupported_timer_does_not_cancel_sibling_exports() {
        let timers = rules(
            Kind::Timer,
            &[
                json!({"name":"oversize","enabled":true,"data":86400000}),
                json!({"name":"legal","enabled":true,"data":1250}),
            ],
        )
        .unwrap();
        assert_eq!(timers.len(), 2);
        assert!(!timers[0].flags.contains("isActive"));
        assert_eq!(timers[0].values["time"], "");
        assert_eq!(timers[1].values["time"], "00:00:01.250");
        assert!(timers[1].flags.contains("isActive"));
    }
    #[test]
    fn saved_profile_buttons_read_back() {
        let home = tempfile::tempdir().unwrap();
        let session = crate::Session::new("walk", home.path()).unwrap();
        super::super::register(
            &session,
            home.path(),
            None,
            &super::super::review::Scope::default(),
            None,
        )
        .unwrap();
        let file = json!({"version":1,"aliases":[],"triggers":[],"timers":[],"buttons":[
            {"name":"Tools","enabled":true,"source":"","data":{"group":true,"location":1,"vertical":true,"columns":2,"offset":1,"css":"color: red"}},
            {"name":"Menu","parent":0,"enabled":true,"source":"opened=1","data":{"group":true}},
            {"name":"Guard","parent":1,"enabled":true,"source":"pressed=1","data":{"toggle":true,"down":"guard <on> & \"up\"","up":"rest","rotation":2}},
            {"name":"Spare","parent":0,"enabled":false,"source":"","data":{}}
        ]});
        let state = &session.profile.automation;
        mud_lua::automation::replace_named(&session.lua, state, file.to_string().as_bytes(), || Ok(())).unwrap();
        let path: String = session
            .lua
            .load("local ok,path=saveProfile(); assert(ok,path); return path")
            .eval()
            .unwrap();
        let xml = std::fs::read_to_string(path).unwrap();
        assert!(xml.contains("<name>Spare</name>") && xml.contains("<location>2</location>"));
        // Packages leave out what is switched off.
        let b = mud_package::Package::from_xml("copy", xml.as_bytes()).unwrap().buttons;
        assert_eq!(b.len(), 3);
        assert_eq!(
            (b[0].location, b[0].vertical, b[0].columns, b[0].offset),
            (1, true, 2, 1)
        );
        assert_eq!(
            (b[1].group, b[1].parent, b[1].code.as_str()),
            (true, Some(0), "opened=1")
        );
        assert_eq!(
            (b[2].parent, b[2].toggle, b[2].checked, b[2].rotation),
            (Some(1), true, false, 2)
        );
        assert_eq!((b[2].down.as_str(), b[2].up.as_str()), ("guard <on> & \"up\"", "rest"));
    }
    #[test]
    fn large_and_deep_variables_keep_smaller_rules() {
        let home = tempfile::tempdir().unwrap();
        let session = crate::Session::new("walk", home.path()).unwrap();
        super::super::register(
            &session,
            home.path(),
            None,
            &super::super::review::Scope::default(),
            None,
        )
        .unwrap();
        session
            .lua
            .load(
                r#"
 permAlias("kept","","^ok$","")
 root={}; local t=root
 for i=1,105 do t.more={}; t=t.more end
 remember("root")
 huge=string.rep("x",8388609); remember("huge")
 local ok,path=saveProfile()
 assert(ok,path)
 local f=assert(io.open(path))
 local xml=f:read("*a"); f:close()
 assert(xml:find("<name>kept</name>",1,true))
 assert(xml:find("<name>root</name>",1,true))
 assert(not xml:find("<name>huge</name>",1,true))
 huge=nil; root=nil
 bulk={}; for i=1,33000 do bulk[i]=i end
 remember("bulk")
 assert(saveProfile())
 "#,
            )
            .exec()
            .unwrap();
        let automation = session.profile.automation.borrow();
        let warnings = automation
            .errors
            .iter()
            .filter(|msg| msg.contains("exceeded XML export limits"))
            .count();
        assert_eq!(warnings, 2, "{:?}", automation.errors);
    }

    #[test]
    fn saved_globals_copy_plain_aliases_but_skip_cycles_and_repeated_objects() {
        let home = tempfile::tempdir().unwrap();
        let session = crate::Session::new("aliases", home.path()).unwrap();
        super::super::register(
            &session,
            home.path(),
            None,
            &super::super::review::Scope::default(),
            None,
        )
        .unwrap();
        session
            .lua
            .load(
                r#"
            local shared={fruit="pear"}
            local object=setmetatable({fruit="apple"},{})
            one={a=shared,b=shared,c=object,d=object}
            one.circular=one
            two=one
            remember("one")
            remember("two")
            local ok,path=saveProfile()
            assert(ok,path)
            local f=assert(io.open(path))
            local xml=f:read("*a")
            f:close()
            assert(select(2,xml:gsub("<value>pear</value>",""))==4)
            assert(select(2,xml:gsub("<value>apple</value>",""))==2)
            assert(not xml:find("<name>circular</name>",1,true))
        "#,
            )
            .exec()
            .unwrap();
    }
    #[test]
    fn large_profile_writes_literal_line_feeds_and_survives_replacement() {
        let home = tempfile::tempdir().unwrap();
        let session = crate::Session::new("large", home.path()).unwrap();
        super::super::register(
            &session,
            home.path(),
            None,
            &super::super::review::Scope::default(),
            None,
        )
        .unwrap();
        let path: String = session
            .lua
            .load(
                r#"
 local code=string.rep("--\tline\n",320000)
 for i=1,2 do permScript("big"..i,"",code) end
 local ok,path=saveProfile()
 assert(ok,path)
 return path
 "#,
            )
            .eval()
            .unwrap();
        let xml = fs::read_to_string(path).unwrap();
        assert!(xml.contains("--\tline\n--\tline\n"));
        assert!(xml.len() < 5_200_000);
        // Entity expansion pushes XML past the ordinary snapshot limit
        // without exceeding the independent input budget for Lua code.
        let path: String = session
            .lua
            .load(
                r#"
            permScript("expanded","","--\r--"..string.rep("&",900000))
            enableScript("expanded")
            local ok,path=saveProfile(nil,"expanded.xml")
            assert(ok,path)
            return path
        "#,
            )
            .eval()
            .unwrap();
        let saved = super::super::Storage::open_xml(Path::new(&path)).unwrap();
        let bytes = saved.contents().unwrap();
        assert!((9 * 1024 * 1024..10 * 1024 * 1024).contains(&bytes.len()));
        assert!(std::str::from_utf8(bytes).unwrap().contains("--&#13;--&amp;"));
        let module = mud_package::Package::from_xml("expanded", bytes).unwrap();
        let code = &module.scripts.iter().find(|s| s.name == "expanded").unwrap().code;
        assert_eq!(code, &format!("--\r--{}", "&".repeat(900000)));
    }
    #[test]
    fn default_and_named_exports_preserve_rules_and_snapshot() {
        let home = tempfile::tempdir().unwrap();
        let session = crate::Session::new("named", home.path()).unwrap();
        super::super::register(
            &session,
            home.path(),
            None,
            &super::super::review::Scope::default(),
            None,
        )
        .unwrap();
        let path: String = session
            .lua
            .load(
                r#"
 permKey("folder","",-1,"")
 permKey("attack","folder",67108864,65,"echo('second')")
 permScript("scripts","","")
 permScript("startup","scripts","value=1")
 assert(enableScript("startup"))
 local ok,path=saveProfile()
 assert(ok,path)
 local named,path2=saveProfile(nil,"v1.2")
 assert(named and path2:match("/current/v1%.2%.xml$"),path2)
 return path
 "#,
            )
            .eval()
            .unwrap();
        let file = Path::new(&path).file_name().unwrap().to_str().unwrap();
        assert_eq!(file.len(), 23);
        assert_eq!(file.as_bytes()[4], b'-');
        assert_eq!(file.as_bytes()[7], b'-');
        assert_eq!(file.as_bytes()[10], b'#');
        let xml = fs::read_to_string(&path).unwrap();
        assert_eq!(xml, fs::read_to_string(home.path().join("current/v1.2.xml")).unwrap());
        assert!(!xml.contains("mDoubleClickIgnore"));
        assert!(xml.contains("<KeyGroup isActive=\"yes\" isFolder=\"yes\">"));
        assert!(xml.contains("<keyCode>65</keyCode><keyModifier>67108864</keyModifier>"));
        assert!(xml.contains("<ScriptGroup isActive=\"no\" isFolder=\"yes\">"));
        assert!(xml.contains("<Script isActive=\"yes\" isFolder=\"no\"><name>startup</name>"));
        assert!(home.path().join("snapshots").read_dir().unwrap().flatten().any(|e| {
            let path = e.path();
            path.extension().is_some_and(|s| s == "json") && e.file_name().to_string_lossy().starts_with("profile-")
        }));
    }
    #[test]
    fn colour_trigger_round_trips_legacy_ignore_and_channel_flags() {
        let items = rules(
            Kind::Trigger,
            &[json!({"name":"red","enabled":true,"data":[{"color":[1,-1]}]})],
        )
        .unwrap();
        let item = &items[0];
        assert!(item.flags.contains("isColorTrigger"));
        assert_eq!(item.lists["regexCodeList"], ["FG4BG-2"]);
        assert!(item.flags.contains("isColorTriggerFg"));
        assert!(!item.flags.contains("isColorTriggerBg"));
        let mut p = Profile::default();
        p.items.insert(Kind::Trigger, items);
        let xml = p.xml().unwrap();
        assert!(xml.contains("<colorTriggerFgColor>#800000</colorTriggerFgColor>"));
        assert!(xml.contains("<colorTriggerBgColor>#000000</colorTriggerBgColor>"));
        let result = mud_package::Package::from_xml("red", xml.as_bytes()).unwrap();
        assert_eq!(result.triggers[0].patterns, [mud_package::Pattern::Color(1, -1)]);
    }
}
