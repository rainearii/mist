// Ported from Mudlet src/TLuaInterpreterUI.cpp at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2022 by Stephen Lyons,
// 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris Leacy,
// 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2023 by Lecker Kebap.
// GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Console buffer management and Mudlet selection queries.
use super::*;

pub(super) fn create(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = a.string(1, "name")?;
    if w.labels.contains_key(&name) {
        return ret(lua, (false, format!("label with the name '{name}' already exists")));
    }
    // As Host::createBuffer, only what is registered counts: "main" and "" are free.
    if w.consoles.contains_key(&name) || w.widgets.items.contains_key(&name) {
        return warn(
            lua,
            format!("a miniconsole/userwindow with the name '{name}' already exists"),
        );
    }
    let mut c = Console::new();
    c.is_buffer = true;
    // Never painted, so it starts without a scroll bar; scripts may still set the flag.
    c.scroll_bar = false;
    c.buffer.wide_ambiguous = w.main.buffer.wide_ambiguous;
    c.buffer.wrap_at = w.main.buffer.wrap_at;
    c.buffer.wrap_indent = w.main.buffer.wrap_indent;
    c.buffer.wrap_hanging_indent = w.main.buffer.wrap_hanging_indent;
    w.consoles.insert(name, c);
    ret(lua, true)
}

pub(super) fn paste_window(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = a.string(1, "window name")?;
    // Mudlet pastes into sub-consoles only, never into the main one.
    let Some(c) = w.consoles.get_mut(&name) else {
        return if name.is_empty() {
            not_found(lua, &name)
        } else {
            crate::geyser::unavailable_window(lua, w, &name)
        };
    };
    c.paste(&w.clipboard);
    ret(lua, true)
}

pub(super) fn size(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    if a.func() == "getConsoleBufferSize" {
        let name = window_name(a, 1)?;
        let Some(c) = w.console(&name) else {
            return not_found(lua, &name);
        };
        return ret(lua, (c.buffer.lines_limit(), c.buffer.batch_delete_size()));
    }
    let (name, i) = if a.len() > 3 || (a.len() == 3 && !matches!(a.get(3), Some(Value::Boolean(_)))) {
        (window_name(a, 1)?, 2)
    } else {
        (String::new(), 1)
    };
    let limit = a.int(i, "linesLimit")?.max(0) as usize;
    let batch = a.int(i + 1, "sizeOfBatchDeletion")?.max(0) as usize;
    let maximum = a.truthy(i + 2);
    let Some(c) = w.console_mut(&name) else {
        return not_found(lua, &name);
    };
    if maximum && !is_main(&name) {
        return warn(lua, "useMaximum parameter is only supported for the main console");
    }
    c.buffer.set_buffer_size(
        if maximum {
            mud_core::buffer::MAX_LINES_LIMIT
        } else {
            limit
        },
        batch,
    );
    ret(lua, true)
}

pub(super) fn prompt(lua: &Lua, w: &mut Windows, _: &Args) -> Ret {
    let pos = w.main.cursor().y;
    let rows = &w.main.buffer.lines;
    let engine_line_gone =
        w.engine_cursor.is_some_and(|y| y >= rows.len()) && pos as usize >= rows.len().saturating_sub(1);
    let prompt = rows
        .get(pos as usize)
        .filter(|_| !engine_line_gone)
        .map(|line| line.prompt)
        .unwrap_or(w.processing_prompt);
    ret(lua, prompt)
}

pub(super) fn color(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let ansi = a.func().starts_with("isAnsi");
    let bg = a.func().contains("Bg");
    let name = if ansi { "main".to_owned() } else { window_name(a, 1)? };
    let index = if ansi { a.int(1, "ANSI color")? } else { 0 };
    let Some(c) = w.console(&name) else {
        return not_found(lua, &name);
    };
    let pos = c.selected().0;
    let Some(cell) = c
        .buffer
        .lines
        .get(pos.y as usize)
        .and_then(|line| line.format.get(pos.x as usize))
    else {
        return if ansi {
            warn(lua, "current selection invalid in window 'main'")
        } else {
            nothing()
        };
    };
    let cell = c.displayed_format(*cell);
    let actual = if bg { cell.bg } else { cell.fg };
    if !ansi {
        return ret(lua, (actual.r, actual.g, actual.b));
    }
    // Mudlet indexes bright/normal pairs starting with bright black.
    let palette = &c.buffer.palette;
    let target = match index {
        0 => {
            if bg {
                palette.bg
            } else {
                palette.fg
            }
        }
        1..=16 => palette.ansi[((index - 1) / 2 + 8 * (index % 2)) as usize],
        _ => return warn(lua, format!("ANSI color {index} out of range (0 to 16)")),
    };
    ret(lua, (actual.r, actual.g, actual.b) == (target.r, target.g, target.b))
}

pub(super) fn background(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    if is_main(&name) {
        let color = w.main.bg;
        return ret(lua, (color.r, color.g, color.b, color.a));
    }
    if let Some((kinds, _)) = crate::geyser::unfilled_kinds(&w.widgets, &name) {
        return warn(
            lua,
            format!("'{name}' is {kinds}, whose background color cannot be read back"),
        );
    }
    if let Some(item) = w.widgets.items.get(&name) {
        let [r, g, b, alpha] = item.fill;
        return ret(lua, (r, g, b, alpha));
    }
    let Some(c) = w.console(&name) else {
        return warn(lua, format!("window '{name}' does not exist"));
    };
    let color = c.bg;
    ret(lua, (color.r, color.g, color.b, color.a))
}

pub(super) fn grid(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    if a.func() == "getMainConsoleWidth" {
        // Packages size their side panels by what this leaves of the window,
        // so a wrap that fills the window must not count.
        let (advance, _) = font_metrics(w.main.font_size);
        return ret(lua, i64::from(advance) * (i64::from(w.chosen_wrap()) + 1));
    }
    let name = window_name(a, 1)?;
    let Some((cols, rows)) = grid_size(w, &name) else {
        if w.console(&name).is_some() {
            // A buffer is never laid out, and Mudlet reports its unset grid
            // size (QSize() is -1 by -1) rather than "not found".
            return ret(lua, -1);
        }
        return not_found(lua, &name);
    };
    ret(lua, if a.func() == "getColumnCount" { cols } else { rows })
}

/// Whether the console is scrolled back, which shows its second pane.
pub(crate) fn is_split(c: &Console) -> bool {
    c.scroll_row.is_some_and(|row| row < c.buffer.last_line_number())
}

pub(crate) fn grid_size(w: &Windows, name: &str) -> Option<(i32, i32)> {
    if is_main(name) {
        return Some(w.frame_grid());
    }
    let c = w.console(name)?;
    let item = w.widgets.items.get(name);
    let size = w
        .user_window_sizes
        .get(name)
        .copied()
        .or_else(|| item.map(|v| v.size))?;
    let input = item.is_some_and(|item| item.command_line);
    let split = item.is_none_or(|item| matches!(item.kind, "miniconsole" | "userwindow")) && is_split(c);
    Some(pane_grid(size, c.font_size, input, split))
}

pub(crate) fn pane_grid((x, y): (i32, i32), points: i32, input: bool, split: bool) -> (i32, i32) {
    let (width, height) = font_metrics(points);
    // A window's own command line takes one text row and its frame.
    let pane = (y.max(0) - if input { height + 6 } else { 0 }).max(0);
    // Scrolled back, a mini console or user window shows a second pane
    // below a 3px handle; Mudlet's upper pane keeps 6 of every 8 pixels
    // left, rounded half up (TNullConsoleFrontend::reportGridSize).
    let pane = if split {
        ((i64::from(pane - 3).max(0) * 6 + 4) / 8) as i32
    } else {
        pane
    };
    (x.max(0) / width, pane / height)
}
