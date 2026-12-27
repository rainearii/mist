//! setEnvShader and clearEnvShader (Mist only).
use super::{
    model::{in_profile, number},
    ret, warn, Args, Lua, Map, Ret,
};
use mlua::Value;
use mud_core::map::shaders::{self, Shader};

pub(super) fn call(lua: &Lua, map: &mut Map, a: &Args) -> Ret {
    let id = a.int(1, "environmentID")?;
    let mut shader = None;
    if a.func() == "setEnvShader" && !matches!(a.get(2), Some(Value::Nil)) {
        let path = in_profile(map, a.string(2, "path")?);
        let mut speed = 0.0;
        if !a.is_none_or_nil(3) {
            let Some(options) = a.raw_table(3) else {
                return Err(a.type_error(3, "options", "table", true));
            };
            for pair in options.pairs::<Value, Value>() {
                let (key, value) = pair?;
                match key.as_string().map(|s| s.to_string_lossy()).as_deref() {
                    Some("speed") => speed = number(value),
                    _ => return warn(lua, "the only option is speed"),
                }
            }
        }
        shader = Some(Shader { path, speed });
    }
    match shaders::set_environment(map, id, shader) {
        Ok(()) => ret(lua, true),
        Err(reason) => warn(lua, reason),
    }
}
