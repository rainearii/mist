//! MUD Server Status Protocol. Parse all fields before invoking Lua handlers.
const VAR: char = '\x01';
const VAL: char = '\x02';

pub fn decode(text: &str) -> Result<Vec<(&str, Vec<&str>)>, &'static str> {
    let payload = text.strip_prefix(VAR).ok_or("missing MSSP variable")?;
    let mut fields = Vec::new();
    let mut remaining = 4096;
    for field in payload.split(VAR) {
        let (name, data) = field.split_once(VAL).ok_or("missing MSSP value")?;
        if name.is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
            return Err("invalid MSSP variable");
        }
        if fields.len() >= 1024 {
            return Err("too many MSSP variables");
        }
        let mut values = Vec::new();
        for value in data.split(VAL) {
            if remaining == 0 || value.contains('\0') {
                return Err("invalid or excessive MSSP values");
            }
            remaining -= 1;
            values.push(value.trim_matches('\n'));
        }
        fields.push((name, values));
    }
    Ok(fields)
}

#[test]
fn rejects_invalid_markers_and_excessive_fields() {
    for invalid in ["", "\x02foo", "\x01NAME", "\x01\x02empty", "\x01NAME\x02x\0"] {
        assert!(decode(invalid).is_err());
    }
    assert!(decode(&"\x01a\x02b".repeat(1025)).is_err());
    assert!(decode(&format!("\x01a{}", "\x02".repeat(4097))).is_err());
}
