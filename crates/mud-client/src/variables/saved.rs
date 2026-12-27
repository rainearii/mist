//! `SavedVariables.lua` as data. `table.save` writes it and `table.load` runs it, but the client
//! only parses it, and refuses anything other than the plain entries those two exchange.
use mlua::{Lua, Table, Value};
use std::collections::HashMap;

/// Entries in one file. Lua gives a chunk room for 2^18 constants, two for each entry.
pub const ENTRIES: usize = 100_000;
/// The profile file reader stops here too.
pub const BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub enum Atom {
    Bool(bool),
    Number(f64),
    Text(Vec<u8>),
    /// Another table of the file, counted from 0.
    Table(usize),
}

/// The first table holds the variables by name. The others are what it refers to.
#[derive(Debug, PartialEq)]
pub struct Saved(Vec<Vec<(Atom, Atom)>>);

pub fn number(n: f64) -> String {
    if n.is_nan() {
        "nan".into()
    } else if n.is_infinite() {
        if n > 0.0 { "inf" } else { "-inf" }.into()
    } else if n != 0.0 && !(1e-5..1e17).contains(&n.abs()) {
        format!("{n:e}")
    } else {
        n.to_string()
    }
}

struct Parser<'a>(&'a [u8]);

impl Parser<'_> {
    fn eat(&mut self, token: &str) -> Option<()> {
        self.0 = self.0.trim_ascii_start().strip_prefix(token.as_bytes())?;
        Some(())
    }

    fn at(&mut self, token: &str) -> bool {
        self.eat(token).is_some()
    }

    fn text(&mut self) -> Option<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            let (&byte, rest) = self.0.split_first()?;
            self.0 = rest;
            match byte {
                b'"' => return Some(out),
                b'\n' | b'\r' => return None,
                b'\\' => {
                    let (&escaped, rest) = self.0.split_first()?;
                    self.0 = rest;
                    match escaped {
                        b'"' | b'\\' | b'\n' => out.push(escaped),
                        // Windows writes the file in text mode.
                        b'\r' => {
                            self.0 = self.0.strip_prefix(b"\n")?;
                            out.push(b'\n');
                        }
                        b'r' => out.push(b'\r'),
                        b'n' => out.push(b'\n'),
                        b'0'..=b'9' => {
                            let mut code = u32::from(escaped - b'0');
                            for _ in 0..2 {
                                let Some(digit) = self.0.first().filter(|b| b.is_ascii_digit()) else {
                                    break;
                                };
                                code = code * 10 + u32::from(digit - b'0');
                                self.0 = &self.0[1..];
                            }
                            out.push(u8::try_from(code).ok()?);
                        }
                        _ => return None,
                    }
                }
                _ => out.push(byte),
            }
        }
    }

    fn atom(&mut self) -> Option<Atom> {
        if self.at("\"") {
            return self.text().map(Atom::Text);
        }
        for (token, value) in [
            ("true", Atom::Bool(true)),
            ("false", Atom::Bool(false)),
            ("(0/0)", Atom::Number(f64::NAN)),
            ("(-\"0\")", Atom::Number(-0.0)),
        ] {
            if self.at(token) {
                return Some(value);
            }
        }
        let reference = self.at("{");
        self.0 = self.0.trim_ascii_start();
        let len = self
            .0
            .iter()
            .take_while(|b| b.is_ascii_digit() || b"+-.eE".contains(b))
            .count();
        let (digits, rest) = self.0.split_at(len);
        let digits = std::str::from_utf8(digits).ok()?;
        self.0 = rest;
        if reference {
            self.eat("}")?;
            return Some(Atom::Table(digits.parse::<usize>().ok()?.checked_sub(1)?));
        }
        digits.parse().ok().map(Atom::Number)
    }

    fn file(&mut self) -> Option<Saved> {
        self.eat("return")?;
        self.eat("{")?;
        let mut tables = Vec::new();
        let mut count = 0;
        while !self.at("}") {
            self.eat("{")?;
            let mut entries = Vec::new();
            while !self.at("}") {
                self.eat("[")?;
                let key = self.atom()?;
                self.eat("]")?;
                self.eat("=")?;
                entries.push((key, self.atom()?));
                count += 1;
                if count > ENTRIES {
                    return None;
                }
                if !self.at(",") {
                    self.eat("}")?;
                    break;
                }
            }
            tables.push(entries);
            if !self.at(",") {
                self.eat("}")?;
                break;
            }
        }
        let missing = |atom: &Atom| matches!(atom, Atom::Table(index) if *index >= tables.len());
        if !self.0.trim_ascii().is_empty() || tables.iter().flatten().any(|(k, v)| missing(k) || missing(v)) {
            return None;
        }
        if tables.is_empty() {
            tables.push(Vec::new());
        }
        Some(Saved(tables))
    }
}

fn write(out: &mut Vec<u8>, atom: &Atom, places: &[usize]) {
    match atom {
        Atom::Bool(value) => out.extend(value.to_string().bytes()),
        Atom::Table(index) => out.extend(format!("{{{}}}", places[*index] + 1).bytes()),
        Atom::Number(n) => out.extend(
            match *n {
                n if n.is_nan() => "(0/0)".into(),
                n if n.is_infinite() => if n > 0.0 { "1e999" } else { "-1e999" }.into(),
                n if n == 0.0 && n.is_sign_negative() => "(-\"0\")".into(),
                n => number(n),
            }
            .bytes(),
        ),
        Atom::Text(text) => {
            out.push(b'"');
            for &byte in text {
                match byte {
                    b'"' | b'\\' | b'\n' => out.extend([b'\\', byte]),
                    b'\r' => out.extend(b"\\r"),
                    0..=31 | 127 => out.extend(format!("\\{byte:03}").bytes()),
                    _ => out.push(byte),
                }
            }
            out.push(b'"');
        }
    }
}

impl Saved {
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        if bytes.trim_ascii().is_empty() {
            return Some(Self(vec![Vec::new()]));
        }
        Parser(bytes).file()
    }

    pub fn is_empty(&self) -> bool {
        self.0[0].is_empty()
    }

    /// The file's text, without tables nothing refers to any more. None if it would be too large.
    pub fn bytes(&self) -> Option<Vec<u8>> {
        let mut order = vec![0];
        let mut places = vec![usize::MAX; self.0.len()];
        places[0] = 0;
        let mut at = 0;
        let mut count = 0;
        while let Some(&index) = order.get(at) {
            at += 1;
            count += self.0[index].len();
            for atom in self.0[index].iter().flat_map(|(k, v)| [k, v]) {
                if let Atom::Table(index) = *atom {
                    if places[index] == usize::MAX {
                        places[index] = order.len();
                        order.push(index);
                    }
                }
            }
        }
        if count > ENTRIES {
            return None;
        }
        let mut out = b"return {".to_vec();
        for index in order {
            out.push(b'{');
            for (key, value) in &self.0[index] {
                out.push(b'[');
                write(&mut out, key, &places);
                out.extend(b"] = ");
                write(&mut out, value, &places);
                out.push(b',');
                if out.len() > BYTES - 8 {
                    return None;
                }
            }
            out.extend(b"},\n");
        }
        out.push(b'}');
        (out.len() <= BYTES).then_some(out)
    }

    pub fn remove(&mut self, name: &str) {
        self.0[0].retain(|(key, _)| !matches!(key, Atom::Text(text) if text == name.as_bytes()));
    }

    /// Copies live values in under their names. Tables they share stay shared. Functions, userdata
    /// and tables `skip` refuses are left out, as `table.save` does. False if there is too much.
    pub fn insert(&mut self, values: Vec<(String, Value)>, skip: impl Fn(&Table) -> bool) -> mlua::Result<bool> {
        let mut places = HashMap::new();
        let mut queue: Vec<(usize, Table)> = Vec::new();
        let mut entries = 0;
        let mut bytes = 0;
        for (name, value) in values {
            if let Some(value) = self.atom(value, &skip, &mut places, &mut queue, &mut bytes) {
                self.0[0].push((Atom::Text(name.into_bytes()), value));
            }
        }
        while let Some((place, table)) = queue.pop() {
            for pair in table.pairs::<Value, Value>() {
                let (key, value) = pair?;
                entries += 1;
                if entries > ENTRIES || bytes > BYTES {
                    return Ok(false);
                }
                let Some(key) = self.atom(key, &skip, &mut places, &mut queue, &mut bytes) else {
                    continue;
                };
                if let Some(value) = self.atom(value, &skip, &mut places, &mut queue, &mut bytes) {
                    self.0[place].push((key, value));
                }
            }
        }
        Ok(bytes <= BYTES)
    }

    fn atom(
        &mut self,
        value: Value,
        skip: &impl Fn(&Table) -> bool,
        places: &mut HashMap<usize, usize>,
        queue: &mut Vec<(usize, Table)>,
        bytes: &mut usize,
    ) -> Option<Atom> {
        Some(match value {
            Value::Boolean(value) => Atom::Bool(value),
            Value::Integer(n) => Atom::Number(n as f64),
            Value::Number(n) => Atom::Number(n),
            Value::String(text) => {
                let text = text.as_bytes();
                *bytes += text.len();
                // The caller stops at this point. Do not copy more until then.
                if *bytes > BYTES {
                    return None;
                }
                Atom::Text(text.to_vec())
            }
            Value::Table(table) => {
                if skip(&table) {
                    return None;
                }
                Atom::Table(*places.entry(table.to_pointer() as usize).or_insert_with(|| {
                    self.0.push(Vec::new());
                    queue.push((self.0.len() - 1, table));
                    self.0.len() - 1
                }))
            }
            _ => return None,
        })
    }

    /// The named variables as new Lua values.
    pub fn restore(&self, lua: &Lua, wanted: impl Fn(&str) -> bool) -> mlua::Result<Vec<(String, Value)>> {
        let mut made: HashMap<usize, Table> = HashMap::new();
        let mut queue = Vec::new();
        let mut value = |atom: &Atom, queue: &mut Vec<usize>| {
            Ok::<_, mlua::Error>(match atom {
                Atom::Bool(value) => Value::Boolean(*value),
                Atom::Number(n) => Value::Number(*n),
                Atom::Text(text) => Value::String(lua.create_string(text)?),
                Atom::Table(index) => Value::Table(match made.get(index) {
                    Some(table) => table.clone(),
                    None => {
                        queue.push(*index);
                        let table = lua.create_table()?;
                        made.insert(*index, table.clone());
                        table
                    }
                }),
            })
        };
        let mut roots = Vec::new();
        for (key, atom) in &self.0[0] {
            let Atom::Text(name) = key else { continue };
            if let Some(name) = std::str::from_utf8(name).ok().filter(|name| wanted(name)) {
                roots.push((name.to_owned(), value(atom, &mut queue)?));
            }
        }
        while let Some(index) = queue.pop() {
            let Value::Table(table) = value(&Atom::Table(index), &mut queue)? else {
                continue;
            };
            for (key, atom) in &self.0[index] {
                if matches!(key, Atom::Number(n) if n.is_nan()) {
                    continue;
                }
                table.raw_set(value(key, &mut queue)?, value(atom, &mut queue)?)?;
            }
        }
        Ok(roots)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIVE: &str = r#"
        shared = {1, 2.5, -1e300, 1/0, -1/0, 0/0, [1/3] = "third"}
        awkward = {["1"] = "text key", [1] = "number key", [true] = false,
            ['"] = 1}, os.exit() --'] = 'a"\\\n\r\0\26]] \195\169\255', again = shared, same = shared, neg = -1 * 0}
        awkward.self = awkward
        awkward[shared] = "table key"
        awkward.call = print
        n = 7
    "#;

    fn saved(lua: &Lua, names: &[&str]) -> Saved {
        let mut file = Saved::parse(b"").unwrap();
        let values = names
            .iter()
            .map(|name| ((*name).to_owned(), lua.globals().raw_get(*name).unwrap()))
            .collect();
        assert!(file.insert(values, |_| false).unwrap());
        file
    }

    #[test]
    fn everything_comes_back_from_both_readers() {
        let lua = Lua::new();
        lua.load(LIVE).exec().unwrap();
        let bytes = saved(&lua, &["awkward", "n"]).bytes().unwrap();
        let check = r#"
            local a = awkward
            assert(a["1"] == "text key" and a[1] == "number key" and a[true] == false and n == 7)
            assert(a['"] = 1}, os.exit() --'] == 'a"\\\n\r\0\26]] \195\169\255')
            assert(a.self == a and a.again == a.same and a[a.again] == "table key" and a.call == nil)
            local s = a.again
            assert(s[1] == 1 and s[2] == 2.5 and s[3] == -1e300 and s[4] == 1/0 and s[5] == -1/0 and s[6] ~= s[6])
            assert(s[1/3] == "third")
        "#;
        // As data.
        let fresh = Lua::new();
        for (name, value) in Saved::parse(&bytes).unwrap().restore(&fresh, |_| true).unwrap() {
            fresh.globals().raw_set(name, value).unwrap();
        }
        fresh.load(check).exec().unwrap();
        // As the script library reads it, in a chunk with no functions to call.
        let session = mud_client::Session::new("Test", tempfile::tempdir().unwrap().path()).unwrap();
        let chunk: Table = session
            .lua
            .load(&bytes[..])
            .set_environment(session.lua.create_table().unwrap())
            .eval()
            .unwrap();
        session
            .lua
            .load("local t = ... table.unpickle(t[1], t, _G)")
            .call::<()>(chunk)
            .unwrap();
        session.lua.load(check).exec().unwrap();
    }

    #[test]
    fn files_the_script_library_writes_are_read() {
        let home = tempfile::tempdir().unwrap();
        let session = mud_client::Session::new("Test", home.path()).unwrap();
        session.lua.load(LIVE).exec().unwrap();
        session
            .lua
            .load("remember('awkward') remember('n') assert(saveVars())")
            .exec()
            .unwrap();
        let bytes = std::fs::read(home.path().join("SavedVariables.lua")).unwrap();
        let file = Saved::parse(&bytes).unwrap();
        assert_eq!(file.0[0].len(), 2);
        // Windows adds a carriage return to every line break.
        let mut windows = Vec::new();
        for byte in &bytes {
            if *byte == b'\n' && windows.last() != Some(&b'\r') {
                windows.push(b'\r');
            }
            windows.push(*byte);
        }
        // NaN is not equal to itself.
        assert_eq!(format!("{:?}", Saved::parse(&windows).unwrap()), format!("{file:?}"));
    }

    #[test]
    fn code_is_not_data() {
        for text in [
            "return {{[\"a\"] = os.exit(),},\n}",
            "os.exit() return {{},\n}",
            "return {{},\n} os.exit()",
            "return {{[\"a\"] = 1 + 1,},\n}",
            "return {{[\"a\"] = {2},},\n}",
            "return {{[\"a\"] = {0},},\n}",
            "return {{[\"a\"] = \"open,},\n}",
            "return {{[\"a\"] = \"\\999\",},\n}",
            "return {{[\"a\"] = [[x]],},\n}",
            "return",
            "{",
        ] {
            assert_eq!(Saved::parse(text.as_bytes()), None, "{text}");
        }
        assert!(Saved::parse(b" \n").unwrap().is_empty());
        assert!(Saved::parse(b"return {}").unwrap().is_empty());
    }

    #[test]
    fn dropped_variables_take_their_tables_along() {
        let lua = Lua::new();
        lua.load("a = {{'secret'}} b = {{'kept'}}").exec().unwrap();
        let mut file = saved(&lua, &["a", "b"]);
        file.remove("a");
        let bytes = file.bytes().unwrap();
        let text = String::from_utf8(bytes.clone()).unwrap();
        assert!(!text.contains("secret") && text.contains("kept"));
        assert_eq!(Saved::parse(&bytes).unwrap().bytes().unwrap(), bytes);
    }

    #[test]
    fn a_save_is_bounded() {
        let lua = Lua::new();
        lua.load("many = {} for i = 1, 100001 do many[i] = i end")
            .exec()
            .unwrap();
        lua.load("long = {} local s = ('x'):rep(1048576) for i = 1, 9 do long[i] = s end")
            .exec()
            .unwrap();
        for name in ["many", "long"] {
            let value = lua.globals().raw_get(name).unwrap();
            let mut file = Saved::parse(b"").unwrap();
            assert!(!file.insert(vec![(name.into(), value)], |_| false).unwrap(), "{name}");
        }
    }
}
