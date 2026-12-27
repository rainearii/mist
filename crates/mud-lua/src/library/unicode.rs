//! Code point operations for profile strings. Console selections separately use UTF-16.
use icu_casemap::CaseMapper;
use mlua::{Lua, LuaString, Value, Variadic};
use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthChar;

// Lua's display helpers measure individual scalars. A width index counts
// scalars, whereas a truncation boundary is an inclusive Lua byte offset.
fn columns(c: char, ambiguous: i32, fallback: i32) -> i64 {
    match c.width() {
        // luautf8 gives control codes one position. Zero-width marks use the fallback.
        None => 1,
        Some(0) => fallback.into(),
        Some(1) if c.width_cjk() == Some(2) => ambiguous.into(),
        Some(n) => n as i64,
    }
}

fn reverse_marks(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut end = s.len();
    for (at, c) in s.char_indices().rev() {
        if !unicode_normalization::char::is_combining_mark(c) {
            result.push_str(&s[at..end]);
            end = at;
        }
    }
    result.push_str(&s[..end]);
    result
}

// Lua strings can carry UTF-16 surrogate values as three bytes. Keep them
// as bytes here; Rust text operations must continue rejecting them.
fn append_code(out: &mut Vec<u8>, n: u32) -> mlua::Result<()> {
    if let Some(ch) = char::from_u32(n) {
        out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
    } else if (0xd800..=0xdfff).contains(&n) {
        out.extend_from_slice(&[0xed, 0x80 | ((n >> 6) & 63) as u8, 0x80 | (n & 63) as u8]);
    } else {
        return Err(mlua::Error::runtime("invalid code point"));
    }
    Ok(())
}

// luautf8 uses decimal for %u as well as bare numbers. Only %x is hex.
fn escape(mut input: &str) -> mlua::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len());
    while let Some((text, suffix)) = input.split_once('%') {
        out.extend_from_slice(text.as_bytes());
        let prefix = suffix
            .chars()
            .next()
            .ok_or_else(|| mlua::Error::runtime("unfinished escape"))?;
        input = &suffix[prefix.len_utf8()..];
        let radix = match prefix {
            'x' | 'X' if !input.is_empty() => 16,
            'u' | 'U' if !input.is_empty() => 10,
            '0'..='9' | '{' => {
                input = suffix;
                10
            }
            literal => {
                append_code(&mut out, literal as u32)?;
                continue;
            }
        };
        let braced = input.starts_with('{');
        if braced {
            input = &input[1..];
        }
        let end = input.find(|c: char| !c.is_digit(radix)).unwrap_or(input.len());
        let value = u32::from_str_radix(&input[..end], radix)
            .ok()
            .ok_or_else(|| mlua::Error::runtime("invalid Unicode escape"))?;
        append_code(&mut out, value)?;
        input = &input[end..];
        if braced {
            input = input
                .strip_prefix('}')
                .ok_or_else(|| mlua::Error::runtime("unfinished escape"))?;
        }
    }
    out.extend_from_slice(input.as_bytes());
    Ok(out)
}

// luautf8 maps one scalar at a time, including titlecase. Expanding ß
// into two letters would also change offsets used by subsequent scripts.
fn case_function(lua: &Lua, map: impl Fn(char) -> char + 'static) -> mlua::Result<mlua::Function> {
    lua.create_function(move |lua, value: Value| {
        let code = match value {
            Value::String(text) => {
                let mapped: String = text.to_str()?.chars().map(&map).collect();
                return Ok(Value::String(lua.create_string(mapped)?));
            }
            Value::Integer(n) => u32::try_from(n).ok(),
            Value::Number(n) if n.fract() == 0.0 && (0.0..=0x10ffff as f64).contains(&n) => Some(n as u32),
            Value::Number(_) => None,
            _ => return Err(mlua::Error::runtime("number/string expected")),
        };
        let scalar = code
            .and_then(char::from_u32)
            .ok_or_else(|| mlua::Error::runtime("invalid code point"))?;
        Ok(Value::Number(f64::from(u32::from(map(scalar)))))
    })
}

pub(super) fn register(lua: &Lua) -> mlua::Result<()> {
    let api = lua.create_table()?;
    api.set(
        "escape",
        lua.create_function(|lua, s: String| lua.create_string(escape(&s)?))?,
    )?;
    api.set(
        "measure",
        lua.create_function(|_, (s, start, end, lax): (LuaString, usize, usize, bool)| {
            let bytes = s.as_bytes();
            let Some(tail) = bytes.get(start..) else {
                return Err(mlua::Error::runtime("invalid index"));
            };
            let limit = end.saturating_sub(start).min(tail.len());
            // Validate characters starting in range, even when the last one
            // extends beyond the ending byte. Ignore errors after the range.
            if !lax {
                let sample = &tail[..tail.len().min(limit + 3)];
                if let Err(e) = std::str::from_utf8(sample) {
                    if e.valid_up_to() < limit {
                        return Ok((None, Some(start + e.valid_up_to() + 1)));
                    }
                }
            }
            let count = tail[..limit]
                .iter()
                .enumerate()
                .filter(|&(i, b)| i == 0 || b & 0xc0 != 0x80)
                .count();
            Ok((Some(count), None))
        })?,
    )?;
    api.set(
        "invalidoffset",
        lua.create_function(|_, (s, pos): (LuaString, Option<i64>)| {
            let bytes = s.as_bytes();
            let len = bytes.len() as i64;
            let start = match pos.unwrap_or(0) {
                n if n < 0 => (len + n).max(0),
                n => (n - 1).clamp(0, len),
            } as usize;
            Ok(std::str::from_utf8(&bytes[start..])
                .err()
                .map(|e| start + e.valid_up_to() + 1))
        })?,
    )?;
    api.set(
        "clean",
        lua.create_function(|lua, (s, replacement): (LuaString, Option<String>)| {
            let bytes = s.as_bytes();
            let replacement = replacement.as_deref().unwrap_or("�");
            let mut out = String::new();
            let mut in_bad_run = false;
            for chunk in bytes.utf8_chunks() {
                if !chunk.valid().is_empty() {
                    in_bad_run = false;
                    out.push_str(chunk.valid());
                }
                if !chunk.invalid().is_empty() && !in_bad_run {
                    // Bound amplification from repeated long replacement strings.
                    if out.len() + replacement.len() > bytes.len() + 16 * 1024 * 1024 {
                        return Err(mlua::Error::runtime("replacement output too large"));
                    }
                    out.push_str(replacement);
                    in_bad_run = true;
                }
            }
            let clean = out.as_bytes() == &*bytes;
            Ok((lua.create_string(out)?, clean))
        })?,
    )?;
    api.set(
        "isnfc",
        lua.create_function(|_, s: String| Ok(unicode_normalization::is_nfc(&s)))?,
    )?;
    api.set(
        "char",
        lua.create_function(|lua, codes: Variadic<u32>| {
            let mut out = Vec::with_capacity(codes.len());
            for code in codes {
                append_code(&mut out, code)?;
            }
            lua.create_string(out)
        })?,
    )?;
    let mapper = CaseMapper::new();
    api.set("upper", case_function(lua, move |c| mapper.simple_uppercase(c))?)?;
    api.set("lower", case_function(lua, move |c| mapper.simple_lowercase(c))?)?;
    api.set("title", case_function(lua, move |c| mapper.simple_titlecase(c))?)?;
    api.set("fold", case_function(lua, move |c| mapper.simple_fold(c))?)?;
    api.set(
        "ncasecmp",
        lua.create_function(move |_, (a, b): (LuaString, LuaString)| {
            let fold = |c| mapper.simple_fold(c);
            let order = a.to_str()?.chars().map(fold).cmp(b.to_str()?.chars().map(fold));
            Ok(order as i8)
        })?,
    )?;
    api.set(
        "reverse",
        lua.create_function(|lua, (s, raw): (LuaString, Option<bool>)| {
            if !raw.unwrap_or(false) {
                return lua.create_string(reverse_marks(&s.to_str()?));
            }
            let bytes = s.as_bytes();
            let mut out = Vec::with_capacity(bytes.len());
            let mut end = bytes.len();
            while end > 0 {
                let mut start = end - 1;
                while start > 0 && bytes[start] & 0xc0 == 0x80 {
                    start -= 1;
                }
                out.extend_from_slice(&bytes[start..end]);
                end = start;
            }
            lua.create_string(out)
        })?,
    )?;
    api.set(
        "nfc",
        lua.create_function(|_, s: String| Ok(s.nfc().collect::<String>()))?,
    )?;
    api.set(
        "clusters",
        lua.create_function(|lua, (text, base): (String, usize)| {
            let mut at = 0;
            lua.create_function_mut(move |lua, ()| {
                use mlua::IntoLuaMulti;
                let Some(cluster) = text[at..].graphemes(true).next() else {
                    return Ok(mlua::MultiValue::new());
                };
                let first = base + at;
                at += cluster.len();
                (first, base + at - 1).into_lua_multi(lua)
            })
        })?,
    )?;
    api.set(
        "columns",
        lua.create_function(
            |lua, (s, ambi, zero, index, limit): (String, i32, i32, Option<i64>, Option<i64>)| {
                use mlua::IntoLuaMulti;
                let width = |c| columns(c, ambi, zero);
                if let Some(mut budget) = limit {
                    let backwards = budget < 0;
                    let mut pos = if backwards { s.len() + 1 } else { 0 };
                    let mut iter = s.chars();
                    while budget != 0 {
                        let Some(c) = (if backwards { iter.next_back() } else { iter.next() }) else {
                            break;
                        };
                        let cost = width(c);
                        if backwards {
                            if budget > -cost {
                                break;
                            }
                            budget = budget.saturating_add(cost);
                            pos -= c.len_utf8();
                        } else {
                            if budget < cost {
                                break;
                            }
                            budget = budget.saturating_sub(cost);
                            pos += c.len_utf8();
                        }
                    }
                    return (pos, budget).into_lua_multi(lua);
                }
                if let Some(mut column) = index {
                    let mut count = 0;
                    for c in s.chars() {
                        count += 1;
                        let n = width(c);
                        if column <= n {
                            return (count, column, n).into_lua_multi(lua);
                        }
                        column = column.saturating_sub(n);
                    }
                    return count.into_lua_multi(lua);
                }
                s.chars().map(width).fold(0i64, i64::saturating_add).into_lua_multi(lua)
            },
        )?,
    )?;
    api.set(
        "isvalid",
        lua.create_function(|_, s: LuaString| Ok(s.to_str().is_ok()))?,
    )?;
    api.set(
        "indexes",
        lua.create_function(|lua, s: LuaString| {
            let bytes = s.as_bytes();
            let mut at = 0;
            let index = lua.create_table()?;
            // Invalid bytes count individually for Mudlet's string.cut fallback.
            while at < bytes.len() {
                index.raw_push(at + 1)?;
                let width = match bytes[at] {
                    0xc2..=0xdf => 2,
                    0xe0..=0xef => 3,
                    0xf0..=0xf4 => 4,
                    _ => 1,
                };
                at += if bytes
                    .get(at..at + width)
                    .is_some_and(|slice| std::str::from_utf8(slice).is_ok())
                {
                    width
                } else {
                    1
                };
            }
            index.raw_push(at + 1)?;
            Ok(index)
        })?,
    )?;
    api.set(
        "scalar",
        lua.create_function(|_, s: String| Ok(s.chars().next().map(u32::from)))?,
    )?;
    lua.load(include_str!("unicode.lua")).set_name("=utf8").call(api)
}
