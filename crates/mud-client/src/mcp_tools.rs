//! Live MCP tools. Read-only requests use Rust state and raw Lua table
//! operations so an installed package cannot turn inspection into a callback.
use mlua::{chunk::ChunkMode, MultiValue, Value as LuaValue};
use mud_client::{auth::sensitive_field, Session};
use mud_core::{
    automation::Store,
    map::{dir_code_to_short_string, DIR_NORTH, DIR_OUT},
};
use serde_json::{json, Map, Value};
use std::time::Duration;

const MAX_OUTPUT: usize = 64 * 1024;

fn clipped(text: &str, bytes: usize) -> &str {
    &text[..text.floor_char_boundary(bytes)]
}

// Bound work even for recursive tables or tables with many shared descendants.
// Never call tostring, __index or __pairs on a value supplied by the profile.
struct Snapshot {
    left: usize,
    bytes: usize,
    protocol: bool,
}

impl Snapshot {
    fn new() -> Self {
        Self {
            left: 2048,
            bytes: MAX_OUTPUT,
            protocol: false,
        }
    }

    fn text(&mut self, value: mlua::LuaString) -> Result<String, String> {
        self.bytes = self
            .bytes
            .checked_sub(value.as_bytes().len())
            .ok_or("Lua output too large")?;
        Ok(value.to_string_lossy())
    }

    fn read(&mut self, value: LuaValue, depth: usize) -> Result<Value, String> {
        self.left = self
            .left
            .checked_sub(1)
            .ok_or("Too many Lua values. Request a smaller subtree")?;
        Ok(match value {
            LuaValue::Nil => Value::Null,
            LuaValue::Boolean(b) => json!(b),
            LuaValue::Integer(n) => json!(n),
            LuaValue::Number(n) => json!(n),
            LuaValue::String(s) => Value::String(self.text(s)?),
            LuaValue::Table(t) if depth < 12 => {
                let mut obj = Map::new();
                let mut array = true;
                for entry in t.pairs::<LuaValue, LuaValue>() {
                    let (key, v) = entry.map_err(|e| e.to_string())?;
                    let key = match key {
                        LuaValue::Integer(i) => i.to_string(),
                        key => {
                            array = false;
                            match key {
                                LuaValue::String(s) => self.text(s)?,
                                LuaValue::Number(n) => n.to_string(),
                                LuaValue::Boolean(b) => b.to_string(),
                                other => format!("<{}>", other.type_name()),
                            }
                        }
                    };
                    // Do not walk private tables, even for an ancestor request.
                    // Charge the omitted value against the inspection budget.
                    let v = if self.protocol && sensitive_field(&key) {
                        LuaValue::Nil
                    } else {
                        v
                    };
                    let value = self.read(v, depth + 1)?;
                    if obj.insert(key, value).is_some() {
                        return Err("Lua keys collide in JSON".into());
                    }
                }
                if array && !obj.is_empty() && (1..=obj.len()).all(|i| obj.contains_key(&i.to_string())) {
                    Value::Array((1..=obj.len()).filter_map(|i| obj.remove(&i.to_string())).collect())
                } else {
                    Value::Object(obj)
                }
            }
            LuaValue::Table(_) => json!("<depth limit>"),
            other => json!(format!("<{}>", other.type_name())),
        })
    }
}

fn gmcp(session: &Session, path: Option<&Value>) -> Result<Value, String> {
    let path = match path {
        Some(value) => value.as_str().ok_or("Expected a dotted GMCP path")?,
        None => "",
    };
    if sensitive_field(path) {
        return Err("GMCP path unavailable".into());
    }
    let mut current = session
        .lua
        .globals()
        .raw_get::<LuaValue>("gmcp")
        .map_err(|e| e.to_string())?;
    if !path.is_empty() && path != "gmcp" {
        for part in path.strip_prefix("gmcp.").unwrap_or(path).split('.') {
            if part.is_empty() {
                return Err("Empty GMCP path component".into());
            }
            let LuaValue::Table(t) = current else {
                return Err("GMCP path unavailable".into());
            };
            current = t.raw_get::<LuaValue>(part).map_err(|e| e.to_string())?;
            // The entries of a list have numbers for keys.
            if let (true, Ok(index)) = (current.is_nil(), part.parse::<i64>()) {
                current = t.raw_get::<LuaValue>(index).map_err(|e| e.to_string())?;
            }
            if current.is_nil() {
                return Err("GMCP path unavailable".into());
            }
        }
    }
    Snapshot {
        protocol: true,
        ..Snapshot::new()
    }
    .read(current, 0)
}

fn automation<T>(items: &Store<T>) -> Value {
    let mut ids = items.ids().collect::<Vec<_>>();
    ids.sort_unstable();
    let shown = ids
        .into_iter()
        .take(64)
        .filter_map(|id| items.get(id))
        .map(|item| {
            json!({
                "id": item.id, "parent":item.parent, "name":clipped(&item.name,96),
                "enabled":item.enabled, "temporary":item.temporary
            })
        })
        .collect::<Vec<_>>();
    json!({"total":items.len(),"truncated":shown.len()<items.len(),"items":shown})
}

fn map(session: &Session) -> Value {
    let m = session.profile.map.borrow();
    let room = m.player_room.and_then(|id| m.rooms.room(id)).map(|r| {
        let mut exits = Map::new();
        let mut stubs = Vec::new();
        for d in DIR_NORTH..=DIR_OUT {
            if let Some(name) = dir_code_to_short_string(d) {
                if r.exit(d) > 0 {
                    exits.insert(name.to_owned(), json!(r.exit(d)));
                } else if r.has_exit_stub(d) {
                    stubs.push(name);
                }
            }
        }
        json!({"id":r.id(),"name":clipped(&r.name,512),"area":r.area(),
            "area_name":m.rooms.area_names().get(&r.area()).map(|s|clipped(s,512)),
            "x":r.x(),"y":r.y(),"z":r.z(),"exits":exits,"stubs":stubs})
    });
    json!({"rooms":m.rooms.room_count(),"areas":m.rooms.areas().len(),"current":room})
}

// The portable launcher runs versions/<sequence>/mist-client. Read the
// running image location, since active.json can already point at an update.
// Only return the directory number, never the user's installation path.
fn portable_sequence(exe: &std::path::Path) -> Option<u64> {
    let version = exe.parent()?;
    if version.parent()?.file_name()? != "versions" {
        return None;
    }
    let n = version.file_name()?.to_str()?.parse().ok()?;
    (n > 0).then_some(n)
}

fn layout(session: &Session, args: &Value) -> Result<Value, String> {
    let prefix = match args.get("prefix") {
        Some(v) => v
            .as_str()
            .filter(|s| s.len() <= 512)
            .ok_or("Expected a prefix of at most 512 bytes")?,
        None => "",
    };
    let offset = match args.get("offset") {
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or("Expected a nonnegative offset")?,
        None => 0,
    };
    let windows = session.profile.windows.borrow();
    let mut matches = crate::widgets::visible_widgets(&windows);
    let map_box = crate::widgets::embedded_map(&windows, &matches);
    matches.retain(|(name, _, _)| name.starts_with(prefix));
    let mut items = Vec::new();
    let mut remaining = MAX_OUTPUT - 1024;
    for (name, parent, w) in matches.iter().skip(offset).take(64) {
        let item = json!({"name":name,"parent":parent,"kind":w.kind,
            "position":w.position,"size":w.size,"click":!w.clickthrough && w.has_click_callback()});
        let Some(left) = remaining.checked_sub(item.to_string().len() + 1) else {
            break;
        };
        remaining = left;
        items.push(item);
    }
    let end = offset + items.len();
    Ok(json!({"viewport":windows.main_window_size,"grid":windows.main_grid,
        "borders":windows.borders,"mapBox":map_box,
        "total":matches.len(),"next":(end < matches.len()).then_some(end),"items":items}))
}

fn execute(session: &Session, args: &Value) -> Result<Value, String> {
    let code = args
        .get("code")
        .and_then(Value::as_str)
        .ok_or("Expected Lua source in code")?;
    if code.trim().is_empty() || code.len() > 32 * 1024 {
        return Err("Expected 1 to 32768 bytes of Lua source".into());
    }
    // A best-effort guard against accidental infinite loops in trusted Lua.
    // It cannot interrupt a blocking native call or sandbox arbitrary code.
    let lua = &session.lua;
    let limit = Duration::from_secs(2);
    let result = mud_lua::interrupt::limited(lua, limit, "MCP Lua execution timed out", || {
        mud_lua::automation::with_caller(lua, false, || {
            lua.load(code)
                .set_name("=MCP")
                .set_mode(ChunkMode::Text)
                .eval::<MultiValue>()
        })
    });
    let mut snapshot = Snapshot::new();
    let values = result
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|v| snapshot.read(v, 0))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!({"returns":values}))
}

/// Runs one tool. Refused during hidden input, and output over 64 KiB is an error.
pub fn call(session: &mut Session, name: &str, args: &Value) -> Result<String, String> {
    if session.remote_echo {
        return Err("Inspection unavailable during hidden input".into());
    }
    let value = match name {
        "execute_lua" => execute(session,args),
        "get_gmcp" => gmcp(session,args.get("path")),
        "get_map" => Ok(map(session)),
        "get_layout" => layout(session,args),
        "get_automation" => {
            let a = session.profile.automation.borrow();
            Ok(json!({"triggers":automation(&a.triggers),"aliases":automation(&a.aliases),"timers":automation(&a.timers.store),"scripts":a.script_count()}))
        }
        "get_diagnostics" => {
            let a = session.profile.automation.borrow();
            let p = session.profile.packages.borrow();
            let packages = p.installed.iter().take(128).map(|pkg|clipped(&pkg.name,128)).collect::<Vec<_>>();
            let modules = p.modules.keys().take(128).map(|s|clipped(s,128)).collect::<Vec<_>>();
            let pending = a.errors.len();
            Ok(json!({"profile":clipped(&session.profile.map.borrow().profile_name,128),
                "portable_sequence":std::env::current_exe().ok().as_deref().and_then(portable_sequence),
                "source":env!("MIST_SOURCE"),
                "connected":a.connected,"transport":format!("{:?}",a.transport),"gmcp_enabled":a.gmcp_enabled,
                "lua_heap_bytes":session.lua.used_memory(),"packages":packages,"modules":modules,
                "triggers":a.triggers.len(),"aliases":a.aliases.len(),"timers":a.timers.store.len(),
                "pending_errors":pending}))
        }
        _ => Err("Unknown MCP tool".into())
    }.map_err(|err| clipped(&err,4096).to_owned())?;
    let result = value.to_string();
    if result.len() > MAX_OUTPUT {
        return Err("Output too large. Request a smaller result".into());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn execute_ends_at_its_limit_in_protected_calls_and_coroutines() {
        let home = tempfile::tempdir().unwrap();
        let mut session = Session::new("Test", home.path()).unwrap();
        for code in [
            "while true do end",
            "while true do pcall(function() while true do end end) end",
            "local ok, why = coroutine.resume(coroutine.create(function() while true do end end)) error(why)",
        ] {
            let start = std::time::Instant::now();
            let error = call(&mut session, "execute_lua", &json!({"code":code})).unwrap_err();
            assert!(error.contains("MCP Lua execution timed out"), "{error}");
            assert!(start.elapsed().as_secs() < 10);
        }
        let result = call(
            &mut session,
            "execute_lua",
            &json!({"code":"for i=1,100000 do end return 1"}),
        );
        assert_eq!(result.unwrap(), r#"{"returns":[1]}"#);
        // The limit is gone afterwards.
        std::thread::sleep(std::time::Duration::from_millis(2100));
        session.lua.load("for i=1,100000 do end").exec().unwrap();
    }

    #[test]
    fn a_gmcp_path_reaches_into_a_list() {
        let home = tempfile::tempdir().unwrap();
        let session = Session::new("Test", home.path()).unwrap();
        let set = r#"gmcp = {Char = {Items = {{name="rope"}, {name="lamp"}}, Slots = {["2"]="text key"}}}"#;
        session.lua.load(set).exec().unwrap();
        let read = |path: &str| gmcp(&session, Some(&json!(path)));
        assert_eq!(read("Char.Items.2.name").unwrap(), json!("lamp"));
        assert_eq!(read("gmcp.Char.Slots.2").unwrap(), json!("text key"));
        assert!(read("Char.Items.3").is_err());
    }

    #[test]
    fn inspection_skips_metamethods_and_uses_live_state() {
        let home = tempfile::tempdir().unwrap();
        let mut session = Session::new("Test", home.path()).unwrap();
        let result = call(
            &mut session,
            "execute_lua",
            &json!({"code":r#"
            local function trap() touched=true end
            gmcp = setmetatable({Char={Vitals={hp=52, names={"a","b"}}}}, {__index=trap,__pairs=trap,__tostring=trap})
            tempAlias("^mcp$", function() end)
            return 7,nil,"hello"
        "#}),
        )
        .unwrap();
        assert_eq!(result, r#"{"returns":[7,null,"hello"]}"#);
        let result = call(&mut session, "get_gmcp", &json!({"path":"Char.Vitals"})).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&result).unwrap(),
            json!({"hp":52,"names":["a","b"]})
        );
        assert!(call(&mut session, "get_gmcp", &json!({"path":"missing"})).is_err());
        call(&mut session, "get_gmcp", &json!({})).unwrap();
        assert!(session.lua.globals().raw_get::<LuaValue>("touched").unwrap().is_nil());
        let result = call(&mut session, "get_automation", &json!({})).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&result).unwrap()["aliases"]["total"], 1);
        session
            .lua
            .load("addRoom(1); centerview(1); setExitStub(1,'e',true)")
            .exec()
            .unwrap();
        let result = call(&mut session, "get_map", &json!({})).unwrap();
        let state = serde_json::from_str::<Value>(&result).unwrap();
        assert_eq!(state["current"]["stubs"], json!(["e"]));
        assert_eq!(state["current"]["exits"], json!({}));
        let result = call(&mut session, "get_diagnostics", &json!({})).unwrap();
        assert!(result.contains(r#""source":"Mist source commit "#), "{result}");
    }

    #[test]
    fn release_number_only_from_versioned_images() {
        use std::path::Path;
        assert_eq!(
            portable_sequence(Path::new("Portable-27/versions/29/mist-client.exe")),
            Some(29)
        );
        for path in [
            "target/debug/mist-client",
            "tmp/29/mist-client",
            "versions/0/mist-client",
            "versions/dev/mist-client",
        ] {
            assert_eq!(portable_sequence(Path::new(path)), None);
        }
    }

    #[test]
    fn layout_matches_renderer_pages_without_exposing_content() {
        let home = tempfile::tempdir().unwrap();
        let mut session = Session::new("Test", home.path()).unwrap();
        session
            .lua
            .load(
                r#"
            setBorderTop(18)
            for i=1,66 do
              local label=Geyser.Label:new{name="Deck"..i,x=i,y=8,width=91,height=16}
              label:echo("private payload")
              if i==1 then label:setClickCallback(function() touched=true end) end
              if i==2 then label:hide() end
            end
            Geyser.Label:new{name="Other",width=20,height=20}
        "#,
            )
            .exec()
            .unwrap();
        let first = call(&mut session, "get_layout", &json!({"prefix":"Deck"})).unwrap();
        assert!(!first.contains("private payload"));
        let page: Value = serde_json::from_str(&first).unwrap();
        assert_eq!(page["total"], 65);
        assert_eq!(page["borders"][0], 18);
        assert_eq!(page["items"][0]["click"], true);
        assert_eq!(page["items"][0]["position"], json!([1, 8]));
        assert_eq!(page["items"][0]["size"], json!([91, 16]));
        assert_eq!(page["next"], 64);
        let last = layout(&session, &json!({"prefix":"Deck","offset":64})).unwrap();
        assert_eq!(last["next"], Value::Null);
        let snapshot = crate::widgets::snapshot_with_links(&session, |_, _, _| {});
        let expected: Vec<_> = snapshot["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["name"] != "Other")
            .map(|item| &item["name"])
            .collect();
        let actual: Vec<_> = [page, last]
            .iter()
            .flat_map(|p| p["items"].as_array().unwrap())
            .map(|item| item["name"].clone())
            .collect();
        assert_eq!(json!(actual), json!(expected));
        assert!(session.lua.globals().raw_get::<LuaValue>("touched").unwrap().is_nil());
        for args in [
            json!({"prefix":true}),
            json!({"offset":-1}),
            json!({"prefix":"é".repeat(257)}),
        ] {
            assert!(call(&mut session, "get_layout", &args).is_err());
        }
    }

    #[test]
    fn protocol_credentials_are_hidden_from_ancestors_and_direct_requests() {
        let home = tempfile::tempdir().unwrap();
        let mut session = Session::new("Test", home.path()).unwrap();
        session
            .lua
            .load(
                r#"
            gmcp = {Char={Login={Default={account="hidden"}}, Vitals={hp=42, passphrase="hidden", recovery_code="hidden",
                guests={{Api_Key="hidden", pairCode="hidden", name="visitor"}}}},
                ["Core.Auth"]="hidden", msdp={PASSWORD="hidden"}, sessionId="hidden"}
            gmcp.Char.Login.loop = gmcp.Char.Login
            gmcp.Mist = {OIDC={Accepted="hidden"}, code_verifier="hidden", status="ok"}
        "#,
            )
            .exec()
            .unwrap();
        for path in ["", "Char", "gmcp.Char.Vitals", "msdp", "Mist"] {
            let text = call(&mut session, "get_gmcp", &json!({"path":path})).unwrap();
            assert!(!text.contains("hidden"));
        }
        for path in [
            "Char.Login",
            "gmcp.Char.Login.Default",
            "Char.Login.Default.account",
            "sessionId",
            "msdp.PASSWORD",
            "gmcp.Char.Vitals.passphrase",
            "Char.Vitals.recovery_code",
            "Mist.OIDC.Accepted",
            "gmcp.Mist.code_verifier",
        ] {
            assert!(call(&mut session, "get_gmcp", &json!({"path":path})).is_err());
        }
        let text = call(&mut session, "get_gmcp", &json!({"path":"Char.Vitals"})).unwrap();
        assert!(text.contains("visitor") && text.contains("42"));
        session.profile.automation.borrow_mut().errors.push("hidden".into());
        assert!(!call(&mut session, "get_diagnostics", &json!({}))
            .unwrap()
            .contains("hidden"));
    }

    #[test]
    fn bounded_results_and_no_execution_at_password_prompt() {
        let home = tempfile::tempdir().unwrap();
        let mut session = Session::new("Test", home.path()).unwrap();
        for code in [
            "error('probe')",
            "return string.rep('a',70000)",
            "local t={} t.a=t t.b=t return t",
        ] {
            assert!(call(&mut session, "execute_lua", &json!({"code":code})).is_err());
        }
        session.mark_remote_echo(true);
        assert!(call(&mut session, "execute_lua", &json!({"code":"touched = true"})).is_err());
        assert!(session.lua.globals().raw_get::<LuaValue>("touched").unwrap().is_nil());
    }
}
