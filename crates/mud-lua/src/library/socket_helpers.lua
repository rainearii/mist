-- Adapters operate on an existing handle. They never bind or open a socket.
local socket, adapters = ...
setmetatable(adapters, {__mode = "k"})
local pcall, error, type, getmetatable = pcall, error, type, getmetatable
local failure = {}
function socket.newtry(finalize)
  return function(...)
    local ok, reason = ...
    if ok then return ... end
    if finalize then pcall(finalize) end
    error(setmetatable({reason}, failure), 0)
  end
end
socket.try = socket.newtry()

-- Preserve nil holes and trailing nils. Only catch our own try exceptions.
local function result(ok, ...)
  if ok then return ... end
  local err = ...
  if type(err) == "table" and getmetatable(err) == failure then
    return nil, err[1]
  end
  error(err, 0)
end
function socket.protect(fn)
  return function(...)
    return result(pcall(fn, ...))
  end
end

function socket.choose(choices)
  return function(name, ...)
    if type(name) ~= "string" then return choices.default(name, ...) end
    local factory = choices[name]
    if not factory then error("unknown key (" .. name .. ")", 2) end
    return factory(...)
  end
end

socket.BLOCKSIZE = 2048
local function adapter(handle, call)
  local wrapper = setmetatable({
    dirty = function() return handle:dirty() end,
  }, {__call = call})
  adapters[wrapper] = handle
  return wrapper
end
local function sink(close)
  return function(handle)
    return adapter(handle, function(_, chunk)
      if chunk then return handle:send(chunk) end
      if close then handle:close() end
      return 1
    end)
  end
end
socket.sinkt = {["keep-open"] = sink(false), ["close-when-done"] = sink(true)}
socket.sinkt.default = socket.sinkt["keep-open"]
socket.sink = socket.choose(socket.sinkt)

socket.sourcet = {}
socket.sourcet["by-length"] = function(handle, remaining)
  return adapter(handle, function()
    if remaining <= 0 then return nil end
    local bytes, err = handle:receive(math.min(socket.BLOCKSIZE, remaining))
    if not bytes then return nil, err end
    remaining = remaining - #bytes
    return bytes
  end)
end
socket.sourcet["until-closed"] = function(handle)
  local done = false
  return adapter(handle, function()
    if done then return nil end
    local bytes, err, tail = handle:receive(socket.BLOCKSIZE)
    if bytes then return bytes end
    if err ~= "closed" then return nil, err end
    done = true
    handle:close()
    return tail
  end)
end
socket.sourcet.default = socket.sourcet["until-closed"]
socket.source = socket.choose(socket.sourcet)
