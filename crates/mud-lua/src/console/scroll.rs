// Ported from Mudlet src/TLuaInterpreterUI.cpp at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2022 by Stephen Lyons,
// 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris Leacy,
// 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2023 by Lecker Kebap.
// GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Console view controls. Scrolling never changes the script editing cursor.
use super::*;

pub(super) fn control(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let action = a.func();
    let named = match action {
        "scrollTo" => a.len() > 1 || (!a.is_empty() && a.to_number(1).is_none()),
        "scrollUp" | "scrollDown" => matches!(a.get(1), Some(Value::String(_))),
        _ => true,
    };
    let name = if named { window_name(a, 1)? } else { String::new() };
    let pos = 1 + usize::from(named);
    if matches!(action, "getScrollBarVisible" | "enableScrollBar" | "disableScrollBar") {
        let visible = if let Some(c) = w.console_mut(&name) {
            &mut c.scroll_bar
        } else if let Some(widget) = w
            .widgets
            .items
            .get_mut(&name)
            .filter(|item| matches!(item.kind, "miniconsole" | "userwindow"))
        {
            // Labels, scroll boxes, text edits and command lines have no console scroll bar.
            &mut widget.scroll_bar
        } else {
            return not_found(lua, &name);
        };
        if action == "getScrollBarVisible" {
            // Mudlet answers with the flag itself, for a buffer too.
            return ret(lua, *visible);
        }
        *visible = action == "enableScrollBar";
        return ret(lua, ());
    }
    // Mudlet reads the line number before it looks for the window.
    if action == "scrollTo" && a.len() >= pos {
        a.int(pos, "line to scroll to")?;
    }
    let Some(c) = w.console_mut(&name) else {
        if matches!(action, "scrollUp" | "scrollDown") {
            return warn(lua, "window does not exist");
        }
        return not_found(lua, &name);
    };
    let last = c.buffer.last_line_number();
    let current = c.scroll_row.unwrap_or(last).min(last);
    let target = match action {
        "timeStampsEnabled" => return ret(lua, c.show_timestamps),
        "enableTimeStamps" | "disableTimeStamps" => {
            let enable = action == "enableTimeStamps";
            if c.show_timestamps == enable {
                // Mudlet quotes whatever name was given, "main" included.
                let label = if name.is_empty() {
                    "main".to_string()
                } else {
                    format!("\"{name}\"")
                };
                let reason = if enable { "already" } else { "not" };
                return warn(lua, format!("timestamps were {reason} enabled for the {label} console"));
            }
            c.show_timestamps = enable;
            return ret(lua, true);
        }
        "getScroll" => return ret(lua, c.reported_scroll()),
        "scrollTo" if a.len() < pos => None,
        "scrollTo" => {
            let n = a.int(pos, "line to scroll to")?;
            if n < 0 {
                Some(last.saturating_sub(n.unsigned_abs() as usize))
            } else {
                ((n as usize) < last).then_some(n as usize)
            }
        }
        _ => {
            let delta = a.to_number(pos).unwrap_or(1.0) as isize;
            let step = if action == "scrollUp" {
                delta.saturating_neg()
            } else {
                delta
            };
            // Reaching the last line closes the split, as scrollTo does.
            let n = current.saturating_add_signed(step);
            (n < last).then_some(n)
        }
    };
    if !c.is_buffer && c.scrolling_enabled {
        c.scroll_to(target);
    }
    ret(lua, ())
}
