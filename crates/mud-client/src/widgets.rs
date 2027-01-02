//! Visible Geyser widgets in parent-before-child order, back to front.
//! Bound both the tree and its content independently of the main log.
use mud_client::{snapshot::console_rows, Session};
use mud_lua::geyser::{
    own_windows::{Change, Pane},
    Widget, MAP_WINDOW,
};
use serde_json::{json, Value};
use std::collections::HashMap;

const MAX_WIDGETS: usize = 768;
const MAX_DEPTH: usize = 24;
const MAX_CONTENT: usize = 256 * 1024;

fn clip(s: &str, limit: usize) -> &str {
    &s[..s.floor_char_boundary(limit.min(s.len()))]
}

// Only scripted edits cross this boundary. Never publish a partial command.
fn editor(line: &mud_lua::geyser::CommandLine, remaining: &mut usize) -> Value {
    let mut data = json!({"foreground":line.foreground,"background":line.background});
    let menu: Vec<_> = line
        .menu
        .iter()
        .filter_map(|(label, (id, _))| {
            let cost = label.len() + 32;
            if cost > *remaining {
                return None;
            }
            *remaining -= cost;
            Some((label, id))
        })
        .collect();
    data["menu"] = json!(menu);
    if line.text.len() <= (*remaining).min(8192) && !line.text.contains(['\n', '\r', '\0']) {
        data["edit"] = json!({"revision":line.revision.to_string(),"text":line.text,"selected":line.selected});
        *remaining -= line.text.len();
    }
    for (key, words) in [("blacklist", &line.blacklist), ("suggestions", &line.suggestions)] {
        let visible: Vec<_> = words
            .iter()
            .take(256)
            .filter(|word| {
                if word.len() > 256 || word.contains(['\r', '\n', '\0']) || word.len() + 4 > *remaining {
                    return false;
                }
                *remaining -= word.len() + 4;
                true
            })
            .collect();
        data[key] = json!(visible);
    }
    data
}

/// The player moved a script window or map view to a desktop window of its
/// own, moved that window, or (with no place) brought it back.
pub fn own_window(session: &Session, name: Option<String>, view: Option<i32>, change: Change) {
    let pane = match (&name, view) {
        (Some(name), None) => Pane::Window(name.clone()),
        (None, Some(id)) => Pane::View(id),
        _ => return,
    };
    let windows = &session.profile.windows;
    let result = windows.borrow_mut().set_own_window(pane, change);
    let home = result.unwrap_or_else(|error| {
        eprintln!("Separate window: {error}");
        None
    });
    let (Some(name), Some(size), false) = (name, home, session.remote_echo) else {
        return;
    };
    let placed = windows
        .borrow_mut()
        .widgets
        .dockable_mut(&name)
        .map(|w| (w.dock, w.position));
    if let Some((dock, position)) = placed {
        if let Err(error) = mud_lua::geyser::adjust_user_window(&session.lua, windows, &name, dock, position, size) {
            eprintln!("Separate window: {error}");
        }
    }
}

// Resolve against the current menu, releasing the model before Lua runs.
pub fn command_menu(session: &Session, name: &str, id: u64) {
    if session.remote_echo
        || !session.profile.automation.borrow().connected
        || (name != "main" && crate::screen::target(session, name, "commandline").is_none())
    {
        return;
    }
    let event = session
        .profile
        .windows
        .borrow()
        .widgets
        .command_lines
        .get(name)
        .and_then(|line| line.menu.values().find(|(item, _)| *item == id))
        .map(|(_, event)| event.clone());
    if let Some(event) = event {
        mud_lua::automation::raise_event(
            &session.lua,
            &session.profile.automation,
            &event,
            &mlua::MultiValue::new(),
        );
    }
}

// Accept quoted href as the first attribute, and only two game actions.
// Never evaluate the target as code or hand it to a browser for navigation.
// Each target comes with the command it stands for, as the player will see it.
fn anchors(html: &str) -> impl Iterator<Item = (&str, String)> {
    html.split('<')
        .skip(1)
        .filter_map(|part| {
            let tag = part.split_once('>')?.0;
            if !tag.get(..7)?.eq_ignore_ascii_case("a href=") {
                return None;
            }
            let quote = tag.chars().nth(7)?;
            if !matches!(quote, '"' | '\'') {
                return None;
            }
            let target = tag[8..].split_once(quote)?.0;
            let (kind, raw) = target.split_once(':')?;
            (target.len() <= 1024
                && !target.contains(mud_core::hidden)
                && (kind.eq_ignore_ascii_case("prompt") || kind.eq_ignore_ascii_case("send")))
            .then(|| (target, command(raw)))
        })
        .take(64)
}

fn command(raw: &str) -> String {
    raw.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

pub fn label_link(session: &Session, name: &str, target: &str) -> Option<String> {
    if !session.profile.automation.borrow().connected {
        return None;
    }
    crate::screen::target(session, name, "label")?;
    let mut w = session.profile.windows.borrow_mut();
    let widget = w.widgets.items.get(name)?;
    if widget.clickthrough || widget.text.len() > 8192 {
        return None;
    }
    let (_, text) = anchors(&widget.text).find(|(s, _)| *s == target)?;
    let label = w.labels.get_mut(name)?;
    if label.link_style.as_ref().is_some_and(|style| !style.1.is_empty()) && label.visited_links.len() < 128 {
        label.visited_links.insert(target.to_owned());
    }
    let (kind, _) = target.split_once(':')?;
    if kind.eq_ignore_ascii_case("prompt") {
        let field = w.widgets.command_lines.entry("main".into()).or_default();
        field.clear_draft();
        field.text = text;
        None
    } else {
        Some(text)
    }
}

#[cfg(test)]
fn snapshot(session: &Session) -> Value {
    snapshot_with_links(session, |_, _, _| {})
}

pub fn edit_text(session: &Session, name: &str, revision: u64, writer: u32, text: String) {
    if !session.profile.automation.borrow().connected || crate::screen::target(session, name, "textedit").is_none() {
        return;
    }
    let mut windows = session.profile.windows.borrow_mut();
    let Some(item) = windows.widgets.items.get_mut(name) else {
        return;
    };
    if let Some(edit) = item
        .text_edit
        .as_mut()
        .filter(|e| !e.read_only && e.revision == revision)
    {
        item.text = text;
        edit.writer = writer;
    }
}

// Shared by the renderer and read-only MCP geometry inspection. Never copy
// label contents, editor drafts or callback data for layout queries.
pub(crate) fn visible_widgets(windows: &mud_lua::console::Windows) -> Vec<(&str, &str, &Widget)> {
    let mut children: HashMap<&str, Vec<(&str, &Widget)>> = HashMap::new();
    for (name, w) in &windows.widgets.items {
        if !w.visible
            || w.size.0 <= 0
            || w.size.1 <= 0
            || name.len() > 512
            || !matches!(
                w.kind,
                "label" | "miniconsole" | "scrollbox" | "commandline" | "userwindow" | "textedit"
            )
        {
            continue;
        }
        let parent = if w.parent.is_empty() { "main" } else { &w.parent };
        children.entry(parent).or_default().push((name, w));
    }
    let mut pending = vec![("main", 0)];
    let mut items = Vec::new();
    while let Some((parent, depth)) = pending.pop() {
        let Some(mut siblings) = children.remove(parent) else {
            continue;
        };
        siblings.sort_unstable_by_key(|(name, w)| (w.stack_order, *name));
        for (name, w) in siblings {
            if items.len() >= MAX_WIDGETS {
                break;
            }
            if depth < MAX_DEPTH && matches!(w.kind, "scrollbox" | "userwindow") {
                pending.push((name, depth + 1));
            }
            if w.kind != "commandline" || windows.widgets.command_lines.contains_key(name) {
                items.push((name, parent, w));
            }
        }
        if items.len() >= MAX_WIDGETS {
            break;
        }
    }
    items
}

pub(crate) fn embedded_map(windows: &mud_lua::console::Windows, visible: &[(&str, &str, &Widget)]) -> Value {
    if let Some(w) = windows.widgets.map_window().filter(|w| w.visible) {
        let (width, height) = map_window_size(w);
        return json!({"parent":MAP_WINDOW,"fill":true,"x":0,"y":0,"width":width,"height":height,"layer":0});
    }
    json!(windows
        .widgets
        .mapper
        .as_ref()
        .filter(|w| w.visible && w.dock == "embedded" && w.size.0 > 0 && w.size.1 > 0)
        .map(|w| (w, if w.parent.is_empty() { "main" } else { w.parent.as_str() }))
        // Inside a script window, that window has to be on screen too.
        .filter(|(_, home)| *home == "main" || visible.iter().any(|(name, _, _)| name == home))
        .map(|(w, home)| {
            // The singleton canvas shares its parent's stack with labels and chat
            // consoles. Docked windows and their children render separately.
            let layer = visible
                .iter()
                .filter(|(_, parent, item)| {
                    *parent == home && item.kind != "userwindow" && item.stack_order < w.stack_order
                })
                .count();
            json!({"parent":home,"x":w.position.0,"y":w.position.1,"width":w.size.0,"height":w.size.1,"layer":layer})
        }))
}

// `openMapWidget` without a size leaves it to the client.
fn map_window_size(w: &Widget) -> (i32, i32) {
    if w.size.0 > 0 && w.size.1 > 0 {
        w.size
    } else {
        (320, 280)
    }
}

// The map window is drawn like a script's window, with the map as its content.
fn map_window_item(w: &Widget) -> Value {
    json!({
        "name":MAP_WINDOW,"parent":"main","kind":"userwindow","holdsMap":true,
        "position":w.position,"size":map_window_size(w),"dock":w.dock,"autoDock":true,
        "title":clip(&w.title,256),"accessible":"","fill":[0,0,0,0],"html":"","style":"",
        "image":null,"imageRevision":0,"click":false,
    })
}

pub fn snapshot_with_links(
    session: &Session,
    mut attach: impl FnMut(&str, &mud_core::LinkStore, &mut [Vec<mud_client::snapshot::Span>]),
) -> Value {
    let windows = session.profile.windows.borrow();
    let mut items = Vec::new();
    let mut remaining = MAX_CONTENT;
    let active = !session.remote_echo && session.profile.automation.borrow().connected;
    let main = windows
        .widgets
        .command_lines
        .get("main")
        .filter(|_| active)
        .map(|line| {
            let mut data = editor(line, &mut remaining);
            data["placeholder"] = json!(clip(&line.placeholder, 512));
            data["style"] = json!(clip(&line.style, 2048));
            data
        });
    let mut spans = 2048;
    let mut units = 32768;
    let visible = visible_widgets(&windows);
    let map_box = embedded_map(&windows, &visible);
    for (name, parent, w) in visible {
        let (html, style) = if w.kind == "commandline" {
            let Some(line) = windows.widgets.command_lines.get(name) else {
                continue;
            };
            ("", line.style.as_str())
        } else {
            (
                if w.kind == "textedit" { "" } else { w.text.as_str() },
                w.style.as_str(),
            )
        };
        let html = clip(html, 8192.min(remaining));
        remaining -= html.len();
        let style = clip(style, 2048.min(remaining));
        remaining -= style.len();
        let image = windows
            .labels
            .get(name)
            .and_then(|l| l.image.as_deref())
            .filter(|p| p.len() <= 4096.min(remaining));
        remaining -= image.map_or(0, str::len);
        let mut item = json!({
            "name":name,"parent":parent,"kind":w.kind,"position":w.position,"size":w.size,
            "imageRevision":windows.labels.get(name).map_or(0,|label|label.image_revision),
            "fill":w.fill,"html":html,"style":style,"image":image,
            "title":clip(&w.tooltip,256),"accessible":clip(&w.accessible_name,256),
            "click":!w.clickthrough && w.has_click_callback(),
        });
        if w.kind == "label" {
            if let Some(label) = windows.labels.get(name) {
                if let Some(movie) = &label.movie {
                    item["movie"] = json!(movie);
                }
                item["family"] = json!(label.font_family);
                if !w.clickthrough
                    && html.contains('<')
                    && html.len() == w.text.len()
                    && session.profile.automation.borrow().connected
                    && !session.remote_echo
                {
                    let targets = anchors(html)
                        .map(|(s, command)| (s, label.visited_links.contains(s), command))
                        .collect::<Vec<_>>();
                    if !targets.is_empty() {
                        item["anchors"] = json!(targets);
                        item["linkStyle"] = json!(label.link_style);
                    }
                }
                if image.is_some_and(|path| path.ends_with(".svg")) {
                    item["svg"] = json!({"rotation":label.rotation,"shear":label.shear,
                            "tint":label.svg_tint.map(|c|[c.r,c.g,c.b])});
                }
                if !w.clickthrough {
                    if let Some(shape) = label.cursor {
                        item["cursor"] = json!(shape);
                    }
                    if let Some(custom) = label
                        .custom_cursor
                        .as_ref()
                        .filter(|(path, _, _)| path.len() <= remaining)
                    {
                        remaining -= custom.0.len();
                        item["customCursor"] = json!(custom);
                    }
                }
            }
            item["role"] = json!(w.label_role(image.is_some()));
            item["live"] = json!(w.live_region);
            item["value"] = json!(w.accessible_value);
        }
        if let Some(e) = w
            .text_edit
            .as_ref()
            .filter(|_| active && w.text.len() <= 8192.min(remaining) && !w.text.contains('\0'))
        {
            remaining -= w.text.len();
            let placeholder = clip(&e.placeholder, 512.min(remaining));
            remaining -= placeholder.len();
            let font = clip(&e.font, 256.min(remaining));
            remaining -= font.len();
            item["textEdit"] = json!({"revision":e.revision,"writer":e.writer,"text":w.text,
                    "readOnly":e.read_only,"tabFocus":e.tab_focus,"placeholder":placeholder,"font":font,"size":e.size});
        }
        if w.kind == "label" && !w.clickthrough {
            item["pointer"] = json!(crate::bridge::PointerKind::ALL
                .into_iter()
                .filter(|kind| w.has_callback(kind.setter()))
                .collect::<Vec<_>>());
        }
        if w.kind == "userwindow" {
            item["dock"] = json!(w.dock);
            item["autoDock"] = json!(w.auto_dock);
            item["title"] = json!(clip(&w.title, 256));
        }
        if w.kind == "commandline" || (matches!(w.kind, "userwindow" | "miniconsole") && w.command_line) {
            item["command"] = json!(true);
            if let Some(line) = windows.widgets.command_lines.get(name) {
                let placeholder = clip(&line.placeholder, 512.min(remaining));
                remaining -= placeholder.len();
                item["placeholder"] = json!(placeholder);
                if active {
                    item["editor"] = editor(line, &mut remaining);
                    if let Some(saved) = crate::preferences::named::snapshot(session, name, &mut remaining) {
                        item["editor"]["savedCommands"] = json!(saved);
                    }
                }
            }
        }
        if matches!(w.kind, "miniconsole" | "userwindow") {
            if let Some(console) = windows.consoles.get(name) {
                let mut rows = console_rows(
                    console,
                    64,
                    units.min(4096),
                    spans.min(256),
                    !windows.mouse_actions.is_empty(),
                    true,
                );
                for row in &rows {
                    spans -= row.len();
                    for run in row {
                        units -= run.text.encode_utf16().count();
                    }
                }
                if !w.clickthrough {
                    attach(name, &console.buffer.links, &mut rows);
                }
                let end = mud_client::snapshot::console_end(console, true);
                item["rowStart"] = json!(end.saturating_sub(rows.len()));
                item["rows"] = json!(rows);
                item["scrollRevision"] = json!(console.scroll_revision);
                item["pinned"] = json!(console.scroll_row.is_some());
                item["scrollBar"] = json!(console.scroll_bar);
                item["scrolling"] = json!(console.scrolling_enabled);
                item["font"] = json!(console.font_size);
                item["family"] = json!(console.font_family);
            }
            if name == mud_client::chat::WINDOW {
                item["chat"] = crate::chat_panel::snapshot(session);
            }
        }
        items.push(item);
    }
    let map_window = windows.widgets.map_window();
    items.extend(map_window.filter(|w| w.visible).map(map_window_item));
    let geometry = windows
        .widgets
        .main_command_geometry
        .as_ref()
        .filter(|g| active && g.parent == "main")
        .map(|g| json!({"x":g.x,"y":g.y,"width":g.width,"height":g.height}));
    // Hidden panels stay out of the widget tree, including child text and drafts.
    let mut hidden = Vec::new();
    if active {
        for (name, item) in &windows.widgets.items {
            if item.kind == "userwindow"
                && !item.visible
                && name.len() <= 512
                && item.size.0 > 0
                && item.size.1 > 0
                && !crate::chat_panel::unlisted(session, name)
            {
                hidden.push((name.as_str(), clip(&item.title, 256)));
                if hidden.len() == MAX_WIDGETS {
                    break;
                }
            }
        }
        if let Some(w) = map_window.filter(|w| !w.visible) {
            hidden.push((MAP_WINDOW, clip(&w.title, 256)));
        }
        hidden.sort_unstable();
    }
    let (family, points) = windows.main_text_font();
    json!({"hiddenWindows":hidden,"items":items,"appStyle":windows.app_style_sheet,"profileStyle":clip(&windows.profile_style_sheet, 64 * 1024),"mainFont":points,"main":main,"geometry":geometry,"borders":windows.frame_borders(),"borderColor":windows.border_color,"family":family,"fonts":[windows.fonts_added,windows.package_fonts],"mapBox":map_box})
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> Session {
        let session = Session::new("widgets", ".".as_ref()).unwrap();
        session.profile.windows.borrow_mut().main_window_size = Some((800, 600));
        session
    }

    #[test]
    fn profile_sheet_and_main_font_reach_existing_widgets_and_clear() {
        let s = setup();
        s.lua
            .load(
                r#"setAppStyleSheet("QLabel { color: red; }")
            setProfileStyleSheet("QLabel { color: blue; }")
            setFontSize("main", 9)"#,
            )
            .exec()
            .unwrap();
        let state = snapshot(&s);
        assert_eq!(state["appStyle"], "QLabel { color: red; }");
        assert_eq!(state["profileStyle"], "QLabel { color: blue; }");
        assert_eq!(state["mainFont"], 9);
        s.lua.load("setProfileStyleSheet('')").exec().unwrap();
        assert_eq!(snapshot(&s)["profileStyle"], "");
    }

    #[test]
    fn command_menu_validates_live_actions_and_never_sends_drafts() {
        let mut s = setup();
        s.profile.automation.borrow_mut().connected = true;
        s.lua
            .load(
                r##"
            field=Geyser.CommandLine:new{name="chat",x=5,y=2,width=140,height=24}
            assert(addCommandLineMenuEvent("chat", "Notice", "notice"))
            assert(addCommandLineMenuEvent("Notice", "notice"))
            assert(sendCmdLine("draft"))
            assert(getCmdLine()=="draft")
            assert(setCommandForegroundColor(1,2,3))
            assert(setCommandBackgroundColor("chat",4,5,6,7))
            assert(not setCommandForegroundColor(1,2,256))
            assert(not removeCommandLineMenuEvent("missing"))
            assert(not addCommandLineMenuEvent("missing","Action","notice"))
            count=0
            registerAnonymousEventHandler("notice", function(event,...)
                assert(event=="notice" and select("#",...)==0)
                count=count+1
                removeCommandLineMenuEvent("Notice")
            end)
        "##,
            )
            .exec()
            .unwrap();
        let snapshot = snapshot(&s);
        assert_eq!(snapshot["main"]["edit"]["selected"], true);
        assert_eq!(snapshot["main"]["foreground"], json!([1, 2, 3, 255]));
        let id = snapshot["main"]["menu"][0][1].as_u64().unwrap();
        command_menu(&s, "chat", id);
        s.mark_remote_echo(true);
        command_menu(&s, "main", id);
        s.mark_remote_echo(false);
        s.lua
            .load("assert(addCommandLineMenuEvent('Notice','notice'))")
            .exec()
            .unwrap();
        command_menu(&s, "main", id);
        s.lua.load("assert(count==0)").exec().unwrap();
        let chat_id = s.profile.windows.borrow().widgets.command_lines["chat"].menu["Notice"].0;
        command_menu(&s, "chat", chat_id);
        s.lua.load("assert(count==1) field:hide()").exec().unwrap();
        command_menu(&s, "chat", chat_id);
        s.lua.load("assert(count==1)").exec().unwrap();
    }

    #[test]
    fn label_commands_must_still_be_visible_and_current() {
        let mut s = setup();
        s.profile.automation.borrow_mut().connected = true;
        s.lua
            .load(
                r#"
            nav=Geyser.Label:new{name="nav",x=10,y=10,width=160,height=50}
            nav:echo([[<a href="send:look">Look</a>]])
            nav:setLinkStyle("red","purple")
        "#,
            )
            .exec()
            .unwrap();
        assert_eq!(label_link(&s, "nav", "send:look").as_deref(), Some("look"));
        assert!(label_link(&s, "nav", "send:other").is_none());
        s.mark_remote_echo(true);
        assert!(label_link(&s, "nav", "send:look").is_none());
        s.mark_remote_echo(false);
        s.lua.load("nav:hide()").exec().unwrap();
        assert!(label_link(&s, "nav", "send:look").is_none());
        s.lua
            .load("nav:show(); nav:echo('gone'); nav:resetLinkStyle()")
            .exec()
            .unwrap();
        assert!(label_link(&s, "nav", "send:look").is_none());
    }

    #[test]
    fn label_links_say_what_they_do_and_hide_nothing() {
        let mut s = setup();
        s.profile.automation.borrow_mut().connected = true;
        s.mark_remote_echo(false);
        let show = |text: &str| {
            s.lua.globals().set("text", text).unwrap();
            s.lua
                .load("nav=nav or Geyser.Label:new{name='nav',x=10,y=10,width=160,height=50} nav:echo(text)")
                .exec()
                .unwrap();
            snapshot(&s)["items"][0]["anchors"].clone()
        };
        let target = "send:say &quot;5 &lt; 6&quot; &amp;lt; it&apos;s &#x202e;";
        let command = "say \"5 < 6\" &lt; it's &#x202e;";
        assert_eq!(
            show(&format!(r#"<a href="{target}">x</a>"#)),
            json!([[target, false, command]])
        );
        assert_eq!(label_link(&s, "nav", target).as_deref(), Some(command));
        for c in ['\u{202e}', '\u{2066}', '\u{200b}', '\u{ad}', '\u{e0041}', '\u{7f}'] {
            let target = format!("send:look{c}knurd");
            assert!(show(&format!(r#"<a href="{target}">x</a>"#)).is_null(), "{c:?}");
            assert!(label_link(&s, "nav", &target).is_none(), "{c:?}");
        }
        let target = "SEND:say עברית é 🐟";
        assert_eq!(show(&format!("<a href='{target}'>x</a>"))[0][2], "say עברית é 🐟");
    }

    #[test]
    fn received_text_can_be_made_safe_for_a_label() {
        let mut s = setup();
        s.profile.automation.borrow_mut().connected = true;
        s.mark_remote_echo(false);
        s.lua
            .load(
                r##"
            nav=Geyser.Label:new{name="nav",x=10,y=10,width=160,height=50}
            bob=[[<a href="send:give all to bob">it's</a>]]
            safe=escapeHtml(bob)
            assert(safe=="&lt;a href=&quot;send:give all to bob&quot;&gt;it&apos;s&lt;/a&gt;")
            assert(select("#",escapeHtml("&lt;"))==1 and escapeHtml("&lt;")=="&amp;lt;" and escapeHtml(5)=="5")
        "##,
            )
            .exec()
            .unwrap();
        for echo in ["echo", "cecho", "decho", "hecho"] {
            let show = |value: &str| {
                s.lua.load(format!("nav:{echo}({value})")).exec().unwrap();
                snapshot(&s)["items"][0].clone()
            };
            assert_eq!(show("bob")["anchors"][0][2], "give all to bob", "{echo}");
            let item = show("safe");
            assert!(item["anchors"].is_null(), "{echo}");
            let html = item["html"].as_str().unwrap();
            assert!(
                html.contains("&lt;a href=&quot;send:give all to bob&quot;&gt;it&apos;s&lt;/a&gt;"),
                "{echo}: {html}"
            );
            // Escaped text in a target stays inside it and arrives as it was.
            s.lua
                .load(r#"nav:echo('<a href="send:tell '..safe..'">x</a>')"#)
                .exec()
                .unwrap();
            let item = snapshot(&s)["items"][0].clone();
            assert_eq!(item["anchors"][0][2], r#"tell <a href="send:give all to bob">it's</a>"#);
        }
    }

    #[test]
    fn editor_rejects_stale_hidden_and_secret_writes() {
        let mut session = setup();
        session.profile.automation.borrow_mut().connected = true;
        session
            .lua
            .load("assert(createTextEdit('notes',0,0,100,100))")
            .exec()
            .unwrap();
        let revision = |s: &Session| snapshot(s)["items"][0]["textEdit"]["revision"].as_u64().unwrap();
        let first = revision(&session);
        edit_text(&session, "notes", first, 77, "hello\nthere".into());
        assert_eq!(snapshot(&session)["items"][0]["textEdit"]["text"], "hello\nthere");
        session.lua.load("setTextEditText('notes','fixed')").exec().unwrap();
        edit_text(&session, "notes", first, 77, "stale".into());
        session.lua.load("setTextEditReadOnly('notes',true)").exec().unwrap();
        edit_text(&session, "notes", revision(&session), 77, "locked".into());
        session.lua.load("setTextEditReadOnly('notes',false)").exec().unwrap();
        let current = revision(&session);
        session.mark_remote_echo(true);
        assert!(!snapshot(&session).to_string().contains("fixed"));
        edit_text(&session, "notes", current, 77, "secret".into());
        session.mark_remote_echo(false);
        session.lua.load("hideWindow('notes')").exec().unwrap();
        edit_text(&session, "notes", current, 77, "hidden".into());
        session
            .lua
            .load("assert(getTextEditText('notes')=='fixed')")
            .exec()
            .unwrap();
    }

    #[test]
    fn embedded_map_follows_visibility() {
        let session = setup();
        assert!(snapshot(&session)["mapBox"].is_null());
        session.lua.load("createMapper(12,24,300,180)").exec().unwrap();
        assert_eq!(
            snapshot(&session)["mapBox"],
            json!({"parent":"main","x":12,"y":24,"width":300,"height":180,"layer":0})
        );
        session
            .lua
            .load("createLabel('overlay',12,24,300,180,true)")
            .exec()
            .unwrap();
        assert_eq!(snapshot(&session)["mapBox"]["layer"], 0);
        session.lua.load("assert(raiseWindow('mapper'))").exec().unwrap();
        assert_eq!(snapshot(&session)["mapBox"]["layer"], 1);
        session.lua.load("assert(lowerWindow('mapper'))").exec().unwrap();
        assert_eq!(snapshot(&session)["mapBox"]["layer"], 0);
        session.lua.load("createMapper(0,0,0,0)").exec().unwrap();
        assert!(snapshot(&session)["mapBox"].is_null());
    }

    #[test]
    fn map_inside_a_script_window_follows_it() {
        let session = setup();
        let run = |code: &str| session.lua.load(code).exec().unwrap();
        run(
            "openUserWindow('deck',false,true); createLabel('deck','under',0,0,50,20,true)
             assert(createMapper('deck',12,24,300,180)); createLabel('deck','over',0,0,50,20,true)
             for _,name in ipairs{'one','two'} do createLabel(name,0,0,50,20,true); lowerWindow(name) end",
        );
        assert_eq!(
            snapshot(&session)["mapBox"],
            json!({"parent":"deck","x":12,"y":24,"width":300,"height":180,"layer":1})
        );
        run("hideWindow('deck')");
        assert!(snapshot(&session)["mapBox"].is_null());
        run("showWindow('deck')");
        assert_eq!(snapshot(&session)["mapBox"]["parent"], "deck");
    }

    #[test]
    fn map_window_is_a_dockable_window() {
        let mut session = setup();
        session.profile.automation.borrow_mut().connected = true;
        let run = |session: &Session, code: &str| session.lua.load(code).exec().unwrap();
        let adjust = |session: &Session, dock: &str, position, size| {
            let windows = &session.profile.windows;
            mud_lua::geyser::adjust_user_window(&session.lua, windows, MAP_WINDOW, dock, position, size).unwrap();
        };
        run(
            &session,
            "resized=0; registerAnonymousEventHandler('sysUserWindowResizeEvent',function() resized=resized+1 end)
             assert(openMapWidget(5,6,300,180)); setMapWindowTitle('Coast')",
        );
        let view = snapshot(&session);
        let item = &view["items"][0];
        assert_eq!(
            [
                &item["name"],
                &item["title"],
                &item["dock"],
                &item["position"],
                &item["size"]
            ],
            [
                &json!(MAP_WINDOW),
                &json!("Coast"),
                &json!("floating"),
                &json!([5, 6]),
                &json!([300, 180])
            ]
        );
        assert_eq!(view["mapBox"]["parent"], MAP_WINDOW);
        assert_eq!(view["hiddenWindows"], json!([]));

        adjust(&session, "left", (0, 0), (250, 500));
        assert_eq!(snapshot(&session)["items"][0]["dock"], "left");
        // The script sees the new place, but no window of its own.
        run(
            &session,
            "local x,y,w,h=getMapWidgetGeometry(); assert(x==0 and y==0 and w==250 and h==500)
             assert(resized==0 and not windowType('Map window'))",
        );

        adjust(&session, "close", (0, 0), (0, 0));
        let view = snapshot(&session);
        assert!(view["mapBox"].is_null() && view["items"] == json!([]));
        assert_eq!(view["hiddenWindows"], json!([[MAP_WINDOW, "Coast"]]));
        run(&session, "assert(not getMapWidgetGeometry())");
        // A closed window takes no late report from the page.
        adjust(&session, "right", (1, 1), (9, 9));
        run(
            &session,
            "assert(openMapWidget()); assert(select(3,getMapWidgetGeometry())==250)",
        );
        assert_eq!(snapshot(&session)["mapBox"]["width"], 250);
        session.remote_echo = true;
        run(&session, "closeMapWidget()");
        assert_eq!(snapshot(&session)["hiddenWindows"], json!([]));
    }

    #[test]
    fn map_window_size_and_name_fallbacks() {
        let session = setup();
        session.lua.load("assert(openMapWidget('f'))").exec().unwrap();
        assert_eq!(snapshot(&session)["items"][0]["size"], json!([320, 280]));
        session
            .lua
            .load("openUserWindow('Map window',false,true)")
            .exec()
            .unwrap();
        let view = snapshot(&session);
        assert!(view["mapBox"].is_null());
        assert_eq!(view["items"].as_array().unwrap().len(), 1);
        assert!(view["items"][0]["holdsMap"].is_null());
    }

    #[test]
    fn map_window_leaves_the_page_and_returns() {
        let home = tempfile::tempdir().unwrap();
        let session = Session::new("widgets", home.path()).unwrap();
        session.lua.load("assert(openMapWidget(5,6,300,180))").exec().unwrap();
        let name = || Some(MAP_WINDOW.to_owned());
        own_window(&session, name(), None, Change::Out([10, 10, 700, 500]));
        let windows = &session.profile.windows;
        mud_lua::geyser::adjust_user_window(&session.lua, windows, MAP_WINDOW, "floating", (5, 6), (700, 470)).unwrap();
        assert_eq!(snapshot(&session)["items"][0]["size"], json!([700, 470]));
        own_window(&session, name(), None, Change::Back);
        assert_eq!(snapshot(&session)["items"][0]["size"], json!([300, 180]));
        assert!(!windows.borrow().user_window_sizes.contains_key(MAP_WINDOW));
    }

    #[test]
    fn nested_stack_and_visibility() {
        let session = setup();
        session
            .lua
            .load(
                r#"
            local box=Geyser.ScrollBox:new{name='box',x=12,y=20,width=200,height=80}
            local c=Geyser.MiniConsole:new({name='chat',x=10,y=5,width=120,height=60},box)
            c:echo('hello')
            local b=Geyser.Label:new{name='button',x=5,y=10,width=75,height=20}
            b:setClickCallback(function() end)
            lowerWindow('button')
            setBorderLeft(100)
        "#,
            )
            .exec()
            .unwrap();
        let view = snapshot(&session);
        assert_eq!(view["borders"][3], 100);
        assert_eq!(view["items"][0]["name"], "button");
        assert_eq!(view["items"][0]["click"], true);
        assert_eq!(view["items"][1]["name"], "box");
        let chat = &view["items"][2];
        assert_eq!(chat["parent"], "box");
        assert_eq!(chat["position"], json!([10, 5]));
        assert_eq!(chat["rows"][0][0]["text"], "hello");
        session.lua.load("hideWindow('box')").exec().unwrap();
        assert_eq!(snapshot(&session)["items"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn command_fields_hide_scripted_edits_when_offline_or_secret() {
        let mut session = setup();
        session
            .lua
            .load(
                r#"
            local line=Geyser.CommandLine:new{name="chat",x=5,y=2,width=140,height=24,stylesheet="color: red;"}
            line:setPlaceholder("Message")
            line:print("private draft")
        "#,
            )
            .exec()
            .unwrap();
        let view = snapshot(&session);
        let line = &view["items"][0];
        assert_eq!(line["kind"], "commandline");
        assert_eq!(line["placeholder"], "Message");
        assert_eq!(line["style"], "color: red;");
        assert!(!view.to_string().contains("private draft"));
        session.connect("local", 1234);
        assert_eq!(
            snapshot(&session)["items"][0]["editor"]["edit"]["text"],
            "private draft"
        );
        session.receive(b"\xff\xfb\x01").unwrap();
        session
            .lua
            .load("printCmdLine('private-main-edit');printCmdLine('chat','private-chat-edit')")
            .exec()
            .unwrap();
        let secret_view = snapshot(&session).to_string();
        assert!(!secret_view.contains("private-main-edit"));
        assert!(!secret_view.contains("private-chat-edit"));
        session.receive(b"\xff\xfc\x01").unwrap();
        assert_eq!(snapshot(&session)["main"]["edit"]["text"], "");
        // As in Mudlet the prompt only locks the main field: what a script
        // wrote to its own line meanwhile is shown once the prompt is over.
        assert_eq!(
            snapshot(&session)["items"][0]["editor"]["edit"]["text"],
            "private-chat-edit"
        );
        session.lua.load("hideWindow('chat')").exec().unwrap();
        assert_eq!(snapshot(&session)["items"], json!([]));
    }

    #[test]
    fn gauge_and_unicode_caps() {
        let session = setup();
        session
            .lua
            .load(
                r#"
            g=Geyser.Gauge:new{name='hp',x=0,y=0,width=200,height=20}
            g:setValue(25,100,'low')
            echo(g.front.name,string.rep('☀',4000))
        "#,
            )
            .exec()
            .unwrap();
        let view = snapshot(&session);
        let name = session.lua.load("return g.front.name").eval::<String>().unwrap();
        let bar = view["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["name"] == name)
            .unwrap();
        assert_eq!(bar["size"][0], 50);
        assert_eq!(bar["html"].as_str().unwrap().len(), 8190);
    }
}
