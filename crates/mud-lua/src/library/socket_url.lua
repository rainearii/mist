-- The URL component parser is independent of LuaSocket's network bindings.
local function split(text, delimiter)
  local i = text:find(delimiter, 1, true)
  if i then return text:sub(1, i-1), text:sub(i+1) end
  return text
end

local function parse(url, defaults)
  if not url or url == "" then return nil, "invalid url" end
  local parts = {}
  if defaults then
    for k,v in pairs(defaults) do parts[k] = v end
  end

  -- Split before decoding anything. A literal %3F belongs to the path.
  local resource, fragment = split(url, "#")
  local location, query = split(resource, "?")
  if fragment then parts.fragment = fragment end
  if query then parts.query = query end
  local scheme, start = location:match("^([%w][%w+%.%-]*):()")
  if scheme then
    parts.scheme = scheme
    location = location:sub(start)
  end
  if location:sub(1, 2) == "//" then
    local slash = location:find("/", 3, true) or (#location+1)
    parts.authority = location:sub(3, slash-1)
    location = location:sub(slash)
  end
  local path, params = split(location, ";")
  if path ~= "" then parts.path = path end
  if params then parts.params = params end

  if parts.authority then
    local credentials, address = split(parts.authority, "@")
    if address then parts.userinfo = credentials else address = credentials end
    local host, port = address:match("^%[([^%]]+)%]:(.*)$")
    if not host then host = address:match("^%[([^%]]+)%]$") end
    if not host then host, port = split(address, ":") end
    if host ~= "" then parts.host = host end
    if port then parts.port = port end
    if parts.userinfo then
      local user, password = split(parts.userinfo, ":")
      parts.user = user
      if password then parts.password = password end
    end
  end
  return parts
end

if package and package.loaded then package.loaded["socket.url"] = {parse=parse} end
