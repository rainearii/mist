-- TLuaInterpreter::installLazyGlobals. Keep these references private so
-- user metatables cannot intercept host writes or nested-dispatch saves.
local globals, read, write, same = _G, rawget, rawset, rawequal
local get, set, kind = getmetatable, setmetatable, type
local environment = getfenv
local meta = get(globals)
if meta == nil then
    meta = {}
    set(globals, meta)
end
local pending = {}
local enabled, exposed = true, false
-- Tables looked up by what they are, which no __eq of a script can answer for.
local own, armed = { [globals] = true }, {}
local function capture(key)
    return key == "matches" or key == "multimatches" or key == "line"
end
local function fetch(key)
    local build = pending[key]
    if build then
        if read(globals, key) == nil then
            local value = build()
            -- Allocation can run a finalizer which settles this read first.
            if pending[key] == build and read(globals, key) == nil then
                write(globals, key, value)
            end
        end
        if pending[key] == build then pending[key] = nil end
    end
    return read(globals, key)
end
local function flush()
    fetch("matches")
    fetch("multimatches")
    fetch("line")
end
local function index(t, key)
    if same(t, globals) and capture(key) then return fetch(key) end
end
local function newindex(t, key, value)
    if same(t, globals) and capture(key) then pending[key] = nil end
    write(t, key, value)
end
local function arm()
    local mt = get(globals)
    if not enabled or kind(mt) ~= "table" or read(mt, "__metatable") ~= nil then return false end
    local i, n = read(mt, "__index"), read(mt, "__newindex")
    if (i ~= nil and i ~= index) or (n ~= nil and n ~= newindex) then return false end
    write(mt, "__index", index)
    write(mt, "__newindex", newindex)
    meta, exposed, armed = mt, false, { [mt] = true }
    return true
end
local function retire()
    flush()
    local mt = get(globals)
    if kind(mt) == "table" then
        if read(mt, "__index") == index then write(mt, "__index", nil) end
        if read(mt, "__newindex") == newindex then write(mt, "__newindex", nil) end
    end
end
local function ready()
    if not enabled then return false end
    if not exposed and same(get(globals), meta) and kind(meta) == "table" and
        read(meta, "__index") == index and read(meta, "__newindex") == newindex then
        return true
    end
    exposed = true
    retire()
    return false
end
if arm() then
    write(globals, "getmetatable", function(...)
        local t = ...
        local result = get(...)
        if same(t, globals) or (kind(result) == "table" and same(result, get(globals))) then
            flush()
            exposed = true
        end
        return result
    end)
    write(globals, "setmetatable", function(...)
        local t = ...
        if same(t, globals) then flush() end
        local result = set(...)
        if same(t, globals) then exposed = true end
        return result
    end)
    write(globals, "rawget", function(...)
        local t, key = ...
        if same(t, globals) and capture(key) then flush() end
        return read(...)
    end)
else
    enabled = false
end
local function publish(name, value, builder)
    local target = environment and environment(0) or globals
    if not same(target, globals) then
        flush()
        if builder then value = builder() end
        write(target, name, value)
        return
    end
    pending[name] = nil
    if ready() then
        pending[name] = builder or function() return value end
        write(globals, name, nil)
    else
        if builder then value = builder() end
        write(globals, name, value)
    end
end
return {
    flush = flush,
    -- Runs for each line of the game, so the usual case is spelled out:
    -- publish() with ready(), where nothing has touched the globals. Off counts
    -- as touched: retire() takes our functions out of the metatable.
    line = function(builder)
        return function()
            if not exposed and own[environment and environment(0) or globals] and
                armed[get(globals)] and read(meta, "__index") == index and
                read(meta, "__newindex") == newindex then
                pending.line = builder
                write(globals, "line", nil)
            else
                publish("line", nil, builder)
            end
        end
    end,
    rearm = function()
        if enabled then return arm() end
    end,
    enabled = function(on)
        enabled = on
        if not on then retire()
        elseif not exposed then arm() end
    end,
    publish = publish,
    clear = function(empty, multi)
        local target = environment and environment(0) or globals
        if not same(target, globals) then
            flush()
            write(target, "matches", empty)
            write(target, "multimatches", multi)
            return
        end
        pending.matches, pending.multimatches = nil, nil
        write(globals, "matches", empty)
        if ready() then
            pending.multimatches = function() return multi end
            write(globals, "multimatches", nil)
        else
            write(globals, "multimatches", multi)
        end
    end,
}
