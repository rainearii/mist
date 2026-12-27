//! User-mediated clipboard exchange and web links (Mudlet TLuaInterpreterUI,
//! TLuaInterpreterNetworking). Lua runs synchronously without browser privileges.
#[cfg(target_os = "emscripten")]
use crate::web::reqwest;
use crate::Session;
use mud_lua::{ret, warn, Registrar};
use serde::Serialize;
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Serialize, Default)]
pub struct View {
    // Only script-provided text can leave the VM. Pasted text is never
    // reflected in /state, which may have more than one attached viewer.
    text: Option<String>,
    link: Option<(u64, String)>,
    revision: u64,
}

#[derive(Default)]
struct Exchange {
    view: View,
    imported: Option<String>,
    graphical: bool,
    serial: u64,
}
type Shared = Rc<RefCell<Exchange>>;

pub(crate) fn destination(input: &str) -> Option<String> {
    if input.len() > 4096 || input.contains('\\') || input.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let (scheme, rest) = input.split_once("://")?;
    if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let url = reqwest::Url::parse(input).ok()?;
    (url.has_host() && url.username().is_empty() && url.password().is_none() && url.as_str().len() <= 4096)
        .then(|| url.into())
}

/// At most 8 KiB, without NUL.
pub fn valid(text: &str) -> bool {
    text.len() <= 8192 && !text.contains('\0')
}

pub fn register(s: &Session, graphical: bool) -> mlua::Result<()> {
    let state = Rc::new(RefCell::new(Exchange {
        graphical,
        ..Default::default()
    }));
    let r = Registrar::new(&s.lua)?;
    r.add("getClipboardText", &state, |lua, c, _| {
        ret(lua, c.imported.as_deref().or(c.view.text.as_deref()).unwrap_or(""))
    })?;
    r.add("setClipboardText", &state, |lua, c, a| {
        let text = a.string(1, "text")?;
        if !valid(&text) {
            return warn(lua, "clipboard text must fit in 8192 bytes without NUL");
        }
        c.view.text = (!text.is_empty()).then_some(text);
        c.imported = None;
        c.view.revision += 1;
        ret(lua, true)
    })?;
    for name in ["openUrl", "openWebPage"] {
        r.add(name, &state, |lua, c, a| {
            let Some(link) = destination(&a.string(1, "url")?) else {
                return ret(lua, false);
            };
            if !c.graphical {
                return ret(lua, false);
            }
            c.serial += 1;
            c.view.link = Some((c.serial, link));
            ret(lua, true)
        })?;
    }
    s.lua.set_app_data(state);
    Ok(())
}

/// None during hidden input.
pub fn snapshot(s: &Session) -> Option<View> {
    if s.remote_echo {
        return None;
    }
    Some(s.lua.app_data_ref::<Shared>()?.borrow().view.clone())
}

pub fn disconnect(s: &Session) {
    if let Some(state) = s.lua.app_data_ref::<Shared>() {
        let mut c = state.borrow_mut();
        c.view.revision += 1;
        c.view.text = None;
        c.view.link = None;
        c.imported = None;
    }
}

/// Accepts pasted text only for the current revision, never during hidden input.
pub fn import(s: &Session, revision: u64, text: String) {
    if s.remote_echo || !valid(&text) {
        return;
    }
    if let Some(state) = s.lua.app_data_ref::<Shared>() {
        let mut c = state.borrow_mut();
        if c.view.revision == revision {
            c.view.revision += 1;
            c.view.text = None;
            c.imported = Some(text);
        }
    }
}

pub fn dismiss(s: &Session, id: u64) {
    if let Some(state) = s.lua.app_data_ref::<Shared>() {
        let mut c = state.borrow_mut();
        if c.view.link.as_ref().is_some_and(|(active, _)| *active == id) {
            c.view.link = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn link_validation_and_dismissal() {
        for bad in [
            "javascript:alert(1)",
            "file:///etc/hosts",
            "https:bad",
            "https:////example.com",
            "https://user:pw@example.com",
            "https://@example.com",
            "ftp://example.com",
            "http://ex\nample.com",
            "http://host\\example.com",
        ] {
            assert!(destination(bad).is_none(), "{bad}");
        }
        let s = Session::new("Demo", ".".as_ref()).unwrap();
        register(&s, true).unwrap();
        s.lua
            .load(r#"assert(openUrl("https://first.invalid"));assert(openWebPage("HTTPS://example.com/café"))"#)
            .exec()
            .unwrap();
        dismiss(&s, 1);
        assert_eq!(
            snapshot(&s).unwrap().link,
            Some((2, "https://example.com/caf%C3%A9".into()))
        );
        dismiss(&s, 2);
        assert!(snapshot(&s).unwrap().link.is_none());
        register(&s, false).unwrap();
        s.lua
            .load(r#"assert(not openUrl("https://example.com/"))"#)
            .exec()
            .unwrap();
    }
    #[test]
    fn session_clipboard_protects_imports_and_checks_revisions() {
        let mut s = Session::new("Demo", ".".as_ref()).unwrap();
        register(&s, true).unwrap();
        s.lua.load(r#"assert(getClipboardText()==""); assert(setClipboardText("new"));assert(not setClipboardText(string.rep("x",8193)))"#).exec().unwrap();
        import(&s, 0, "stale".into());
        assert_eq!(snapshot(&s).unwrap().text.as_deref(), Some("new"));
        s.mark_remote_echo(true);
        assert!(snapshot(&s).is_none());
        import(&s, 1, "hidden".into());
        s.lua.load(r#"assert(getClipboardText()=="new")"#).exec().unwrap();
        s.mark_remote_echo(false);
        import(&s, 1, "private".into());
        assert!(snapshot(&s).unwrap().text.is_none());
        s.lua.load(r#"assert(getClipboardText()=="private")"#).exec().unwrap();
        disconnect(&s);
        s.lua.load(r#"assert(getClipboardText()=="")"#).exec().unwrap();
    }
}
