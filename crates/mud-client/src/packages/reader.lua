-- Read-only handles for packaged files. Scripts often open thousands of files
-- only to check that they exist or to seek to the end for their size. The size
-- is known, so unpack into a temporary file only when something else is asked.
local tmpfile, kind, close = io.tmpfile, io.type, io.close
local handles = setmetatable({}, {__mode="k"})
local shared = newproxy(true)
local meta = getmetatable(shared)
local methods = {}
meta.__index = methods

local function state(file)
    local s = handles[file]
    if not s then error("file expected", 3) end
    if s.closed then error("attempt to use a closed file", 3) end
    return s
end

local function unpacked(s)
    if s.real then return s.real end
    local data, err = s.read()
    if not data then return nil, err end
    local file
    file, err = tmpfile()
    if not file then return nil, err end
    local ok, message = file:write(data)
    if ok then ok, message = file:seek("set", s.at) end
    if not ok then file:close(); return nil, message end
    s.real = file
    return file
end

for _, name in ipairs({"read", "write", "flush", "setvbuf"}) do
    methods[name] = function(file, ...)
        local real, err = unpacked(state(file))
        if not real then return nil, err end
        return real[name](real, ...)
    end
end

function methods.lines(file)
    local real, err = unpacked(state(file))
    if not real then error(err, 2) end
    return real:lines()
end

function methods.seek(file, whence, offset)
    local s = state(file)
    if not s.real then
        local from = ({set=0, cur=s.at, ["end"]=s.size})[whence or "cur"]
        local at = from and type(offset or 0) == "number" and from + (offset or 0)
        if at and at >= 0 and at % 1 == 0 then
            s.at = at
            return at
        end
    end
    local real, err = unpacked(s)
    if not real then return nil, err end
    return real:seek(whence, offset)
end

function methods.close(file)
    local s = state(file)
    s.closed = true
    if s.real then return s.real:close() end
    return true
end

function meta.__tostring(file)
    return handles[file].closed and "file (closed)" or "file (packaged)"
end

function io.type(file)
    local s = handles[file]
    if s then return s.closed and "closed file" or "file" end
    return kind(file)
end

function io.close(...)
    local file = ...
    if handles[file] then return file:close() end
    return close(...)
end

for _, key in ipairs({"input", "output"}) do
    local stream = io[key]
    if stream then
        io[key] = function(file)
            if handles[file] then
                file = assert(unpacked(state(file)))
            end
            return stream(file)
        end
    end
end

return function(size, read)
    local file = newproxy(shared)
    handles[file] = {size=size, read=read, at=0}
    return file
end
