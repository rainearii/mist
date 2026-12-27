// Ported from Mudlet src/TLuaInterpreter.cpp (parseTelnetCodes) at e78d575.
// Copyright (C) 2008-2013 by Heiko Koehn, 2013-2023, 2025-2026 by Stephen
// Lyons, 2014-2017 by Ahmed Charles, 2016 by Eric Wallace, 2016 by Chris
// Leacy, 2016-2018 by Ian Adkins, 2017 by Chris Reid, 2022-2025 by Lecker
// Kebap. GPL-2.0-or-later upstream; this port GPL-3.0-or-later.

//! Mudlet's version 2 notation for binary Telnet data in Lua scripts.
fn code(tag: &[u8]) -> Option<u8> {
    let name = std::str::from_utf8(tag).ok()?;
    if tag.len() == 2 && tag.iter().all(|b| b.is_ascii_digit() || (b'A'..=b'F').contains(b)) {
        return u8::from_str_radix(name, 16).ok().filter(|n| *n <= 31 || *n >= 240);
    }
    const CONTROL: [&str; 32] = [
        "NUL", "SOH", "STX", "ETX", "EOT", "ENQ", "ACK", "BELL", "BS", "HTAB", "LF", "VTAB", "0C", "CR", "SO", "SI",
        "DLE", "DC1", "DC2", "DC3", "DC4", "NAK", "SYN", "ETB", "CAN", "EM", "SUB", "ESC", "FS", "GS", "RS", "US",
    ];
    const COMMAND: [&str; 17] = [
        "EOR", "SE", "NOP", "DM", "BRK", "IP", "ABOP", "AYT", "EC", "EL", "GA", "SB", "WILL", "WONT", "DO", "DONT",
        "IAC",
    ];
    if let Some(cmd) = name.strip_prefix("T_") {
        return COMMAND.iter().position(|s| *s == cmd).map(|n| n as u8 + 239);
    }
    Some(match name {
        "SP" => 32,
        "DEL" => 127,
        "O_BINARY" => 0,
        "O_ECHO" => 1,
        "O_SGA" => 3,
        "O_STATUS" => 5,
        "O_TERM" => 24,
        "O_EOR" => 25,
        "O_NAWS" => 31,
        "O_NENV" => 39,
        "O_CHARS" => 42,
        "O_KERMIT" => 47,
        "O_MSDP" => 69,
        "O_MSSP" => 70,
        "O_MCCP" => 85,
        "O_MCCP2" => 86,
        "O_MSP" => 90,
        "O_MXP" => 91,
        "O_ZENITH" => 93,
        "O_AARDWULF" => 102,
        "O_ATCP" => 200,
        "O_GMCP" => 201,
        _ => CONTROL.iter().position(|s| *s == name)? as u8,
    })
}

/// Preserve unknown tags and arbitrary binary payloads. Double angle
/// brackets quote a literal angle bracket.
pub fn expand(mut input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    while let Some((&byte, rest)) = input.split_first() {
        if matches!(byte, b'<' | b'>') && rest.first() == Some(&byte) {
            out.push(byte);
            input = &rest[1..];
        } else if byte == b'<' {
            let Some(end) = rest.iter().position(|b| *b == b'>') else {
                out.extend_from_slice(input);
                break;
            };
            if let Some(n) = code(&rest[..end]) {
                out.push(n)
            } else {
                out.extend_from_slice(&input[..end + 2]);
            }
            input = &rest[end + 1..];
        } else {
            out.push(byte);
            input = rest;
        }
    }
    out
}

#[test]
fn telnet_tags_preserve_binary_and_escape_literals() {
    assert_eq!(
        expand(b"<T_IAC><T_WILL><O_GMCP><DC2><0C><FF>\0<<LF>><foo>"),
        b"\xff\xfb\xc9\x12\x0c\xff\0<LF><foo>"
    );
}
