# Profile databases

Mudlet's bundled `DB.lua` runs on SQLite. Each database lives under
`getMudletHomeDir()`. For example, this script records visits across logins.

```lua
local journal = db:create("Travel2", {
  visits = {room = "", count = 0, _unique = {"room"}}
})
local visits = journal.visits
local room = "Harbour"
local entry = db:fetch(visits, db:eq(visits.room, room))[1]
if entry then
  entry.count = entry.count + 1
  db:update(visits, entry)
else
  assert(db:add(visits, {room = room, count = 1}))
end
```

This creates `Database_travel2.db` in an existing writable profile. The
library handles old Mudlet database names and schema migration. Back up
an existing database before changing a schema. A profile snapshot saves
settings and automation separately from these database files.

Use `journal:_begin()` to hold changes, then `journal:_commit()` or
`journal:_rollback()`, followed by `journal:_end()` to resume automatic
commits. Closing a connection discards uncommitted changes.

Mist changes Mudlet's `DB.lua` in one respect: a value stays a value. In
Mudlet, text compared with or stored in a number field, a table with a
`_timestamp` or `_row_id`, and column names can add their own SQL. Mist
quotes them, and `_row_id` must be a number. Only `db:exp()` makes a raw
expression. A query that you write as text is still SQL, so build it with
`db:eq` and the other query functions when it contains text from the game.

The Rust driver implements the LuaSQL SQLite operations used by the
bundled library. Queries run synchronously. Use bounded queries on large
tables. Cursors buffer up to 100,000 rows and 16 MiB of values per
query. A busy database waits up to 250 ms. Only run trusted scripts,
including on replay. Scripts may open other databases and repeat writes.

## Direct SQLite access

Scripts using [LuaSQL](https://github.com/lunarmodules/luasql/blob/master/src/ls_sqlite3.c)
can bind values separately from SQL. A positional call takes one argument
per parameter. A table can use 1-based indices or exact names including
their prefix. Omitted entries in a table bind as SQL NULL. Invalid or
duplicate bindings return `nil` and an error before execution.

```lua
local env = require("luasql.sqlite3").sqlite3()
local conn = assert(env:connect(":memory:"))
assert(conn:execute("CREATE TABLE ports (name TEXT)"))
assert(conn:execute("INSERT INTO ports VALUES (?)", "Fisher's Wharf"))
local id = conn:getlastautoid()
local cur = assert(conn:execute("SELECT name FROM ports WHERE rowid=:id", {[":id"]=id}))
assert(cur:getcoltypes()[1] == "TEXT")
assert(cur:fetch() == "Fisher's Wharf")
cur:close()
conn:close()
env:close()
```

Bound text can include zero bytes and totals at most 16 MiB per statement.
For legacy scripts, `conn:escape(text)` doubles single quotes and rejects
embedded zero bytes. Column types reflect the declared schema. Calculated
expressions may have no declared type and return nil at that index.

Use `env:connect(path, timeout_ms, true)` to open an existing database
read-only. A timeout of zero disables waiting. The default and maximum
timeout are both 250 ms.
