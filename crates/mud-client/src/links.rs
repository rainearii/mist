//! Bind actionable spans to the currently displayed console. The browser
//! receives only opaque IDs and labels. Only trusted profile Lua creates links.
use mud_client::{
    snapshot::{self, LinkView, Span},
    Session,
};
use mud_core::Link;
use std::{collections::HashMap, sync::Arc};

pub const MAX_ACTIONS: usize = 32;
const MAX_LABEL_BYTES: usize = 64 * 1024;

type Rows = Vec<Vec<Span>>;

struct Entry {
    id: String,
    link: Arc<Link>,
}

/// Scoped to one connection. Each refresh retires off-screen entries.
#[derive(Default)]
pub struct Links(HashMap<(String, u16), Entry>);

/// What a click on a console link runs.
pub enum Action {
    Callback(mlua::Function),
    Script(String),
}

impl Action {
    pub fn run(self, session: &Session) -> mlua::Result<()> {
        mud_lua::automation::with_caller(&session.lua, false, || match self {
            Self::Callback(f) => f.call(()),
            Self::Script(source) => session
                .lua
                .load(source)
                .set_mode(mlua::chunk::ChunkMode::Text)
                .set_name("=console link")
                .exec(),
        })
    }
}

fn token() -> Option<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).ok()?;
    Some(format!("{:032x}", u128::from_be_bytes(bytes)))
}

fn label(s: &str) -> String {
    s.chars()
        .take(160)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn tail(session: &Session) -> Option<Vec<Vec<Span>>> {
    snapshot::tail(session).filter(|_| crate::display::split_scroll(session))
}

impl Links {
    /// Links work only while connected and typing is not hidden.
    #[cfg(test)]
    pub fn snapshot(&mut self, session: &Session) -> (Rows, serde_json::Value) {
        let (main, _, widgets) = self.snapshot_with_tail(session);
        (main, widgets)
    }

    /// Also the newest rows while the main console shows an older page.
    pub fn snapshot_with_tail(&mut self, session: &Session) -> (Rows, Option<Rows>, serde_json::Value) {
        let mut main = snapshot::lines(session);
        let mut tail = tail(session);
        let mut previous = std::mem::take(self);
        let mut budget = MAX_LABEL_BYTES;
        let enabled = !session.remote_echo && session.profile.automation.borrow().connected;
        if enabled {
            let windows = session.profile.windows.borrow();
            let store = &windows.main.buffer.links;
            for rows in std::iter::once(&mut main).chain(&mut tail) {
                self.attach("main", store, rows, &mut previous, &mut budget);
            }
        }
        let widgets = crate::widgets::snapshot_with_links(session, |name, store, rows| {
            if enabled {
                self.attach(name, store, rows, &mut previous, &mut budget);
            }
        });
        (main, tail, widgets)
    }

    fn attach(
        &mut self,
        name: &str,
        store: &mud_core::LinkStore,
        rows: &mut [Vec<Span>],
        old: &mut Self,
        budget: &mut usize,
    ) {
        for span in rows.iter_mut().rev().flatten() {
            if span.link_index == 0 {
                continue;
            }
            let index = span.link_index;
            let Some(link) = store.shared(index) else {
                continue;
            };
            let count = link.commands.len();
            if !(1..=MAX_ACTIONS).contains(&count) {
                continue;
            }
            let title = link.hints.len() > count;
            let popup = title || count > 1;
            let hint = if title || !popup {
                link.hints.first().map_or_else(String::new, |h| label(h))
            } else {
                String::new()
            };
            let actions: Vec<_> = (0..count)
                .map(|i| {
                    link.hints
                        .get(i + usize::from(title))
                        .filter(|h| !h.is_empty())
                        .map_or_else(|| format!("Action {}", i + 1), |h| label(h))
                })
                .collect();
            let cost = hint.len() + actions.iter().map(String::len).sum::<usize>() + 64;
            let Some(left) = budget.checked_sub(cost) else {
                break;
            };
            *budget = left;
            let entry = match self.0.entry((name.to_owned(), index)) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let current = if let Some(saved) = old.0.remove(entry.key()).filter(|e| Arc::ptr_eq(&e.link, link))
                    {
                        saved
                    } else {
                        let Some(id) = token() else {
                            continue;
                        };
                        Entry { id, link: link.clone() }
                    };
                    entry.insert(current)
                }
            };
            span.link = Some(LinkView {
                id: entry.id.clone(),
                hint,
                popup,
                actions,
            });
        }
    }

    /// Resolve against the live model as output may have changed between
    /// publication and the click. Release all window borrows before running Lua.
    pub fn resolve(&self, session: &Session, id: &str, choice: usize) -> Option<Action> {
        if session.remote_echo || !session.profile.automation.borrow().connected {
            return None;
        }
        let ((name, index), entry) = self.0.iter().find(|(_, entry)| entry.id == id)?;
        let windows = session.profile.windows.borrow();
        let (store, rows) = if name == "main" {
            let mut rows = snapshot::lines(session);
            rows.extend(tail(session).into_iter().flatten());
            (&windows.main.buffer.links, rows)
        } else {
            crate::screen::target(session, name, "miniconsole")?;
            if windows.widgets.items.get(name)?.clickthrough {
                return None;
            }
            let console = windows.consoles.get(name)?;
            (&console.buffer.links, snapshot::console_lines(console, 64, 4096, 256))
        };
        let link = store.shared(*index)?;
        if !Arc::ptr_eq(link, &entry.link) || !rows.iter().flatten().any(|span| span.link_index == *index) {
            return None;
        }
        let source = link.commands.get(choice)?;
        let handle = link.functions.get(choice).copied().unwrap_or_default();
        if handle == 0 {
            Some(Action::Script(source.clone()))
        } else {
            windows.link_function(&session.lua, handle).map(Action::Callback)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> (Session, Links) {
        let mut session = Session::new("click", ".".as_ref()).unwrap();
        session.connect("local", 23);
        session.lua.load(r#"
            echoPopup("Go", {"send('secret-action', false)",function() echo("done");send("second",false) end}, {"Pick", "One", "Two"})
            echoLink("Look", "send('look',false)", "Inspect")
        "#).exec().unwrap();
        (session, Links::default())
    }

    #[test]
    fn separate_actions_share_style_but_never_publish_source() {
        let (mut session, mut links) = setup();
        let rows = links.snapshot(&session).0;
        assert_eq!(rows[0].len(), 2);
        assert!(!serde_json::to_string(&rows).unwrap().contains("secret-action"));
        let menu = rows[0][0].link.as_ref().unwrap();
        let direct = rows[0][1].link.as_ref().unwrap();
        assert_ne!(menu.id, direct.id);
        assert_eq!(menu.hint, "Pick");
        assert_eq!(menu.actions, ["One", "Two"]);
        assert!(menu.popup && !direct.popup);
        assert_eq!(links.snapshot(&session).0, rows);
        assert!(links.resolve(&session, &menu.id, 2).is_none());
        for (id, choice) in [(&menu.id, 0), (&menu.id, 1), (&direct.id, 0)] {
            links.resolve(&session, id, choice).unwrap().run(&session).unwrap();
        }
        assert_eq!(session.take_output(), b"secret-action\r\nsecond\r\nlook\r\n");
    }

    #[test]
    fn a_profile_restart_keeps_hidden_text_hidden() {
        let mut old = Session::new("before", ".".as_ref()).unwrap();
        old.connect("local", 23);
        old.receive(b"a\x1b]8;;send:u?config={\"spoiler\":true}\x07secret\x1b]8;;\x07b\n")
            .unwrap();
        let mut fresh = Session::new("after", ".".as_ref()).unwrap();
        fresh.resume_connection(&mut old);
        let mut links = Links::default();
        let rows = links.snapshot(&fresh).0;
        assert!(!serde_json::to_string(&rows).unwrap().contains("secret"));
        let id = rows[0][1].look.as_ref().unwrap().id;
        assert!(fresh.profile.windows.borrow_mut().main.buffer.link_hint_click(id));
        assert_eq!(links.snapshot(&fresh).0[0][1].text, "secret");
    }

    #[test]
    fn overlay_spoiler_keeps_only_reveal_until_visible() {
        let mut s = Session::new("overlay", ".".as_ref()).unwrap();
        s.connect("local", 23);
        s.receive(b"a\x1b]8;;https://game.example/x?config={\"spoiler\":true}\x07secret\x1b]8;;\x07b\n")
            .unwrap();
        s.lua
            .load(
                r#"
            moveCursor(0, 0)
            assert(selectSection(1, 6))
            assert(setLink(function() clicked = true end, "overlay title"))
        "#,
            )
            .exec()
            .unwrap();
        let mut links = Links::default();
        let rows = links.snapshot(&s).0;
        let masked = &rows[0][1];
        assert_eq!(masked.text, "      ");
        assert!(masked.link.is_none() && masked.uri.is_none() && masked.suggestion.is_none());
        assert_eq!((masked.link_index, masked.suggestion_id), (0, 0));
        let look = masked.look.as_ref().unwrap();
        assert!(look.spoiler && look.commands.is_empty());
        let json = serde_json::to_string(&rows).unwrap();
        for private in ["secret", "overlay title", "game.example"] {
            assert!(!json.contains(private));
        }
        assert!(s.profile.windows.borrow_mut().main.buffer.link_hint_click(look.id));
        let rows = links.snapshot(&s).0;
        let revealed = &rows[0][1];
        assert_eq!(revealed.text, "secret");
        assert!(revealed.uri.is_none() && revealed.look.is_none());
        let local = revealed.link.as_ref().unwrap();
        assert_eq!(local.hint, "overlay title");
        links.resolve(&s, &local.id, 0).unwrap().run(&s).unwrap();
        assert!(s.lua.globals().get::<bool>("clicked").unwrap());
    }

    #[test]
    fn an_older_page_also_carries_the_newest_rows() {
        let mut session = Session::new("tail", ".".as_ref()).unwrap();
        session.connect("local", 23);
        session
            .lua
            .load(
                r#"
            for i=0,99 do echo("Row-"..i.."\n") end
            echoLink("Look", "send('look',false)", "Inspect")
            echo("\nHP")
        "#,
            )
            .exec()
            .unwrap();
        let text = |rows: &[Vec<Span>]| -> Vec<String> {
            rows.iter()
                .map(|row| row.iter().map(|s| s.text.as_str()).collect())
                .collect()
        };
        let mut links = Links::default();
        assert!(
            links.snapshot_with_tail(&session).1.is_none(),
            "live output needs no second copy"
        );
        session.lua.load("scrollTo(9)").exec().unwrap();
        let (page, tail, _) = links.snapshot_with_tail(&session);
        let tail = tail.unwrap();
        assert_eq!(text(&page).last().unwrap(), "Row-9");
        assert_eq!(tail.len(), 40);
        assert_eq!(text(&tail)[37..], ["Row-99", "Look", "HP"]);
        let id = &tail[38][0].link.as_ref().unwrap().id;
        assert!(links.resolve(&session, id, 0).is_some());
        // Typed text is hidden, so nothing in either part can be clicked.
        session.remote_echo = true;
        assert!(links.resolve(&session, id, 0).is_none());
        let tail = links.snapshot_with_tail(&session).1.unwrap();
        assert!(tail.iter().flatten().all(|span| span.link.is_none()));
    }

    #[test]
    fn overlay_visibility_retires_actions_even_before_refresh() {
        let mut s = Session::new("overlay", ".".as_ref()).unwrap();
        s.connect("local", 23);
        s.receive(
            b"keep\x1b]8;;send:x?config={\"visibility\":{\"action\":\"conceal\"}}\x07once\x1b]8;;\x07\n\
              all\x1b]8;;send:y?config={\"visibility\":{\"action\":\"conceal\",\"wholeline\":true}}\x07gone\x1b]8;;\x07\n",
        ).unwrap();
        let initial = snapshot::lines(&s);
        s.lua
            .load(
                r#"
            for i, text in ipairs({"once", "gone"}) do
                moveCursor(0, i-1)
                assert(selectString(text, 1) >= 0)
                assert(setLink("clicked=true", "overlay title"))
            end
        "#,
            )
            .exec()
            .unwrap();
        let mut links = Links::default();
        let rows = links.snapshot(&s).0;
        for (i, row) in rows.iter().enumerate() {
            let id = &row[1].link.as_ref().unwrap().id;
            assert!(row[1].look.is_none() && links.resolve(&s, id, 0).is_some());
            let hint = initial[i][1].look.as_ref().unwrap().id;
            assert!(s.profile.windows.borrow_mut().main.buffer.link_hint_click(hint));
            assert!(links.resolve(&s, id, 0).is_none());
        }
        let rows = links.snapshot(&s).0;
        assert_eq!(rows[0][0].text, "keep");
        assert_eq!(rows[0][1].text, "    ");
        assert!(rows[1].iter().all(|span| span.gone && span.text.is_empty()));
        assert!(rows
            .iter()
            .flatten()
            .all(|span| span.link.is_none() && span.look.is_none()));
    }

    #[test]
    fn stale_hidden_and_password_mode_links_are_not_actionable() {
        let (mut session, mut links) = setup();
        let id = links.snapshot(&session).0[0][0].link.as_ref().unwrap().id.clone();
        session.mark_remote_echo(true);
        assert!(links.resolve(&session, &id, 0).is_none());
        assert!(links.snapshot(&session).0.iter().flatten().all(|s| s.link.is_none()));
        session.mark_remote_echo(false);
        let next = links.snapshot(&session).0[0][0].link.as_ref().unwrap().id.clone();
        assert_ne!(id, next);
        assert!(links.resolve(&session, &id, 0).is_none());
        for c in &mut session.profile.windows.borrow_mut().main.buffer.lines[0].format[..2] {
            c.flags |= mud_core::Attr::CONCEALED;
        }
        assert!(links.resolve(&session, &next, 0).is_none());
        let rows = links.snapshot(&session).0;
        assert!(!serde_json::to_string(&rows).unwrap().contains("Pick"));
        let direct = rows[0].last().unwrap().link.as_ref().unwrap();
        session.profile.windows.borrow_mut().main.buffer.clear();
        assert!(links.resolve(&session, &direct.id, 0).is_none());
    }
}
