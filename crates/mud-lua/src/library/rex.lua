-- Common Lrexlib PCRE2 calls. Lua indices count bytes, including for UTF-8.
local compile, config, makeTables = ...
local methods, api = {}, {_VERSION="M*st rex (PCRE2)"}
methods.__index = methods
local function copy(src,t)
  t = t or {}
  for k,v in pairs(src) do t[k] = v end
  return t
end
local version = config.version
config.version = nil
api.maketables = makeTables
function api.version() return version end
function api.config(t) return copy(config,t) end

local options = {
  CASELESS=8, DOTALL=32, DUPNAMES=64, EXTENDED=128, MULTILINE=1024,
  NEVER_UTF=4096, NO_AUTO_CAPTURE=8192, UCP=131072, UNGREEDY=262144, UTF=524288,
  ALLOW_EMPTY_CLASS=1, ALT_BSUX=2, DOLLAR_ENDONLY=16, FIRSTLINE=256,
  MATCH_UNSET_BACKREF=512, NO_AUTO_POSSESS=16384, NO_DOTSTAR_ANCHOR=32768,
  NO_START_OPTIMIZE=65536, NEVER_BACKSLASH_C=1048576, ALT_CIRCUMFLEX=2097152,
  ALT_VERBNAMES=4194304, EXTENDED_MORE=16777216, LITERAL=33554432,
  ANCHORED=-2147483648, ENDANCHORED=536870912,
  NOTBOL=1, NOTEOL=2, NOTEMPTY=4, NOTEMPTY_ATSTART=8, PARTIAL_SOFT=16,
  JIT_COMPLETE=1, JIT_PARTIAL_SOFT=2, JIT_PARTIAL_HARD=4,
  PARTIAL_HARD=32, DFA_SHORTEST=128, NO_JIT=8192,
}
function api.flags(t) return copy(options,t) end
local function mask(n)
  if not n then return 0 end
  assert(type(n)=="number" and n>=-2147483648 and n<4294967296 and n%1==0, "invalid PCRE2 flags")
  return n % 4294967296
end

function api.new(pattern, flags, tables)
  if getmetatable(pattern) == methods then return pattern end
  if type(flags) == "string" then
    assert(not flags:find("[^imsxJnU]"), "unsupported PCRE2 compile flags")
    local n = 0
    for k,v in pairs({i=8,s=32,J=64,x=128,m=1024,n=8192,U=262144}) do
      if flags:find(k) then n = n+v end
    end
    flags = n
  end
  -- PCRE2's built-in tables implement the C locale without calling setlocale.
  if tables=="C" or tables=="POSIX" then tables=nil end
  local bind, names, info, jit = compile(pattern,mask(flags),tables)
  local function jit_compile(_,opts)
    local ok,err,updated = jit(mask(opts or options.JIT_COMPLETE))
    if not ok then return false,err end
    info = updated
    return true
  end
  -- utf8 pattern adapters bind a subject without execution options.
  local function attach(s,ef,slots,work) return bind(s,ef or 0,slots,work) end
  return setmetatable({bind=attach, names=names, jit_compile=jit_compile, info=function() return copy(info) end}, methods)
end

local function groups(s,p)
  local values = {}
  for i=3,#p,2 do
    values[#values+1] = (p.positions and p.positions[#values+1]) or (p[i] and s:sub(p[i],p[i+1]))
  end
  return values
end
local function captures(s,p)
  if #p == 2 then return s:sub(p[1],p[2]) end
  return unpack(groups(s,p))
end
local function first(r,s,init,ef,slots,work)
  init = init or 1
  if init < 0 then init = #s + init + 1 end
  if init <= #s+1 then return r.bind(s,mask(ef),slots,work)(math.max(1,init)) end
end
function methods:dfa_exec(s,init,ef,slots,work)
  if type(s) == "number" then s = tostring(s) end
  local p = first(self,s,init,ef,slots or 100,work or 100)
  if not p then return nil end
  local ends = {}
  for i=2,#p,2 do ends[i/2]=p[i] end
  return p[1],ends,p.rc
end
function methods:match(s,init,ef)
  if type(s) == "number" then s = tostring(s) end
  local p = first(self,s,init,ef)
  if p then return captures(s,p) end
  return nil
end
function methods:find(s,init,ef)
  if type(s) == "number" then s = tostring(s) end
  local p = first(self,s,init,ef)
  if p then return p[1],p[2],unpack(groups(s,p)) end
  return nil
end
-- Lrexlib PCRE2 lpcre2.c exposes both names for the same operation.
-- Only report fields obtainable from our compiled pattern.
function methods:patterninfo() return self.info() end
methods.fullinfo = methods.patterninfo

-- exec changes numeric entries to byte pairs, but named keys still hold
-- matched strings (including empty strings) or false for unset captures.
local function table_match(r,s,init,ef,offsets)
  if type(s) == "number" then s = tostring(s) end
  local p = first(r,s,init,ef)
  if not p then return nil end
  local t = {}
  if offsets then
    for i=3,#p do t[i-2] = p[i] end
  else
    t = groups(s,p)
  end
  for name,i in pairs(r.names) do
    local a,b = p[2*i+1],p[2*i+2]
    t[name] = a and s:sub(a,b)
  end
  return p[1],p[2],t
end
function methods:tfind(s,init,ef) return table_match(self,s,init,ef,false) end
function methods:exec(s,init,ef) return table_match(self,s,init,ef,true) end
function api.match(s,r,init,cf,ef,tables) return api.new(r,cf,tables):match(s,init,ef) end
function api.find(s,r,init,cf,ef,tables) return api.new(r,cf,tables):find(s,init,ef) end

local function scan(s,r,cf,ef,tables)
  local search = api.new(r,cf,tables).bind(s,mask(ef))
  local pos, last = 1
  return function()
    while pos <= #s+1 do
      local p = search(pos)
      if not p then pos = #s+2; return end
      pos = p[2]+1
      if p[1] == pos then
        repeat pos = pos+1 until p.binary or pos > #s or s:byte(pos) < 128 or s:byte(pos) >= 192
      end
      if p[2] ~= last then last = p[2]; return p end
    end
  end
end
function api.gmatch(s,r,cf,ef,tables)
  if type(s) == "number" then s = tostring(s) end
  local nextMatch = scan(s,r,cf,ef,tables)
  return function()
    local p = nextMatch()
    if p then return captures(s,p) end
  end
end
function api.split(s,r,cf,ef,tables)
  if type(s) == "number" then s = tostring(s) end
  local nextMatch, from = scan(s,r,cf,ef,tables), 1
  return function()
    if not from then return end
    local p, start = nextMatch(), from
    if not p then from = nil; return s:sub(start) end
    from = p[2]+1
    return s:sub(start,p[1]-1),captures(s,p)
  end
end
function api.count(s,r,cf,ef,tables)
  if type(s) == "number" then s = tostring(s) end
  local n = 0
  for _ in scan(s,r,cf,ef,tables) do n = n+1 end
  return n
end
function api.gsub(s,r,repl,limit,cf,ef,tables)
  if type(s) == "number" then s = tostring(s) end
  local out, from, total, changed = {}, 1, 0, 0
  local nextMatch = scan(s,r,cf,ef,tables)
  local decide
  if type(limit) == "function" then decide,limit=limit,nil end
  while not limit or total < limit do
    local p = nextMatch()
    if not p then break end
    total = total+1
    local val
    if type(repl) == "function" then val = repl(captures(s,p))
    elseif type(repl) == "table" then val = repl[captures(s,p)]
    else
      val = tostring(repl):gsub("%%(.)",function(c)
        local n = tonumber(c)
        if not n then return c end
        if #p == 2 and n == 1 then n = 0 end
        if p.positions and p.positions[n] then return p.positions[n] end
        local a,b = p[2*n+1],p[2*n+2]
        assert(a ~= nil, "invalid capture index")
        return a and s:sub(a,b) or ""
      end)
    end
    if decide then
      local choice,more = decide(p[1],p[2],val)
      if type(choice)=="string" or type(choice)=="number" then val=tostring(choice)
      elseif not choice then val=nil end
      if more then
        decide=nil
        if type(more)=="number" then limit=total+more end
      end
    end
    if val then
      out[#out+1] = s:sub(from,p[1]-1)
      out[#out+1] = val
      changed, from = changed+1,p[2]+1
    end
  end
  out[#out+1] = s:sub(from)
  return table.concat(out),total,changed
end
rex = api
rex_pcre = api
if package and package.loaded then
  package.loaded.rex = api
  package.loaded.rex_pcre = api
  package.loaded.rex_pcre2 = api
end
