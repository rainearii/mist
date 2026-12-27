-- Stream protocol documented at https://lunarmodules.github.io/luasocket/ltn12.html
-- This module only operates on data and handles supplied by the caller.
local source, sink, filter, pump = {}, {}, {}, {}
local api = { source=source, sink=sink, filter=filter, pump=pump,
              BLOCKSIZE=2048, _VERSION="LTN12 1.0.3" }

local function size()
  local n = api.BLOCKSIZE
  assert(type(n) == "number" and n > 0 and n < math.huge and n == math.floor(n),
         "invalid LTN12 block size")
  return n
end

function pump.step(read, write)
  local chunk, reason = read()
  local ok, failure = write(chunk, reason)
  if chunk and ok then return 1 end
  return nil, reason or failure
end

function pump.all(read, write, step)
  step = step or pump.step
  while true do
    local ok, err = step(read, write)
    if not ok then
      if err then return nil, err end
      return 1
    end
  end
end

function source.error(reason)
  return function() return nil, reason end
end
sink.error = source.error

function source.empty()
  return function() return nil end
end

function sink.null()
  return function() return 1 end
end

function source.string(data)
  if not data then return source.empty() end
  local pos = 1
  return function()
    if pos > #data then return nil end
    local chunk = data:sub(pos, pos + math.min(size(), #data) - 1)
    pos = pos + #chunk
    return chunk
  end
end

function source.table(items)
  local pos = 0
  return function()
    pos = pos + 1
    return items[pos]
  end
end

function sink.table(items)
  items = items or {}
  return function(chunk)
    if chunk then items[#items+1] = chunk end
    return 1
  end, items
end

function source.file(file, reason)
  if not file then return source.error(reason or "unable to open file") end
  return function()
    if not file then return nil end
    local chunk, err = file:read(size())
    if not chunk then
      file:close()
      file = nil
    end
    return chunk, err
  end
end

function sink.file(file, reason)
  if not file then return sink.error(reason or "unable to open file") end
  return function(chunk)
    if chunk then return file:write(chunk) end
    local _, err = file:close()
    if err then return nil, err end
    return 1
  end
end

function source.cat(...)
  local readers, pos = {...}, 1
  return function()
    while readers[pos] do
      local chunk, err = readers[pos]()
      if chunk or err then return chunk, err end
      pos = pos + 1
    end
    return nil
  end
end

function source.rewind(read)
  local pending = {}
  return function(chunk)
    if chunk then pending[#pending+1] = chunk
    elseif #pending > 0 then return table.remove(pending)
    else return read() end
  end
end

local function simplify(current)
  return function(...)
    local result, next_step = current(...)
    if not result then return nil, next_step end
    if next_step then current = next_step end
    return result
  end
end
source.simplify, sink.simplify = simplify, simplify

function filter.cycle(low, context, extra)
  return function(chunk)
    local output
    output, context = low(context, chunk, extra)
    return output
  end
end

-- A filter accepts "" to release buffered chunks and nil to finish.
-- Drain the downstream filter before requesting more upstream output.
local function compose(first, second)
  local draining, finished = false, false
  return function(input)
    if finished then return second(nil) end
    if draining then
      local out = second("")
      if out ~= "" then return out end
      draining = false
    end
    while true do
      local chunk = first(input)
      if chunk == "" then return "" end
      local out = second(chunk)
      if not chunk then finished = true return out end
      if out ~= "" then
        draining = true
        return out
      end
      if input then input = "" end
    end
  end
end

function filter.chain(first, ...)
  for i = 1, select("#", ...) do
    first = compose(first, select(i, ...))
  end
  return first
end

function source.chain(read, ...)
  local transform = filter.chain(...)
  local pending, done = false, false
  return function()
    while not done do
      if pending == false then
        local err
        pending, err = read()
        if err then done = true return nil, err end
      end
      local out = transform(pending)
      if not out then done = true return nil end
      if out == "" then
        assert(pending, "filter requested input after EOF")
        pending = false
      else
        if pending then pending = "" end
        return out
      end
    end
    return nil
  end
end

function sink.chain(transform, write, ...)
  if select("#", ...) > 0 then
    return sink.chain(compose(transform, write), ...)
  end
  return function(input, reason)
    -- Ignore incoming empty chunks, but pass the filter's drain marker
    -- through to the sink. It can flush buffered data or report failure.
    if input == "" then return 1 end
    local marker = input and ""
    while true do
      local out = transform(input)
      assert(out ~= "" or marker, "filter requested input after EOF")
      assert(out or not marker, "filter ended before EOF")
      local ok, err = write(out, reason)
      if not ok then return nil, err end
      if out == marker then return 1 end
      input = marker
    end
  end
end

return api
