//! Mud Server Data Protocol. The Telnet layer handles negotiation and IAC.
//! Decode an entire unescaped packet before delivering any variable to Lua.
use crate::telnet::{frame, MAX_PAYLOAD, MSDP};

const VAR: u8 = 1;
const VAL: u8 = 2;
const TABLE_OPEN: u8 = 3;
const TABLE_CLOSE: u8 = 4;
const ARRAY_OPEN: u8 = 5;
const ARRAY_CLOSE: u8 = 6;
const MAX_DEPTH: usize = 32;
const MAX_VALUES: usize = 16384;

#[derive(Debug, PartialEq, Eq)]
pub enum Value {
    String(String),
    Array(Vec<Value>),
    Table(Vec<(String, Value)>),
}

/// Encode a variable name followed by zero or more string values, as in
/// Mudlet's sendMSDP. There is no escape syntax for structural markers.
pub fn encode(args: &[String]) -> Result<Vec<u8>, &'static str> {
    if args.first().is_none_or(String::is_empty) {
        return Err("expected a nonempty MSDP variable");
    }
    let mut data = Vec::new();
    for (index, arg) in args.iter().enumerate() {
        if arg.len() >= MAX_PAYLOAD - data.len() {
            return Err("MSDP message too large");
        }
        if arg.bytes().any(|b| b <= ARRAY_CLOSE) {
            return Err("unexpected MSDP delimiter in argument");
        }
        data.push(if index == 0 { VAR } else { VAL });
        data.extend_from_slice(arg.as_bytes());
    }
    Ok(frame(MSDP, &data))
}

struct Reader<'a> {
    rest: &'a [u8],
    remaining: usize,
}

impl Reader<'_> {
    fn take(&mut self, token: u8) -> bool {
        if self.rest.first() != Some(&token) {
            return false;
        }
        self.rest = &self.rest[1..];
        true
    }

    fn text(&mut self) -> Result<String, &'static str> {
        let len = self
            .rest
            .iter()
            .position(|&b| matches!(b, VAR..=ARRAY_CLOSE))
            .unwrap_or(self.rest.len());
        let (text, rest) = self.rest.split_at(len);
        self.rest = rest;
        String::from_utf8(text.to_vec()).map_err(|_| "invalid MSDP UTF-8")
    }

    fn fields(&mut self, depth: usize) -> Result<Vec<(String, Value)>, &'static str> {
        let mut fields = Vec::new();
        while self.take(VAR) {
            let key = self.text()?;
            if key.is_empty() || !self.take(VAL) {
                return Err("invalid MSDP variable");
            }
            let mut value = self.value(depth)?;
            // Command-style variables can carry several VALs without an
            // explicit ARRAY. Inside tables arrays require their own markers.
            if depth == 0 && self.rest.first() == Some(&VAL) {
                let mut values = vec![value];
                while self.take(VAL) {
                    values.push(self.value(depth)?);
                }
                value = Value::Array(values);
            }
            fields.push((key, value));
        }
        Ok(fields)
    }

    fn value(&mut self, depth: usize) -> Result<Value, &'static str> {
        self.remaining = self.remaining.checked_sub(1).ok_or("too many MSDP values")?;
        if depth >= MAX_DEPTH && matches!(self.rest.first().copied(), Some(TABLE_OPEN | ARRAY_OPEN)) {
            return Err("MSDP nesting too deep");
        }
        if self.take(TABLE_OPEN) {
            let fields = self.fields(depth + 1)?;
            if !self.take(TABLE_CLOSE) {
                return Err("invalid MSDP table");
            }
            Ok(Value::Table(fields))
        } else if self.take(ARRAY_OPEN) {
            let mut items = Vec::new();
            while self.take(VAL) {
                items.push(self.value(depth + 1)?);
            }
            if !self.take(ARRAY_CLOSE) {
                return Err("invalid MSDP array");
            }
            Ok(Value::Array(items))
        } else {
            self.text().map(Value::String)
        }
    }
}

/// Variables retain wire order, including repeated names.
pub fn decode(payload: &[u8]) -> Result<Vec<(String, Value)>, &'static str> {
    if payload.len() > MAX_PAYLOAD {
        return Err("MSDP message too large");
    }
    if payload.contains(&0) {
        return Err("unexpected NUL in MSDP payload");
    }
    let mut reader = Reader {
        rest: payload,
        remaining: MAX_VALUES,
    };
    let fields = reader.fields(0)?;
    if fields.is_empty() || !reader.rest.is_empty() {
        return Err("invalid MSDP payload");
    }
    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Value {
        Value::String(s.into())
    }

    #[test]
    fn tables_arrays_repeated_variables_and_command_values() {
        let wire = "\x01A\x02\x05\x02\x03\x01x\x02é\x01y\x02\x05\x06\x04\x02\x06\x01B\x02a\x02b\x01A\x02";
        assert_eq!(
            decode(wire.as_bytes()).unwrap(),
            [
                (
                    "A".into(),
                    Value::Array(vec![
                        Value::Table(vec![("x".into(), text("é")), ("y".into(), Value::Array(vec![]))]),
                        text("")
                    ])
                ),
                ("B".into(), Value::Array(vec![text("a"), text("b")])),
                ("A".into(), text("")),
            ]
        );
    }

    #[test]
    fn rejects_invalid_structure_and_limits_work() {
        for bad in [
            b"".as_slice(),
            b"junk",
            b"\x01HP\x02a\x00b",
            b"\x01a",
            b"\x01\x02a",
            b"\x01a\x02\xff",
            b"\x01a\x02ok\x01b\x02\x03\x06",
            b"\x01a\x02\x05x\x06",
            b"\x01a\x02\x03\x04x",
        ] {
            assert!(decode(bad).is_err(), "{bad:?}");
        }
        let mut deep = b"\x01a\x02".to_vec();
        deep.extend(b"\x05\x02".repeat(MAX_DEPTH + 1));
        deep.extend([ARRAY_CLOSE; MAX_DEPTH + 1]);
        assert!(decode(&deep).is_err());
        let mut many = b"\x01a".to_vec();
        many.extend([VAL; MAX_VALUES + 1]);
        assert!(decode(&many).is_err());
    }

    #[test]
    fn outgoing_is_framed_once_and_preserves_empty_values() {
        assert_eq!(encode(&["LIST".into()]).unwrap(), b"\xff\xfaE\x01LIST\xff\xf0");
        assert_eq!(
            encode(&["SEND".into(), "HP".into(), "".into()]).unwrap(),
            b"\xff\xfaE\x01SEND\x02HP\x02\xff\xf0"
        );
        assert!(encode(&[]).is_err());
        assert!(encode(&["SEND".into(), "\x01".into()]).is_err());
        assert!(encode(&["a".repeat(MAX_PAYLOAD)]).is_err());
    }
}
