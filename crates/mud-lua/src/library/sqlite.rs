//! LuaSQL operations used by Mudlet's DB.lua. Each Lua state owns its own
//! handles. Buffer a bounded result so a cursor never holds a statement
//! borrow or prevents the next schema change.
use crate::interrupt::Interrupt;
use mlua::{IntoLuaMulti, Lua, MultiValue, Table, UserData, UserDataMethods, Value};
use rusqlite::{
    limits::Limit,
    types::{ToSqlOutput, ValueRef},
    Connection, OpenFlags, Statement,
};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    time::Duration,
};

const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_ROWS: usize = 100_000;

fn failure(lua: &Lua, error: impl std::fmt::Display) -> mlua::Result<MultiValue> {
    (Value::Nil, format!("LuaSQL: {error}")).into_lua_multi(lua)
}

// Buffering ends SQLite's implicit read transaction immediately. Hold a
// deferred read transaction across SELECT cursors on an autocommit handle
// so another connection cannot COMMIT over a still-open reader in rollback
// journal mode. No statement borrow escapes the query.
struct ReadTransaction {
    db: Weak<Connection>,
    active: Cell<bool>,
}
impl ReadTransaction {
    fn finish(&self) {
        if self.active.replace(false) {
            if let Some(db) = self.db.upgrade() {
                let _ = db.execute_batch("ROLLBACK");
            }
        }
    }
}
impl Drop for ReadTransaction {
    fn drop(&mut self) {
        self.finish();
    }
}

struct Cursor {
    read: Option<Rc<ReadTransaction>>,
    columns: Vec<String>,
    types: Vec<Option<String>>,
    rows: Option<std::vec::IntoIter<Vec<Value>>>,
}

impl UserData for Cursor {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(mlua::MetaMethod::ToString, |_, _, ()| Ok("SQLite3 cursor"));
        methods.add_method("__tostring", |_, _, ()| Ok("SQLite3 cursor"));
        methods.add_method("getcolnames", |lua, cursor, ()| {
            lua.create_sequence_from(cursor.columns.iter().map(String::as_str))
        });
        methods.add_method("getcoltypes", |lua, cursor, ()| {
            lua.create_sequence_from(cursor.types.iter().map(Option::as_deref))
        });
        methods.add_method_mut("close", |_, cursor, ()| {
            cursor.read = None;
            Ok(cursor.rows.take().is_some())
        });
        methods.add_method_mut(
            "fetch",
            |lua, cursor, (target, mode): (Option<Table>, Option<String>)| {
                let Some(row) = cursor.rows.as_mut().and_then(Iterator::next) else {
                    cursor.read = None;
                    return Value::Nil.into_lua_multi(lua);
                };
                let Some(table) = target else {
                    return Ok(MultiValue::from_vec(row));
                };
                let mode = mode.as_deref().unwrap_or("n");
                for (index, value) in row.into_iter().enumerate() {
                    if mode.contains('a') {
                        table.raw_set(cursor.columns[index].as_str(), &value)?;
                    }
                    if mode.contains('n') {
                        table.raw_set(index + 1, value)?;
                    }
                }
                table.into_lua_multi(lua)
            },
        );
    }
}

// Keep values separate from the SQL text. Lua strings can include NUL and
// non-UTF-8 bytes, and SQLite distinguishes text from binary blobs.
fn bind_value(stmt: &mut Statement<'_>, index: usize, value: &Value, budget: &mut usize) -> Result<(), String> {
    match value {
        Value::Nil => stmt.raw_bind_parameter(index, rusqlite::types::Null),
        Value::Integer(n) => stmt.raw_bind_parameter(index, n),
        Value::Number(n) => stmt.raw_bind_parameter(index, n),
        Value::Boolean(b) => stmt.raw_bind_parameter(index, b),
        Value::String(s) => {
            *budget = budget.checked_sub(s.as_bytes().len()).ok_or("parameters too large")?;
            stmt.raw_bind_parameter(index, ToSqlOutput::Borrowed(ValueRef::Text(&s.as_bytes())))
        }
        _ => return Err(format!("unsupported parameter type {}", value.type_name())),
    }
    .map_err(|err| err.to_string())
}

fn bind(stmt: &mut Statement<'_>, params: MultiValue) -> Result<(), String> {
    let mut budget = MAX_BYTES;
    let count = stmt.parameter_count();
    if let Some(Value::Table(table)) = params.front() {
        if params.len() != 1 {
            return Err("expected one parameter table or positional arguments".into());
        }
        let mut used = std::collections::HashSet::new();
        for pair in table.pairs::<Value, Value>() {
            let (key, value) = pair.map_err(|e| e.to_string())?;
            let index = match key {
                Value::Integer(i) => usize::try_from(i).ok(),
                Value::String(name) => stmt
                    .parameter_index(&name.to_str().map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?,
                _ => None,
            }
            .filter(|i| (1..=count).contains(i))
            .ok_or("invalid parameter index or name")?;
            if !used.insert(index) {
                return Err("duplicate parameter binding".into());
            }
            bind_value(stmt, index, &value, &mut budget)?;
        }
        // SQLite supplies NULL for keys omitted from a parameter table.
    } else {
        if params.len() != count {
            return Err(format!("expected {count} parameters, got {}", params.len()));
        }
        for (i, value) in params.iter().enumerate() {
            bind_value(stmt, i + 1, value, &mut budget)?;
        }
    }
    Ok(())
}

struct Database(Option<Rc<Connection>>, RefCell<Weak<ReadTransaction>>);

impl Database {
    // A write or transaction command on this handle must retain its own
    // commit semantics. Old buffered cursors cannot end a newer transaction.
    fn finish_read(&self) {
        if let Some(read) = self.1.take().upgrade() {
            read.finish();
        }
    }

    fn start_read(&self, db: &Rc<Connection>) -> rusqlite::Result<Option<Rc<ReadTransaction>>> {
        if let Some(read) = self.1.borrow().upgrade() {
            return Ok(Some(read));
        }
        if !db.is_autocommit() {
            return Ok(None);
        }
        db.execute_batch("BEGIN DEFERRED")?;
        let read = Rc::new(ReadTransaction {
            db: Rc::downgrade(db),
            active: Cell::new(true),
        });
        self.1.replace(Rc::downgrade(&read));
        Ok(Some(read))
    }

    fn execute(&self, lua: &Lua, sql: String, params: MultiValue) -> mlua::Result<MultiValue> {
        let Some(db) = self.0.as_ref() else {
            return failure(lua, "closed connection");
        };
        let mut statement = match db.prepare(&sql) {
            Ok(stmt) => stmt,
            Err(err) => return failure(lua, err),
        };
        if let Err(err) = bind(&mut statement, params) {
            return failure(lua, err);
        }
        let read = if statement.readonly()
            && sql
                .trim_start()
                .get(..6)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("SELECT"))
        {
            match self.start_read(db) {
                Ok(guard) => guard,
                Err(err) => return failure(lua, err),
            }
        } else {
            self.finish_read();
            None
        };
        if statement.column_count() == 0 {
            return match statement.raw_execute() {
                Ok(count) => count.into_lua_multi(lua),
                Err(err) => failure(lua, err),
            };
        }
        let columns: Vec<_> = statement.column_names().map(str::to_owned).collect();
        let types = statement.columns().map(|c| c.decl_type().map(str::to_owned)).collect();
        let mut rows = Vec::new();
        let mut size = 0;
        let mut query = statement.raw_query();
        loop {
            let row = match query.next() {
                Ok(Some(row)) => row,
                Ok(None) => break,
                Err(err) => return failure(lua, err),
            };
            size += std::mem::size_of::<Value>() * columns.len();
            if rows.len() >= MAX_ROWS || size > MAX_BYTES {
                return failure(lua, "result too large");
            }
            let mut values = Vec::with_capacity(columns.len());
            for i in 0..columns.len() {
                values.push(match row.get_ref(i) {
                    Ok(ValueRef::Null) => Value::Nil,
                    Ok(ValueRef::Integer(n)) => Value::Number(n as f64),
                    Ok(ValueRef::Real(n)) => Value::Number(n),
                    Ok(ValueRef::Text(bytes) | ValueRef::Blob(bytes)) => {
                        size += bytes.len();
                        if size > MAX_BYTES {
                            return failure(lua, "result too large");
                        }
                        Value::String(lua.create_string(bytes)?)
                    }
                    Err(err) => return failure(lua, err),
                });
            }
            rows.push(values);
        }
        Cursor {
            read: if rows.is_empty() { None } else { read },
            columns,
            types,
            rows: Some(rows.into_iter()),
        }
        .into_lua_multi(lua)
    }

    fn transaction(&self, lua: &Lua, finish: &str, manual: bool) -> mlua::Result<MultiValue> {
        let Some(db) = self.0.as_ref() else {
            return failure(lua, "closed connection");
        };
        self.finish_read();
        if !db.is_autocommit() && !finish.is_empty() {
            if let Err(err) = db.execute_batch(finish) {
                return failure(lua, err);
            }
        }
        if manual && db.is_autocommit() {
            if let Err(err) = db.execute_batch("BEGIN") {
                return failure(lua, err);
            }
        }
        true.into_lua_multi(lua)
    }
}
impl UserData for Database {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(mlua::MetaMethod::ToString, |_, _, ()| Ok("SQLite3 connection"));
        methods.add_method("__tostring", |_, _, ()| Ok("SQLite3 connection"));
        methods.add_method("execute", |lua, db, (sql, params): (String, MultiValue)| {
            db.execute(lua, sql, params)
        });
        methods.add_method("getlastautoid", |lua, db, ()| match &db.0 {
            Some(conn) => conn.last_insert_rowid().into_lua_multi(lua),
            None => failure(lua, "closed connection"),
        });
        methods.add_method("escape", |lua, db, text: mlua::LuaString| {
            if db.0.is_none() {
                return failure(lua, "closed connection");
            }
            let bytes = text.as_bytes();
            if bytes.contains(&0) {
                return failure(lua, "embedded NUL in SQL literal, use a bound parameter");
            }
            let size = bytes.len() + bytes.iter().filter(|&&b| b == b'\'').count();
            if size > MAX_BYTES {
                return failure(lua, "escaped string too large");
            }
            let mut escaped = Vec::with_capacity(size);
            for &byte in bytes.iter() {
                if byte == b'\'' {
                    escaped.push(byte);
                }
                escaped.push(byte);
            }
            lua.create_string(escaped)?.into_lua_multi(lua)
        });
        methods.add_method("setautocommit", |lua, db, enabled: bool| {
            db.transaction(lua, if enabled { "COMMIT" } else { "" }, !enabled)
        });
        for (name, sql) in [("commit", "COMMIT"), ("rollback", "ROLLBACK")] {
            methods.add_method(name, move |lua, db, ()| {
                db.finish_read();
                db.transaction(lua, sql, db.0.as_ref().is_some_and(|c| !c.is_autocommit()))
            });
        }
        methods.add_method_mut("close", |_, db, ()| Ok(db.0.take().is_some()));
    }
}

struct Environment(bool);
impl UserData for Environment {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(mlua::MetaMethod::ToString, |_, _, ()| Ok("SQLite3 environment"));
        methods.add_method("__tostring", |_, _, ()| Ok("SQLite3 environment"));
        methods.add_method_mut("close", |_, env, ()| Ok(std::mem::replace(&mut env.0, false)));
        methods.add_method(
            "connect",
            |lua, env, (path, timeout, read_only): (String, Option<u32>, Option<bool>)| {
                if !env.0 {
                    return failure(lua, "closed environment");
                }
                let flags = if read_only.unwrap_or(false) {
                    OpenFlags::SQLITE_OPEN_READ_ONLY
                } else {
                    OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE
                } | OpenFlags::SQLITE_OPEN_NOFOLLOW;
                let mut db = match Connection::open_with_flags(path, flags) {
                    Ok(db) => db,
                    Err(err) => return failure(lua, err),
                };
                if let Err(err) = db.set_limit(Limit::SQLITE_LIMIT_LENGTH, MAX_BYTES as i32) {
                    return failure(lua, err);
                }
                if let Err(err) = db.busy_timeout(Duration::from_millis(timeout.unwrap_or(250).min(250).into())) {
                    return failure(lua, err);
                }
                // A long statement ends when the player stops the script.
                let interrupt = Interrupt::of(lua);
                let stopping = move || interrupt.as_ref().is_some_and(|i| i.stopping().is_some());
                if let Err(err) = db.progress_handler(10_000, Some(stopping)) {
                    return failure(lua, err);
                }
                Database(Some(Rc::new(db)), RefCell::default()).into_lua_multi(lua)
            },
        );
    }
}

pub(super) fn register(lua: &Lua) -> mlua::Result<()> {
    let module = lua.create_table()?;
    module.set("sqlite3", lua.create_function(|_, ()| Ok(Environment(true)))?)?;
    lua.globals()
        .get::<Table>("package")?
        .get::<Table>("loaded")?
        .set("luasql.sqlite3", module)
}

#[test]
fn cursor_lock_lasts_until_last_close_or_exhaustion() {
    let lua = Lua::new();
    register(&lua).unwrap();
    let home = tempfile::tempdir().unwrap();
    lua.globals()
        .set("file", home.path().join("locks.db").to_string_lossy().as_ref())
        .unwrap();
    lua.load(
        r#"
        local env=require("luasql.sqlite3").sqlite3()
        local reader=assert(env:connect(file,0))
        local writer=assert(env:connect(file,0))
        assert(writer:execute("CREATE TABLE data (n INTEGER)"))
        assert(writer:execute("INSERT INTO data VALUES (1)"))
        local a=assert(reader:execute("SELECT n FROM data"))
        local b=assert(reader:execute("SELECT n FROM data"))
        assert(a:fetch()==1 and b:fetch()==1)
        assert(writer:execute("BEGIN"))
        assert(writer:execute("INSERT INTO data VALUES (2)"))
        assert(not writer:execute("COMMIT"))
        assert(a:close())
        assert(not writer:execute("COMMIT"))
        assert(b:fetch()==nil)
        assert(writer:execute("COMMIT"))
        local old=assert(reader:execute("SELECT n FROM data"))
        assert(reader:execute("BEGIN"))
        assert(reader:execute("INSERT INTO data VALUES (3)"))
        assert(old:close())
        assert(reader:execute("ROLLBACK"))
        assert(reader:execute("SELECT count(*) FROM data"):fetch()==2)
    "#,
    )
    .exec()
    .unwrap();
}
