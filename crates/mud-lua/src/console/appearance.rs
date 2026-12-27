// Ported from Mudlet src/TLuaInterpreterUI.cpp at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2022 by Stephen Lyons,
// 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris Leacy,
// 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2023 by Lecker Kebap.
// GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Keep the label's text and pointer target independent of artwork transforms.
use super::{component, ret, warn, Args, Color, Lua, Ret, Windows};
use mlua::Table;

pub(crate) fn color(lua: &Lua, name: &str) -> Option<Color> {
    if let Some(hex) = name.strip_prefix('#') {
        if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            let [_, r, g, b] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
            return Some(Color::rgb(r, g, b));
        }
        return None;
    }
    let colors: Table = lua.globals().raw_get("color_table").ok()?;
    // Prefer exact custom entries, then handle SVG's case-insensitive names.
    let value: Table = colors.raw_get(name).ok().or_else(|| {
        colors
            .pairs::<String, Table>()
            .flatten()
            .find_map(|(key, v)| key.eq_ignore_ascii_case(name).then_some(v))
    })?;
    Some(Color::rgb(
        value.raw_get(1).ok()?,
        value.raw_get(2).ok()?,
        value.raw_get(3).ok()?,
    ))
}

pub(super) fn apply(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = a.string(1, "label name")?;
    if a.func() == "setLabelCustomCursor" {
        // Mudlet checks every argument's type, then the empty strings, then looks the label up.
        let path = a.string(2, "custom cursor location")?;
        if a.len() > 2 {
            a.int(3, "hot spot x-coordinate")?;
            a.int(4, "hot spot y-coordinate")?;
        }
        if name.is_empty() {
            return warn(lua, "a label cannot have an empty string as its name");
        }
        if path.is_empty() {
            return warn(lua, "custom cursor location cannot be an empty string");
        }
    }
    if name.is_empty() && a.func() == "setLabelCursor" {
        return warn(lua, "a label cannot have an empty string as its name");
    }
    let Some(label) = w.labels.get_mut(&name) else {
        if matches!(a.func(), "setLabelCursor" | "resetLabelCursor" | "setLabelCustomCursor") {
            return warn(lua, format!("label name '{name}' not found"));
        }
        return warn(lua, format!("label '{name}' not found"));
    };
    match a.func() {
        "setSvgTint" => {
            let tint = if let Some(name) = a.raw_string(2) {
                let Some(tint) = color(lua, &name) else {
                    return warn(lua, format!("'{name}' is not a valid color"));
                };
                tint
            } else {
                let mut rgb = [0; 3];
                for (i, which) in ["red", "green", "blue"].into_iter().enumerate() {
                    match component(a.int(i + 2, which)?, which) {
                        Ok(value) => rgb[i] = value,
                        Err(reason) => return warn(lua, reason),
                    }
                }
                Color::rgb(rgb[0], rgb[1], rgb[2])
            };
            label.svg_tint = Some(tint);
        }
        "resetSvgTint" => label.svg_tint = None,
        "setSvgRotation" => {
            let angle = a.number(2, "angle")?;
            if !angle.is_finite() {
                return warn(lua, "angle must be a finite number");
            }
            label.rotation = angle;
        }
        "setSvgShear" => {
            let x = a.number(2, "shearX")?;
            let y = a.number(3, "shearY")?;
            if !x.is_finite() {
                return warn(lua, "shearX must be a finite number");
            }
            if !y.is_finite() {
                return warn(lua, "shearY must be a finite number");
            }
            label.shear = (x, y);
        }
        "resetSvgRotation" => label.rotation = 0.,
        "resetSvgShear" => label.shear = (0., 0.),
        "resetSvgTransform" => {
            label.rotation = 0.;
            label.shear = (0., 0.);
        }
        "setLabelCursor" => {
            if let Some(shape) = a.raw_string(2) {
                if shape.trim().parse::<f64>().is_err() {
                    return warn(
                        lua,
                        format!("cursor shape '{shape}' not found. see https://wiki.mudlet.org/w/CursorShapes"),
                    );
                }
            }
            let shape = a.int(2, "cursortype")?;
            if !(-1..=21).contains(&shape) {
                return warn(
                    lua,
                    format!("cursor shape '{shape}' not found. see https://doc.qt.io/qt-5/qt.html#CursorShape-enum"),
                );
            }
            label.cursor = u8::try_from(shape).ok();
            label.custom_cursor = None;
        }
        "setLabelCustomCursor" => {
            let given = a.string(2, "custom cursor location")?;
            let path = given.replace('\\', "/");
            let (x, y) = if a.len() > 2 {
                (a.int(3, "hot spot x-coordinate")?, a.int(4, "hot spot y-coordinate")?)
            } else {
                (-1, -1)
            };
            if path.len() > 4096 || !super::image_available(lua, w.image_loadable, &path) {
                return warn(
                    lua,
                    format!("couldn't find custom cursor, is the location \"{given}\" correct?"),
                );
            }
            label.custom_cursor = Some((path, x, y));
            label.cursor = None;
        }
        _ => unreachable!(),
    }
    ret(lua, true)
}

pub(super) fn link_style(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = a.string(1, "label name")?;
    let Some(label) = w.labels.get_mut(&name) else {
        return warn(lua, format!("label '{name}' not found"));
    };
    match a.func() {
        "clearVisitedLinks" => label.visited_links.clear(),
        "resetLinkStyle" => label.link_style = None,
        _ => {
            let normal = if a.is_none_or_nil(2) {
                String::new()
            } else {
                a.string(2, "link color")?
            };
            let visited = if a.is_none_or_nil(3) {
                String::new()
            } else {
                a.string(3, "link visited color")?
            };
            let underline = a.is_none_or_nil(4) || a.boolean(4, "underline")?;
            if normal.len() > 64 || visited.len() > 64 {
                return warn(lua, "link color too long");
            }
            label.link_style = Some((normal, visited, underline));
        }
    }
    ret(lua, true)
}
