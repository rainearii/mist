//! Exercise Mudlet's database library, with the edits `library.rs` makes to
//! it, against real SQLite files.
use mlua::Lua;
use mud_lua::profile::Profile;

fn profile(home: &tempfile::TempDir) -> Lua {
    let lua = Lua::new();
    Profile::new("Harbour", home.path()).register(&lua).unwrap();
    lua
}

#[test]
fn sheets_persist_and_migrate_across_sessions() {
    let home = tempfile::tempdir().unwrap();
    profile(&home)
        .load(
            r#"
        local store = db:create("History 2", {visits={name="", gold=0, _unique={"name"}, _index={"gold"}}})
        local visits=store.visits
        assert(db:add(visits, {name="Wharf",gold=7}, {name="Fisher's café",gold=11}))
        local row=db:fetch(visits,db:eq(visits.name,"Fisher's café"))[1]
        assert(row.gold==11 and row._row_id)
        row.gold=15
        db:update(visits,row)
        assert(db:aggregate(visits.gold,"SUM")==22)
        assert(store:_begin())
        assert(db:add(visits,{name="temporary"}))
        assert(store:_rollback())
        assert(#db:fetch(visits)==2)
        assert(store:_end())
        assert(db:_closeAll())
    "#,
        )
        .exec()
        .unwrap();
    assert!(home.path().join("Database_history2.db").exists());
    profile(&home)
        .load(
            r#"
        local store=db:create("history2",{visits={name="", gold=0, floor=2, _unique={"name"}, _index={"gold"}}})
        local visits=store.visits
        local rows=db:fetch(visits,db:gt(visits.gold,5),{visits.gold},true)
        assert(#rows==2 and rows[1].gold==15 and rows[1].floor==2)
        db:delete(visits,db:eq(visits.name,"Wharf"))
        assert(#db:fetch(visits)==1)
        assert(db:close("history2"))
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn sql_cursors_nulls_errors_and_rollback() {
    let home = tempfile::tempdir().unwrap();
    profile(&home)
        .load(
            r#"
        local driver=require("luasql.sqlite3")
        local env=driver.sqlite3()
        local c=assert(env:connect(":memory:"))
        assert(c:execute("CREATE TABLE cargo (id INTEGER PRIMARY KEY, title TEXT)"))
        assert(c:execute("INSERT INTO cargo VALUES(1,'sail'),(2,NULL)")==2)
        local cur=assert(c:execute("SELECT * FROM cargo ORDER BY id"))
        assert(cur:getcolnames()[2]=="title")
        local row=cur:fetch({},"an")
        assert(row.title=="sail" and row[1]==1)
        assert(cur:fetch(row,"an")==row and row.title==nil and row[2]==nil)
        assert(not cur:fetch() and cur:close() and not cur:close())
        assert(c:setautocommit(false))
        assert(c:execute("DELETE FROM cargo")==2)
        assert(c:rollback())
        assert(c:execute("SELECT COUNT(*) FROM cargo"):fetch()==2)
        local ok,msg=c:execute("SELECT * FROM missing")
        assert(not ok and msg:find("missing"))
        assert(c:close() and not c:execute("SELECT 1"))
        assert(env:close() and not env:connect(":memory:"))
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn legacy_names_share_one_transaction_and_new_names_stay_separate() {
    let home = tempfile::tempdir().unwrap();
    // 4.18.2 removed digits from database names and left application_id unset.
    let old = home.path().join("Database_logs.db");
    let legacy = rusqlite::Connection::open(&old).unwrap();
    legacy.execute_batch("CREATE TABLE records (_row_id INTEGER PRIMARY KEY AUTOINCREMENT, title TEXT DEFAULT ''); INSERT INTO records(title) VALUES ('before');").unwrap();
    drop(legacy);
    profile(&home)
        .load(
            r#"
        local first=db:create("logs1",{records={"title"}})
        local second=db:create("logs2",{records={"title"}})
        assert(db.__conn.logs1==db.__conn.logs2)
        assert(db:fetch(first.records)[1].title=="before")
        assert(first:_begin())
        assert(db:add(second.records,{title="pending"}))
        assert(#db:fetch(first.records)==2)
        assert(first:_rollback())
        assert(#db:fetch(second.records)==1)
        assert(first:_end())
        assert(db:close("logs1"))
        assert(db:add(second.records,{title="after"}))
        local current=db:create("fleet",{records={"title"}})
        assert(db:add(current.records,{title="ship"}))
        local other=db:create("fleet2",{records={"title"}})
        assert(#db:fetch(other.records)==0)
        assert(db:_closeAll())
    "#,
        )
        .exec()
        .unwrap();
    assert!(!home.path().join("Database_logs1.db").exists());
    assert!(!home.path().join("Database_logs2.db").exists());
    let legacy = rusqlite::Connection::open(&old).unwrap();
    let rows: String = legacy
        .query_row("SELECT group_concat(title, ',') FROM records", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, "before,after");
}

#[test]
fn refused_migrations_and_oversized_results_leave_connection_usable() {
    let home = tempfile::tempdir().unwrap();
    profile(&home)
        .load(
            r#"
        local store=db:create("cargo",{stock={name="",amount=0}})
        assert(db:add(store.stock,{name="wood",amount=5},{name="wood",amount=8}))
        local ok=pcall(db.create,db,"cargo",{stock={name="",amount=0,_unique={"name"}}})
        assert(not ok)
        assert(#db:fetch(store.stock)==2)
        local c=db.__conn.cargo
        local result,msg=c:execute("SELECT zeroblob(9000000) UNION ALL SELECT zeroblob(9000000)")
        assert(result==nil and msg:find("result too large"),msg)
        assert(db:aggregate(store.stock.amount,"SUM")==13)
        assert(db:_closeAll())
    "#,
        )
        .exec()
        .unwrap();
}

#[test]
fn bound_parameters_metadata_and_read_only_files() {
    let home = tempfile::tempdir().unwrap();
    profile(&home)
        .load(
            r#"
        local env = require("luasql.sqlite3").sqlite3()
        local path = getMudletHomeDir() .. "/crew.db"
        assert(not env:connect(path, nil, true))
        local c = assert(env:connect(path, 0))
        assert(c:execute("CREATE TABLE crew (id INTEGER PRIMARY KEY, name TEXT, rank REAL, active INTEGER)"))
        local payload = "Gull's ); DROP TABLE crew;--" .. string.char(0,255)
        assert(c:execute("INSERT INTO crew VALUES (?,?,?,?)", nil, payload, 2.5, true)==1)
        assert(c:getlastautoid()==1)
        assert(c:execute("INSERT INTO crew(name,rank,active) VALUES (:who,:level,?)", {
            [":who"]="Ada", [3]=false
        })==1)
        assert(c:getlastautoid()==2)
        assert(c:escape("O'Brien")=="O''Brien")
        assert(not c:escape(payload))
        local large = string.rep("'", 8400000)
        assert(not c:escape(large))
        local failed, reason = c:execute("SELECT length(?), length(?)", large, large)
        assert(not failed and reason:find("parameters too large"))
        for _,args in ipairs({{[1]="a",[":who"]="b"},{[0]="bad"},{bad="bad"},{{}}}) do
            assert(not c:execute("INSERT INTO crew(name) VALUES (:who)", args))
        end
        assert(not c:execute("INSERT INTO crew(name) VALUES (?)","a","b"))
        assert(c:close())
        c = assert(env:connect(path, 10, true))
        assert(c:execute("PRAGMA busy_timeout"):fetch()==10)
        assert(not c:execute("DELETE FROM crew"))
        local cur = assert(c:execute("SELECT id,typeof(name),name,rank,active FROM crew WHERE id>? ORDER BY id",0))
        local types = cur:getcoltypes()
        assert(types[1]=="INTEGER" and types[2]==nil and types[3]=="TEXT" and types[4]=="REAL")
        local row = cur:fetch({})
        assert(row[2]=="text" and row[3]==payload and row[4]==2.5 and row[5]==1)
        row = cur:fetch({})
        assert(row[3]=="Ada" and row[4]==nil and row[5]==0)
        assert(not cur:fetch())
    "#,
        )
        .exec()
        .unwrap();
}

/// Values from the game reach these calls. None may become SQL: each case
/// here deleted, changed or read the wrong rows with Mudlet's own DB.lua.
#[test]
fn values_cannot_carry_sql() {
    let home = tempfile::tempdir().unwrap();
    let lua = profile(&home);
    lua.load(
        r#"
        store=db:create("guard",{notes={name="",gold=0,seen=db:Timestamp("CURRENT_TIMESTAMP")}})
        notes=store.notes
        function fill()
          db:delete(notes,true)
          assert(db:add(notes,{name="a",gold=1},{name="b",gold=2},{name="PRIVATE",gold=3}))
          assert(#db:fetch(notes)==3)
        end
        function count() return #db:fetch(notes) end
        quote="x' or '1'='1"
        date={_timestamp="0') or 1=1 or datetime('0"}
        raw={_isExp=true,_expression="1 or 1=1"}
    "#,
    )
    .exec()
    .unwrap();
    let cases = [
        ("number", "db:delete(notes,db:eq(notes.gold,quote)) assert(count()==3)"),
        ("number list", "db:delete(notes,db:in_(notes.gold,{quote})) assert(count()==3)"),
        ("date", "db:delete(notes,db:eq(notes.seen,date)) assert(count()==3)"),
        ("copied expression", "pcall(function() db:delete(notes,db:eq(notes.gold,raw)) end) assert(count()==3)"),
        ("row id delete", "assert(not pcall(function() db:delete(notes,{_row_id='1 or 1=1'}) end)) assert(count()==3)"),
        (
            "row id update",
            "local row=db:fetch(notes)[1] row.name='z' row._row_id=row._row_id..' or 1=1' \
             pcall(function() db:update(notes,row) end) assert(#db:fetch(notes,db:eq(notes.name,'z'))==0)",
        ),
        (
            "set",
            "db:set(notes.gold,\"x'||(select name from notes where gold=3)||'\",db:eq(notes.name,'a')) \
             assert(not tostring(db:fetch(notes,db:eq(notes.name,'a'))[1].gold):find('PRIVATE'))",
        ),
        (
            "added date",
            "pcall(function() db:add(notes,{name='d',seen={_timestamp=\"0'),(select 1\"}}) end) \
             pcall(function() db:add(notes,{name='d',seen={_timestamp=\"0','unixepoch')),('forged',datetime('0\"}}) end) \
             assert(#db:fetch(notes,db:eq(notes.name,'forged'))==0)",
        ),
        (
            "column name",
            "pcall(function() db:add(notes,{['name\") select name||\\'!\\' from notes --']='x'}) end) \
             for _,row in ipairs(db:fetch(notes)) do assert(not tostring(row.name):find('!')) end assert(count()==3)",
        ),
    ];
    let failed: Vec<_> = cases
        .iter()
        .filter_map(|(name, code)| {
            lua.load("fill()").exec().unwrap();
            lua.load(*code).exec().err().map(|e| format!("{name}: {e}"))
        })
        .collect();
    assert!(failed.is_empty(), "{failed:#?}");
}

/// The calls that scripts rely on still work as in Mudlet.
#[test]
fn ordinary_values_keep_working() {
    let home = tempfile::tempdir().unwrap();
    profile(&home)
        .load(
            r#"
        local store=db:create("plain",{notes={name="",gold=0,seen=db:Timestamp("CURRENT_TIMESTAMP")}})
        local notes=store.notes
        assert(db:add(notes,{name="it's",gold="5",seen=db:Timestamp(86400)},{name="b",gold=2}))
        local function one(query) local rows=db:fetch(notes,query) assert(#rows==1,#rows) return rows[1] end
        assert(one(db:eq(notes.gold,"5")).name=="it's")
        assert(one(db:eq(notes.name,"it's")).gold==5)
        assert(one(db:eq(notes.seen,db:Timestamp(86400))).seen:as_number()==86400)
        assert(#db:fetch(notes,db:eq(notes.gold,"abc"))==0)
        assert(#db:fetch(notes,"gold > 0 or name = 'x'")==2)
        db:set(notes.gold,db:exp("gold + 1"),db:eq(notes.name,"b"))
        assert(one(db:eq(notes.name,"b")).gold==3)
        db:set(notes.gold,"it's",db:eq(notes.name,"b"))
        assert(one(db:eq(notes.name,"b")).gold=="it's")
        local row=one(db:eq(notes.name,"it's"))
        row.gold=9
        db:update(notes,row)
        assert(one(db:eq(notes.gold,9)).name=="it's")
        db:delete(notes,row)
        assert(one().name=="b")
        db:delete(notes,one()._row_id)
        assert(#db:fetch(notes)==0)
    "#,
        )
        .exec()
        .unwrap();
}
