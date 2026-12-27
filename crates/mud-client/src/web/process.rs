//! A web page cannot start programs. `spawn` still checks its arguments.
use super::*;

pub(super) struct Processes {
    pub allowed: bool,
}

pub(super) fn register(r: &Registrar, _: mpsc::Sender<Completion>) -> mlua::Result<Rc<RefCell<Processes>>> {
    let state = Rc::new(RefCell::new(Processes { allowed: false }));
    r.add("spawn", &state, start)?;
    Ok(state)
}

fn start(_: &Lua, s: &mut Processes, a: &Args) -> Ret {
    if a.len() < 2 {
        return Err(a.raise("need read function and process name as parameters."));
    }
    let Some(Value::Function(_)) = a.get(1) else {
        return Err(a.raise("need read function as first parameter."));
    };
    a.string(2, "process name")?;
    for pos in 3..=a.len() {
        a.string(pos, "process argument")?;
    }
    if !s.allowed {
        return Err(a.raise("starting processes requires --allow-spawn"));
    }
    Err(a.raise("failed to start process: not available in a browser"))
}

pub(super) fn deliver(_: &RefCell<Processes>, _: &Session, _: u64, _: Option<Vec<u8>>) -> mlua::Result<()> {
    Ok(())
}
