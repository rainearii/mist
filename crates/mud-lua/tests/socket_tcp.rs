use mlua::Lua;
use mud_lua::profile::Profile;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

#[test]
fn nonblocking_download_selects_buffered_data_and_resumes_partial_reads() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let lua = Lua::new();
    Profile::new("Map", "/tmp").register(&lua).unwrap();
    lua.globals()
        .set("port", listener.local_addr().unwrap().port())
        .unwrap();
    lua.load(
        r#"
        socket = require("socket")
        client = socket.tcp()
        assert(client:settimeout(0, "t"))
        local _, err = client:connect("127.0.0.1", port)
        assert(err == "timeout")
        local _,w,e=socket.select({}, {client}, 5)
        assert(w[1]==client and w[client]==1 and not e)
        assert(client:send("!GET / HTTP/1.0\r\n\r\n!", 2, -2)==19)
    "#,
    )
    .exec()
    .unwrap();
    let (mut peer, _) = listener.accept().unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut request = [0; 18];
    peer.read_exact(&mut request).unwrap();
    assert_eq!(&request, b"GET / HTTP/1.0\r\n\r\n");
    peer.write_all(b"HTTP/1.0 200 OK\r\nSize: 4\r\n\r\na\x00").unwrap();
    lua.load(
        r#"
        -- A writable socket returns at once, so wait for the reply first.
        assert(socket.select({client},nil,5)[1]==client)
        local r,w,e=socket.select({client},{client},5)
        assert(r[1]==client and w[1]==client and not e)
        assert(client:receive("*l")=="HTTP/1.0 200 OK")
        local r=socket.select({client},nil,0)
        assert(r[client]==1)
        local source, sink=socket.source(client), socket.sink(client)
        local readable,writable=socket.select({source},{sink},1)
        assert(readable[source]==1 and readable[1]==source and not readable[client])
        assert(writable[sink]==1 and writable[1]==sink and not writable[client])
        local k,v=socket.skip(2, string.find(client:receive(), "^(.-):%s*(.*)"))
        assert(k=="Size" and v=="4" and client:receive()=="")
        local content, err, prefix=client:receive(4)
        assert(not content and err=="timeout" and prefix=="a\0")
        local r,w,e=socket.select({client},{},0)
        assert(#r==0 and #w==0 and e=="timeout")
        partial=prefix
    "#,
    )
    .exec()
    .unwrap();
    peer.write_all(&[255, b'b']).unwrap();
    drop(peer);
    lua.load(
        r#"
        -- The total limit is still 0, and the smaller limit wins.
        assert(client:settimeout(5, "t"))
        assert(client:receive("4",partial)=="a\0\255b")
        local line, err, partial = client:receive()
        assert(not line and err=="closed" and partial=="")
        assert(client:close() and client:close())
        local n,e,last = client:send("!")
        assert(not n and e=="closed" and last==0)
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn blocking_tcp_reads_to_eof() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let lua = Lua::new();
    Profile::new("Map", "/tmp").register(&lua).unwrap();
    lua.globals()
        .set("port", listener.local_addr().unwrap().port())
        .unwrap();
    lua.load(
        r#"
        client = require("socket").tcp()
        assert(client:settimeout(5))
        assert(client:connect("127.0.0.1",port))
    "#,
    )
    .exec()
    .unwrap();
    let (mut peer, _) = listener.accept().unwrap();
    peer.write_all(b"test\nbytes").unwrap();
    drop(peer);
    lua.load(r#"assert(client:receive("*a")=="test\nbytes")"#)
        .exec()
        .unwrap();
}

#[test]
fn convenience_connect_reports_endpoints_and_allows_a_reply_after_half_close() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let lua = Lua::new();
    Profile::new("Map", "/tmp").register(&lua).unwrap();
    lua.globals()
        .set("port", listener.local_addr().unwrap().port())
        .unwrap();
    let client_port: u16 = lua
        .load(
            r#"
        local socket = require("socket")
        assert(socket.gettime() > 1000000000)
        assert(not socket.connect("127.0.0.1",port,"127.0.0.1"))
        client = assert(socket.connect("127.0.0.1",port))
        assert(client:settimeout(5))
        assert(client:setoption("tcp-nodelay",true) and client:getoption("tcp-nodelay"))
        assert(client:setoption("tcp-nodelay",false) and not client:getoption("tcp-nodelay"))
        local host,remote,family = client:getpeername()
        assert(host=="127.0.0.1" and remote==port and family=="inet")
        local localip,localport,kind = client:getsockname()
        assert(localip==host and kind==family)
        assert(not client:dirty())
        assert(client:send("!abc!",2,-2)==4)
        assert(not pcall(client.shutdown,client,"invalid"))
        assert(client:shutdown("send"))
        return localport
    "#,
        )
        .eval()
        .unwrap();
    let (mut peer, addr) = listener.accept().unwrap();
    assert_eq!(addr.port(), client_port);
    peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut request = Vec::new();
    peer.read_to_end(&mut request).unwrap();
    assert_eq!(request, b"abc");
    peer.write_all(b"one\r\ntwo").unwrap();
    drop(peer);
    lua.load(
        r#"
        assert(client:receive()=="one")
        local r,s,t = client:getstats()
        assert(r==5 and s==3 and t>=0)
        assert(client:setstats(nil,0,42))
        local result,err,partial = client:receive(7,"x")
        assert(not result and err=="closed" and partial=="xtwo")
        r,s,t = client:getstats()
        assert(r==8 and s==0 and t>=42)
        assert(not client:dirty())
        client:close()
        local _,why = client:getpeername()
        assert(why=="closed")
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn timeout_modes_survive_connect_and_reset_independently() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let lua = Lua::new();
    Profile::new("Map", "/tmp").register(&lua).unwrap();
    lua.globals()
        .set("port", listener.local_addr().unwrap().port())
        .unwrap();
    lua.load(
        r#"
        client = require("socket").tcp()
        function check(block, total)
            local b,t = client:gettimeout()
            assert(b == block and t == total)
        end
        check(-1,-1)
        assert(client:settimeout(2.5))
        assert(client:settimeout(5,"t"))
        assert(not pcall(client.settimeout,client,7,"bad"))
        check(2.5,5)
        assert(client:connect("127.0.0.1",port))
        check(2.5,5)
        assert(client:settimeout(0,"b"))
        assert(client:settimeout(3,"r"))
        check(0,3)
        local _,e = client:receive()
        assert(e=="timeout")
        assert(client:settimeout(nil))
        check(-1,3)
        assert(client:settimeout(0.03,"t"))
    "#,
    )
    .exec()
    .unwrap();
    let (mut peer, _) = listener.accept().unwrap();
    peer.write_all(b"part").unwrap();
    lua.load(
        r#"
        assert(require("socket").select({client}, {}, 5)[1] == client)
        local data,e,p = client:receive()
        assert(not data and e=="timeout" and p=="part")
        partial=p
    "#,
    )
    .exec()
    .unwrap();
    peer.write_all(b"ial\n").unwrap();
    lua.load(
        r#"
        assert(client:receive("*l",partial)=="partial")
        assert(client:settimeout(-1,"t"))
        check(-1,-1)
        client:close()
    "#,
    )
    .exec()
    .unwrap();
}

#[test]
fn total_timeout_caps_a_line_even_if_the_peer_keeps_writing() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let lua = Lua::new();
    Profile::new("Map", "/tmp").register(&lua).unwrap();
    lua.globals()
        .set("port", listener.local_addr().unwrap().port())
        .unwrap();
    lua.load(
        r#"
        client = assert(require("socket").connect("127.0.0.1",port))
        assert(client:settimeout(0.15,"t"))
        assert(client:settimeout(1,"b"))
    "#,
    )
    .exec()
    .unwrap();
    let (mut peer, _) = listener.accept().unwrap();
    peer.write_all(b"start").unwrap();
    let sender = std::thread::spawn(move || {
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(40));
            peer.write_all(b".").unwrap();
        }
        peer.write_all(b"\n").unwrap();
    });
    lua.load(
        r#"
        local data,e,p = client:receive("*l")
        assert(not data and e=="timeout" and p:sub(1,5)=="start")
        assert(client:settimeout(nil,"t"))
        assert(client:receive("*l",p)=="start..........")
        client:close()
    "#,
    )
    .exec()
    .unwrap();
    sender.join().unwrap();
}

#[test]
fn socket_protect_and_transfer_helpers_preserve_lua_results_and_stream_boundaries() {
    let lua = Lua::new();
    Profile::new("Map", "/tmp").register(&lua).unwrap();
    lua.load(
        r##"
        local socket = require("socket")
        local finalized = 0
        local check = socket.newtry(function()
            finalized = finalized + 1
            error("cleanup")
        end)
        local attempt = socket.protect(function(...) return check(...) end)
        assert(select("#", attempt(1, nil, "ok", nil)) == 4)
        local ok, gap, msg = attempt(0, nil, "ok")
        assert(ok == 0 and gap == nil and msg == "ok" and finalized == 0)
        local n, reason = attempt(nil, "timeout", 2)
        assert(n == nil and reason == "timeout" and finalized == 1)
        assert(select(2, socket.protect(socket.try)(false, "closed")) == "closed")
        local sentinel = {"not a socket failure"}
        local success, original = pcall(socket.protect(function() error(sentinel) end))
        assert(not success and original == sentinel)

        local stream = { data = "abc\0def", closes = 0, writes = {} }
        function stream:receive(n)
            local part = self.data:sub(1,n)
            self.data = self.data:sub(#part+1)
            if #part == n then return part end
            return nil, "closed", part
        end
        function stream:send(chunk)
            table.insert(self.writes, chunk)
            return #chunk
        end
        function stream:dirty() return self.data ~= "" end
        function stream:close() self.closes = self.closes + 1 end

        local old = socket.BLOCKSIZE
        socket.BLOCKSIZE = 2
        local source = socket.source("by-length", stream, 3)
        local sink = socket.sink(stream)
        assert(source:dirty() and sink:dirty())
        assert(sink(source()) == 2 and sink(source()) == 1)
        assert(source() == nil and sink(nil) == 1)
        assert(table.concat(stream.writes) == "abc" and stream.closes == 0)
        socket.BLOCKSIZE = old
        source = socket.source(stream)
        assert(source() == "\0def" and not source:dirty())
        assert(source() == nil and stream.closes == 1)
        local closed = socket.sink("close-when-done", stream)
        assert(closed(nil) == 1 and stream.closes == 2)
        assert(not pcall(socket.source, "invalid", stream))
        local short = socket.source("by-length", stream, 12)
        assert(select(2, short()) == "closed")
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn ltn12_streams_socket_chunks_and_propagates_failures() {
    let lua = Lua::new();
    Profile::new("Map", "/tmp").register(&lua).unwrap();
    lua.load(
        r##"
        local l = require("ltn12")
        local source, sink, pump = l.source, l.sink, l.pump
        local socket = require("socket")
        assert(l == require("ltn12"))
        l.BLOCKSIZE = 2
        local stream = {data = "cde", closed = 0}
        function stream:receive(n)
          local part = self.data:sub(1, n)
          self.data = self.data:sub(#part+1)
          if #part == n then return part end
          return nil, "closed", part
        end
        function stream:close() self.closed = self.closed + 1 end
        local write, chunks = sink.table()
        local read = source.cat(source.string("ab\0"), source.empty(), socket.source(stream))
        local steps = 0
        assert(pump.all(read, write, function(...)
          steps = steps + 1
          return pump.step(...)
        end))
        assert(steps == 4 and stream.closed == 1)
        assert(table.concat(chunks) == "ab\0cde" and chunks[1] == "ab")

        local ok, err = pump.all(source.error("broken"), function(chunk, reason)
          assert(chunk == nil and reason == "broken")
          return nil, "other"
        end)
        assert(not ok and err == "broken")
        assert(select(2,pump.all(source.string("x"), sink.error("full"))) == "full")
        assert(select(2,source.file(nil,"missing")()) == "missing")
        assert(select(2,sink.file(nil,"locked")("x")) == "locked")
        -- A missing handle without an OS message must not look like EOF.
        local read_ok, read_err = pump.all(source.file(nil), sink.null())
        assert(read_ok == nil and read_err == "unable to open file")
        local write_ok, write_err = pump.all(source.string("discarded"), sink.file(nil))
        assert(write_ok == nil and write_err == "unable to open file")

        local src = source.rewind(source.table({"z"}))
        src("b")
        src("a")
        assert(src() == "a" and src() == "b" and src() == "z" and not src())
        local fancy = source.simplify(function() return "x", source.string("y") end)
        local file = {writes = {}, closed = 0}
        function file:write(c) table.insert(self.writes,c) return true end
        file.close = stream.close
        assert(pump.all(fancy, sink.file(file)))
        assert(file.closed == 1 and table.concat(file.writes) == "xy")
        file.read = source.table({"hello", "world"})
        assert(pump.all(source.file(file), sink.null()) and file.closed == 2)
        local writer = sink.simplify(function() return 1, sink.error("ended") end)
        assert(writer("x") and select(2, writer("y")) == "ended")
    "##,
    )
    .exec()
    .unwrap();
}

#[test]
fn ltn12_chains_drain_buffered_filters_in_order() {
    let lua = Lua::new();
    Profile::new("Map", "/tmp").register(&lua).unwrap();
    lua.load(
        r##"
        local l = require("ltn12")
        local function decorate()
          return l.filter.cycle(function(n, chunk, suffix)
            if chunk == "" then return "", n end
            if not chunk then
              if n then return suffix, nil end
              return nil
            end
            return n .. chunk, n + 1
          end, 1, "!")
        end
        local function duplicate()
          local pending
          return function(chunk)
            if pending then
              assert(not chunk or chunk == "")
              local value = pending
              pending = nil
              return value
            end
            if chunk and chunk ~= "" then pending = chunk end
            return chunk
          end
        end
        local tap, seen = l.sink.table()
        local copy = l.sink.chain(duplicate(), tap)
        assert(copy("") == 1 and #seen == 0)
        assert(copy("a") == 1 and copy("b") == 1 and copy(nil) == 1)
        assert(#seen == 6 and table.concat(seen, ",") == "a,a,,b,b,")
        local flush = l.sink.chain(duplicate(), function(chunk)
          if chunk == "" then return nil, "flush failed" end
          return 1
        end)
        local ok, reason = flush("a")
        assert(ok == nil and reason == "flush failed")
        local ended = false
        local function once(chunk)
          assert(not ended)
          ended = chunk == nil
          return chunk
        end
        local drain = l.filter.chain(once, decorate())
        assert(drain(nil) == "!" and drain(nil) == nil)
        for _, direction in ipairs({"read", "write"}) do
          local read = l.source.table({"a", "b"})
          local write, data = l.sink.table()
          if direction == "read" then
            read = l.source.chain(read, duplicate(), decorate(), duplicate())
          else
            write = l.sink.chain(duplicate(), decorate(), duplicate(), write)
          end
          assert(l.pump.all(read, write))
          assert(table.concat(data) == "1a1a2a2a3b3b4b4b!!")
        end
    "##,
    )
    .exec()
    .unwrap();
}
