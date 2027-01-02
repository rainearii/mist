// Ported from Mudlet src/TLuaInterpreterUI.cpp at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2022 by Stephen Lyons,
// 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris Leacy,
// 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2023 by Lecker Kebap.
// GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Console write format and layout (Mudlet TLuaInterpreterUI).
use super::*;
use std::sync::OnceLock;

pub(super) fn text(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    let rgb = |pos, role: &str| -> Result<Color, ApiError> {
        let mut components = [0u8; 3];
        for (i, channel) in ["red", "green", "blue"].into_iter().enumerate() {
            let value = a.number(pos + i, &format!("{channel} {role} color component"))?;
            components[i] = value.clamp(0., 255.).round() as u8;
        }
        Ok(Color::rgb(components[0], components[1], components[2]))
    };
    let bg = rgb(2, "background")?;
    let fg = rgb(5, "foreground")?;
    let mut flags = Attr::empty();
    for (i, (attr, label)) in [
        (Attr::BOLD, "bold"),
        (Attr::UNDERLINE, "underline"),
        (Attr::ITALIC, "italic"),
        (Attr::STRIKEOUT, "strikeout"),
        (Attr::OVERLINE, "overline"),
        (Attr::REVERSE, "reverse"),
    ]
    .into_iter()
    .enumerate()
    {
        let pos = i + 8;
        if pos > 10 && pos > a.len() {
            break;
        }
        let enabled = match a.get(pos) {
            Some(Value::Boolean(b)) => *b,
            _ => {
                a.to_number(pos)
                    .ok_or_else(|| a.type_error(pos, &format!("{label} format"), "boolean or number", pos > 10))?
                    .abs()
                    > 1e-12
            }
        };
        flags.set(attr, enabled);
    }
    if a.len() >= 14 {
        match a.string_optional(14, "blink mode")?.as_str() {
            "none" => {}
            "slow" => flags.insert(Attr::BLINK),
            "fast" => flags.insert(Attr::FAST_BLINK),
            other => {
                return warn(
                    lua,
                    format!(r#"blink mode must be "none", "slow" or "fast", got "{other}""#),
                );
            }
        }
    }
    let Some(console) = w.console_mut(&name) else {
        // Mudlet answers false here, where its other window functions answer nil.
        return ret(lua, (false, format!("window '{name}' does not exist")));
    };
    // Unlike the individual attribute setters this leaves selected text alone.
    console.format = TChar::new(fg, bg, flags, 0);
    console.format.explicit_fg = true;
    console.format.explicit_bg = true;
    ret(lua, true)
}

pub(super) fn indent(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let name = window_name(a, 1)?;
    let columns = a.int(2, "wrapTo")?;
    let Some(console) = w.console_mut(&name) else {
        return not_found(lua, &name);
    };
    if columns < 0 {
        return warn(lua, format!("indent {columns} is not valid, it must be 0 or more"));
    }
    if a.func() == "setWindowWrapIndent" {
        console.buffer.wrap_indent = columns;
    } else {
        console.buffer.wrap_hanging_indent = columns;
    }
    ret(lua, true)
}

pub(super) fn wrap(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    // Mudlet words this one without the misplaced bracket of the shared check.
    if a.len() > 1 && a.raw_string(1).is_none() {
        return Err(a.type_error(1, "window name", "string", false));
    }
    let (name, pos) = leading_window_name(a, 1)?;
    let line = a.int(pos, "line")?;
    let Some(console) = w.console_mut(&name) else {
        return not_found(lua, &name);
    };
    let buffer = &mut console.buffer;
    if line < 0 || line as usize > buffer.lines.len() {
        let shown = if is_main(&name) { "main" } else { &name };
        return warn(lua, format!("line {line} does not exist in window \"{shown}\""));
    }
    buffer.wrap_line(line, buffer.wrap_at, buffer.wrap_indent, buffer.wrap_hanging_indent);
    let splits = std::mem::take(&mut buffer.splits);
    if let (true, Some(layout)) = (is_main(&name), &w.active_line) {
        layout.wrapped(&splits);
    }
    ret(lua, true)
}

pub(super) fn border(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    if a.func() == "getBorderColor" {
        let [r, g, b] = w.border_color.unwrap_or([0; 3]);
        return ret(lua, (r, g, b));
    }
    let mut rgb = [0u8; 3];
    for (i, name) in ["red", "green", "blue"].into_iter().enumerate() {
        match component(a.int(i + 1, name)?, name) {
            Ok(value) => rgb[i] = value,
            Err(error) => return warn(lua, error),
        }
    }
    w.border_color = Some(rgb);
    ret(lua, true)
}

#[cfg(windows)]
fn windows_fonts(names: &mut BTreeSet<String>) {
    use windows_sys::Win32::Graphics::Gdi::{
        EnumFontFamiliesExW, GetDC, ReleaseDC, DEFAULT_CHARSET, LOGFONTW, TEXTMETRICW,
    };
    unsafe extern "system" fn add(font: *const LOGFONTW, _: *const TEXTMETRICW, _: u32, data: isize) -> i32 {
        // SAFETY: GDI calls this synchronously with the LOGFONTW and our live set.
        let face = unsafe { &(*font).lfFaceName };
        let len = face.iter().position(|&ch| ch == 0).unwrap_or(face.len());
        if let Ok(name) = String::from_utf16(&face[..len]) {
            if !name.is_empty() && !name.starts_with('@') && !name.chars().any(char::is_control) {
                unsafe { &mut *(data as *mut BTreeSet<String>) }.insert(name);
            }
        }
        1
    }
    // SAFETY: the desktop DC is released on this thread after enumeration.
    unsafe {
        let dc = GetDC(std::ptr::null_mut());
        if !dc.is_null() {
            let query = LOGFONTW {
                lfCharSet: DEFAULT_CHARSET,
                ..Default::default()
            };
            EnumFontFamiliesExW(dc, &query, Some(add), names as *mut _ as isize, 0);
            ReleaseDC(std::ptr::null_mut(), dc);
        }
    }
}

// GDI or Fontconfig reports the host's installed families. CSS generic names are
// usable even on hosts without Fontconfig. Cache the inventory per process.
pub(crate) fn families() -> &'static BTreeSet<String> {
    static FAMILIES: OnceLock<BTreeSet<String>> = OnceLock::new();
    FAMILIES.get_or_init(|| {
        let mut names: BTreeSet<_> = [
            "Bitstream Vera Sans",
            "Bitstream Vera Sans Mono",
            // Mudlet ships this family, so packages may always select it.
            "Ubuntu Mono",
            "monospace",
            "sans-serif",
            "serif",
            "system-ui",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        #[cfg(windows)]
        windows_fonts(&mut names);
        #[cfg(unix)]
        if let Ok(output) = std::process::Command::new("/usr/bin/fc-list")
            .args(["-f", "%{family}\\n"])
            .output()
        {
            if output.status.success() {
                for family in String::from_utf8_lossy(&output.stdout)
                    .split([',', '\n'])
                    .map(str::trim)
                {
                    if !family.is_empty() && family.len() <= 256 && !family.chars().any(char::is_control) {
                        names.insert(family.to_owned());
                    }
                }
            }
        }
        names
    })
}

impl Windows {
    pub fn add_fonts(&mut self, families: Vec<String>) {
        if !families.is_empty() {
            self.package_fonts.extend(families);
            self.fonts_added += 1;
        }
    }
}

pub(super) fn fonts(lua: &Lua, w: &mut Windows, _: &Args) -> Ret {
    let fonts = lua.create_table()?;
    for name in families().iter().chain(&w.package_fonts) {
        fonts.raw_set(name.as_str(), true)?;
    }
    ret(lua, fonts)
}

// Qt reads trailing style words of a family name ("DejaVu Sans Mono Bold")
// as weight and slant, so the family stays the base one.
fn family_of<'a>(own: &'a BTreeSet<String>, requested: &str) -> Option<&'a String> {
    const STYLES: [&str; 12] = [
        "thin", "light", "regular", "normal", "medium", "demibold", "semibold", "bold", "black", "heavy", "italic",
        "oblique",
    ];
    let mut name = requested;
    loop {
        if let Some(family) = own.iter().chain(families()).find(|n| n.eq_ignore_ascii_case(name)) {
            return Some(family);
        }
        let (rest, word) = name.rsplit_once(' ')?;
        if !STYLES.iter().any(|style| style.eq_ignore_ascii_case(word)) {
            return None;
        }
        name = rest.trim_end();
    }
}

pub(super) fn font(lua: &Lua, w: &mut Windows, a: &Args) -> Ret {
    let (name, pos) = leading_window_name(a, 1)?;
    let requested = a.string(pos, "name")?;
    if requested.contains('\0') {
        return warn(lua, "font name must not contain a NUL character");
    }
    if requested.trim().is_empty() {
        return warn(lua, "font must not be empty");
    }
    let Some(family) = family_of(&w.package_fonts, requested.trim()).cloned() else {
        return warn(lua, format!("font '{requested}' is not available"));
    };
    if let Some(console) = w.console_mut(&name) {
        if is_main(&name) || console.is_buffer {
            console.font_family = family;
        } else {
            let previous = script_font(w, &name).expect("sub-console");
            // Family changes use the size under the current console rule.
            let size = crate::geyser::console_rule(w, &name).1.unwrap_or(previous.1);
            if previous.0 != family || previous.1 != size {
                crate::geyser::set_console_font(w, &name, (family, size), true);
            }
        }
    } else if let Some(label) = w.labels.get_mut(&name) {
        label.font_family = Some(family);
    } else {
        return not_found(lua, &name);
    }
    ret(lua, true)
}
