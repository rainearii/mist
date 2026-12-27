//! The menu of a profile tab. It is a menu of the desktop, because the strip is a view of
//! its own only one tab high and would cut off anything the page draws.
use super::{tab_model::Model, Result};
use serde_json::json;
use tauri::{
    menu::{ContextMenu, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
    AppHandle, Manager, PhysicalPosition, PhysicalSize, Webview,
};

const PREFIX: &str = "tab-menu";

#[derive(Debug, PartialEq)]
pub enum Entry {
    /// Label, action of `profile_tabs` and its target.
    Item(String, &'static str, String),
    Sub(&'static str, Vec<Entry>),
    Line,
}

/// The other windows, as places for a tab of window `group`.
pub fn windows(model: &Model, group: &str) -> Vec<Entry> {
    let view = model.view(group);
    let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_owned();
    let rows = view["windows"].as_array().into_iter().flatten();
    rows.map(|row| {
        Entry::Item(
            format!("To the window of {}", text(&row["name"])),
            "move",
            text(&row["id"]),
        )
    })
    .collect()
}

/// What the player can do with tab `id`. Entries that would do nothing are left out.
pub fn entries(model: &Model, id: &str) -> Result<Vec<Entry>> {
    let group = model.group(id).ok_or("Missing tab")?;
    let view = model.view(&group);
    let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_owned();
    let rows = view["tabs"].as_array().into_iter().flatten();
    let tabs: Vec<(String, String)> = rows.map(|row| (text(&row["id"]), text(&row["name"]))).collect();
    let index = tabs.iter().position(|tab| tab.0 == id).ok_or("Missing tab")?;
    let split: Vec<&str> = view["split"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str())
        .collect();
    let shared = split.contains(&id);
    let item = |label: &str, action, target: &str| Entry::Item(label.into(), action, target.into());

    let beside = tabs
        .iter()
        .filter(|(other, _)| !(shared && split.contains(&other.as_str())))
        .filter(|(other, _)| model.clone().beside(id, other).is_ok())
        .map(|(other, name)| item(name, "beside", other))
        .collect::<Vec<_>>();
    let mut places = Vec::new();
    if index > 0 {
        places.push(item("Left", "reorder", &tabs[index - 1].0));
    }
    if index + 1 < tabs.len() {
        // The target is the tab it comes to stand before; none is the end.
        places.push(item("Right", "reorder", tabs.get(index + 2).map_or("", |tab| &tab.0)));
    }
    if index > 1 {
        places.push(item("To start", "reorder", &tabs[0].0));
    }
    if index + 2 < tabs.len() {
        places.push(item("To end", "reorder", ""));
    }
    let windows = windows(model, &group);
    if !places.is_empty() && !windows.is_empty() {
        places.push(Entry::Line);
    }
    places.extend(windows);

    let mut all = Vec::new();
    if !beside.is_empty() {
        all.push(Entry::Sub("Show beside", beside));
    }
    if shared {
        all.push(item("Show on its own", "alone", ""));
    }
    if tabs.len() > 1 {
        all.push(item("Detach to new window", "detach", ""));
    }
    if !places.is_empty() {
        all.push(Entry::Sub("Move", places));
    }
    if !all.is_empty() {
        all.push(Entry::Line);
    }
    all.push(item("Close", "close", ""));
    Ok(all)
}

fn build(
    app: &AppHandle,
    group: &str,
    id: &str,
    entries: &[Entry],
) -> tauri::Result<Vec<Box<dyn IsMenuItem<tauri::Wry>>>> {
    // An & in a menu text marks the next letter as its key.
    let plain = |text: &str| text.replace('&', "&&");
    entries
        .iter()
        .map(|entry| -> tauri::Result<Box<dyn IsMenuItem<tauri::Wry>>> {
            Ok(match entry {
                Entry::Item(label, action, target) => {
                    let key = [PREFIX, group, action, id, target].join("/");
                    Box::new(MenuItem::with_id(app, key, plain(label), true, None::<&str>)?)
                }
                Entry::Sub(label, inner) => {
                    let inner = build(app, group, id, inner)?;
                    let inner = inner.iter().map(|item| &**item).collect::<Vec<_>>();
                    Box::new(Submenu::with_items(app, label, true, &inner)?)
                }
                Entry::Line => Box::new(PredefinedMenuItem::separator(app)?),
            })
        })
        .collect()
}

/// Shows the menu at `at`, screen pixels from the corner of the strip as "x,y", or at the
/// pointer, and returns when it closes.
/// Call it without the layout lock and not on the main thread: the main thread runs the open menu.
pub fn show(strip: &Webview, group: &str, id: &str, entries: &[Entry], at: Option<&str>) -> Result<()> {
    let at = at
        .map(|at| {
            at.split_once(',')
                .and_then(|(x, y)| Some((x.parse::<i32>().ok()?, y.parse::<i32>().ok()?)))
                .ok_or("Invalid menu position")
        })
        .transpose()?;
    let shown = || -> tauri::Result<()> {
        let items = build(strip.app_handle(), group, id, entries)?;
        let items = items.iter().map(|item| &**item).collect::<Vec<_>>();
        let menu = Menu::with_items(strip.app_handle(), &items)?;
        let window = strip.window();
        let place = match at {
            // The strip can lie below the toolbar of the game.
            Some((x, y)) => {
                let corner = strip.position()?;
                PhysicalPosition::new(corner.x + x, corner.y + y)
            }
            None => {
                let (corner, size) = (window.inner_position()?, window.inner_size()?);
                // Windows does not always tell where the pointer is.
                let pointer = window.cursor_position().ok();
                within(pointer.map(|at| (at.x as i32 - corner.x, at.y as i32 - corner.y)), size)
            }
        };
        menu.popup_at(window, place)
    };
    shown().map_err(|e| e.to_string())
}

/// Where a menu opens in a window of `size` for a pointer at `at`. The pointer is elsewhere
/// when the player used the keyboard, or unknown.
fn within(at: Option<(i32, i32)>, size: PhysicalSize<u32>) -> PhysicalPosition<i32> {
    at.filter(|(x, y)| (0..size.width as i32).contains(x) && (0..size.height as i32).contains(y))
        .unwrap_or_default()
        .into()
}

/// Hands the choice to the strip, which asks before it closes a game and keeps actions in order.
pub fn chosen(app: &AppHandle, event: &MenuEvent) {
    let mut parts = event.id().as_ref().split('/');
    let (Some(PREFIX), Some(group), Some(action), Some(id), Some(target)) =
        (parts.next(), parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return;
    };
    if let Some(strip) = app.get_webview(&format!("strip-{group}")) {
        let detail = json!({"action": action, "id": id, "target": target});
        let _ = strip.eval(format!(
            "window.dispatchEvent(new CustomEvent('mist-tab-menu',{{detail:{detail}}}))"
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One line per entry, submenus indented.
    fn text(model: &Model, id: &str) -> Vec<String> {
        fn lines(entries: &[Entry], indent: &str, out: &mut Vec<String>) {
            for entry in entries {
                match entry {
                    Entry::Item(label, action, target) => out.push(format!("{indent}{label}={action}:{target}")),
                    Entry::Sub(label, inner) => {
                        out.push(format!("{indent}{label}>"));
                        lines(inner, "  ", out);
                    }
                    Entry::Line => out.push(format!("{indent}-")),
                }
            }
        }
        let mut out = Vec::new();
        lines(&entries(model, id).unwrap(), "", &mut out);
        out
    }

    fn row(names: &[&str]) -> Model {
        let mut model = Model::default();
        for name in names {
            model.add("left", name, &name.to_uppercase()).unwrap();
        }
        model
    }

    #[test]
    fn a_lone_tab_can_only_close() {
        assert_eq!(text(&row(&["a"]), "a"), ["Close=close:"]);
        assert!(entries(&row(&["a"]), "x").is_err());
    }

    #[test]
    fn a_game_page_can_only_ask_for_the_other_windows() {
        let mut model = row(&["a", "b"]);
        assert_eq!(windows(&model, "left"), []);
        model.add("right", "c", "C").unwrap();
        let there = |name: &str, group: &str| Entry::Item(format!("To the window of {name}"), "move", group.into());
        assert_eq!(windows(&model, "left"), [there("C", "right")]);
        assert_eq!(windows(&model, "right"), [there("B", "left")]);
    }

    #[test]
    fn a_menu_opens_at_the_pointer_or_in_the_corner() {
        let size = PhysicalSize::new(800, 600);
        let place = |x, y| <(i32, i32)>::from(within(Some((x, y)), size));
        assert_eq!(place(20, 30), (20, 30));
        assert_eq!(place(-1, 30), (0, 0));
        assert_eq!(place(20, 600), (0, 0));
        assert_eq!(<(i32, i32)>::from(within(None, size)), (0, 0));
    }

    #[test]
    fn the_menu_offers_only_moves_that_change_something() {
        let mut model = row(&["a", "b", "c", "d"]);
        assert_eq!(
            text(&model, "a"),
            [
                "Show beside>",
                "  B=beside:b",
                "  C=beside:c",
                "  D=beside:d",
                "Detach to new window=detach:",
                "Move>",
                "  Right=reorder:c",
                "  To end=reorder:",
                "-",
                "Close=close:"
            ]
        );
        let moves = |model: &Model, id| -> Vec<String> {
            text(model, id)
                .into_iter()
                .filter(|line| line.contains("=reorder"))
                .collect()
        };
        assert_eq!(
            moves(&model, "c"),
            ["  Left=reorder:b", "  Right=reorder:", "  To start=reorder:a"]
        );
        assert_eq!(moves(&model, "d"), ["  Left=reorder:c", "  To start=reorder:a"]);
        model.add("right", "e", "E").unwrap();
        assert_eq!(
            text(&model, "e"),
            ["Move>", "  To the window of D=move:left", "-", "Close=close:"]
        );
        assert!(text(&model, "a")
            .join("\n")
            .contains("To end=reorder:\n  -\n  To the window of E=move:right"));
    }

    #[test]
    fn games_side_by_side_can_leave_and_a_full_window_takes_no_more() {
        let beside = |model: &Model, id| -> Vec<String> {
            text(model, id)
                .into_iter()
                .filter(|line| line.contains("=beside"))
                .collect()
        };
        let mut model = row(&["a", "b", "c", "d", "e", "f"]);
        model.beside("a", "b").unwrap();
        assert_eq!(beside(&model, "a").len(), 4);
        assert!(text(&model, "a").contains(&"Show on its own=alone:".into()));
        assert!(!text(&model, "c").contains(&"Show on its own=alone:".into()));
        model.beside("c", "a").unwrap();
        model.beside("d", "a").unwrap();
        assert_eq!(beside(&model, "a"), [""; 0]);
        // Two games outside the shared window can still start their own.
        assert_eq!(beside(&model, "e"), ["  F=beside:f"]);
    }
}
