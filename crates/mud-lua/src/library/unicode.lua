-- The Lua half of the utf8 library for profile scripts: positions, widths, and
-- string functions that count characters instead of bytes.
--
-- unicode.rs loads this and passes the table u with the parts written in Rust.
-- The helpers taken out of u below (indexes, scalar, measure, columns,
-- clusters) are private and must not reach scripts. pattern() turns a Lua
-- pattern into a regular expression for rex. The result is the global utf8.
local u = ...
local indexes, scalar, rex = u.indexes, u.scalar, rex
u.indexes, u.scalar = nil,nil
local function relative(i,n)
  if i < 0 then return n+i end
  return i
end
local measure = u.measure
u.measure = nil
function u.len(s,i,j,lax)
  i,j=relative(i or 1,#s+1),relative(j or -1,#s+1)
  assert(i>=1 and i<=#s+1,"initial position out of bounds")
  assert(j<=#s,"final position out of bounds")
  local count,err=measure(s,i-1,math.max(0,j),not not lax)
  if err then return nil,err end
  return count
end
local charpattern = "[%z\1-\127\194-\244][\128-\191]*"
u.charpattern = charpattern
local function continuation(s,i)
  local b = s:byte(i)
  return b and b >= 128 and b < 192
end
-- Walk from a byte position without building an index of the whole string
-- on each iteration. The byte after the last character is a valid cursor.
local function walk(s,i,n)
  assert(i%1==0 and n%1==0,"integer expected")
  if i<1 or i>#s+1 then return end
  while n>0 and i<=#s do
    repeat i=i+1 until not continuation(s,i)
    n=n-1
  end
  while n<0 and i>1 do
    repeat i=i-1 until i==1 or not continuation(s,i)
    n=n+1
  end
  if n==0 then return i end
end
local columns, clusters = u.columns, u.clusters
u.columns, u.clusters = nil, nil
local function byteRange(s,i,j)
  i,j=relative(i or 1,#s+1),relative(j or -1,#s+1)
  assert(i>=1 and i<=#s+1 and j<=#s,"bad argument: byte range out of bounds")
  if j<i then return "",i end
  -- Include the entire final scalar even when j is its first byte.
  while continuation(s,j+1) do j=j+1 end
  return s:sub(i,j),i
end
function u.grapheme_indices(s,i,j)
  return clusters(byteRange(s,i,j))
end
function u.width(s,i,j,ambiguous,fallback)
  if type(s)=="number" then
    return columns(u.char(s),i or 1,j or 0)
  end
  assert(type(s)=="string","number/string expected, got "..type(s))
  -- Preserve the old two-argument boolean wide-mode shortcut.
  if type(i)=="boolean" then ambiguous,i=i and 2 or 1,nil end
  return columns(byteRange(s,i,j),ambiguous or 1,fallback or 0)
end
function u.widthindex(s,column,i,j,ambiguous,fallback)
  assert(type(column)=="number","column expected")
  return columns(byteRange(s,i,j),ambiguous or 1,fallback or 0,column)
end
function u.widthlimit(s,limit,i,j,ambiguous,fallback)
  assert(type(limit)=="number","limit expected")
  local text,start=byteRange(s,i,j)
  local pos,left=columns(text,ambiguous or 1,fallback or 0,nil,limit)
  return start+pos-1,left
end
function u.offset(s,n,i)
  i = relative(i or (n<0 and #s+1 or 1),#s+1)
  assert(i>=1 and i<=#s+1,"position out of range")
  if n==0 then
    while i>1 and continuation(s,i) do i=i-1 end
  else
    assert(not continuation(s,i),"initial position is a continuation byte")
    i = walk(s,i,n>0 and n-1 or n)
  end
  if not i then return nil end
  local j=i
  while continuation(s,j+1) do j=j+1 end
  return i,j
end
-- Lax reads accept non-scalar values, including historic 5- and 6-byte
-- encodings. Still reject invalid starts, truncation and overlong forms.
local minima={0,128,2048,65536,2097152,67108864}
local function decode(s,i,lax)
  local c=s:byte(i)
  if c<128 then return c,1 end
  assert(c>=194 and c<254,"invalid UTF-8 code")
  local n=c<224 and 2 or c<240 and 3 or c<248 and 4 or c<252 and 5 or 6
  c=c%2^(7-n)
  for j=i+1,i+n-1 do
    local b=s:byte(j)
    assert(b and b>=128 and b<192,"invalid UTF-8 code")
    c=c*64+b-128
  end
  assert(c>=minima[n],"invalid UTF-8 code")
  assert(lax or (c<=0x10ffff and (c<0xd800 or c>0xdfff)),"invalid UTF-8 code")
  return c,n
end
local function point(s,i,lax)
  return (decode(s,i,lax))
end
function u.codepoint(s,i,j,lax)
  i=relative(i or 1,#s+1)
  j=relative(j or i,#s+1)
  assert(i>=1 and j<=#s,"out of bounds")
  local out={}
  while i<=j do
    local cp,size=decode(s,i,lax)
    out[#out+1]=cp
    i=i+size
  end
  return unpack(out)
end
function u.charpos(s,i,n)
  if n==nil then
    i=i or 0
    n=i>0 and i-1 or i
    i=i<0 and #s+1 or 1
  else
    i=math.max(1,relative(i or 1,#s+1))
  end
  if i>#s+1 then return end
  i=n==0 and u.offset(s,0,i) or walk(s,i,n)
  if i and i<=#s then return i,point(s,i) end
end
function u.next(s,i,n)
  return u.charpos(s,i,n or (i and 1 or 0))
end
function u.insert(s,i,text)
  if type(i)~="number" then text,i=i,0 end
  local pos=i==0 and #s+1 or u.offset(s,i)
  assert(pos,"invalid index")
  return s:sub(1,pos-1)..text..s:sub(pos)
end
function u.remove(s,i,j)
  local at=indexes(s)
  i=math.max(relative(i or -1,#at),1)
  j=math.min(relative(j or -1,#at),#at-1)
  if i>j then return s end
  return s:sub(1,at[i]-1)..s:sub(at[j+1])
end
function u.normalize_nfc(s)
  local normalized=u.nfc(s)
  return normalized,normalized==s
end
function u.sub(s,i,j)
  local at = indexes(s)
  i,j = math.max(relative(i,#at),1),math.min(relative(j or -1,#at),#at-1)
  if i > j then return "" end
  return s:sub(at[i],at[j+1]-1)
end
function u.byte(s,i,j)
  local at,out = indexes(s),{}
  i,j = math.max(relative(i or 1,#at),1), math.min(relative(j or i or 1,#at),#at-1)
  for k=i,j do out[#out+1] = scalar(s:sub(at[k],at[k+1]-1)) end
  return unpack(out)
end
function u.codes(s,lax)
  -- Return the generic-for state and control variable. Retain support for
  -- scripts calling just the first return value as a zero-argument iterator.
  local cursor = 0
  return function(state,previous)
    previous=previous or cursor
    state=state or s
    cursor=previous<=0 and 1 or walk(state,previous,1)
    if cursor and cursor<=#state then return cursor,point(state,cursor,lax) end
    cursor=#state+1
  end,s,0
end

-- Translate one Lua character class at a time. Keep the set intact for %f.
local classes = {a="L", c="Cc", d="Nd", l="Ll", p="P", u="Lu", w="Xan", s="Xps"}
local function escaped(c, inside)
  local class = classes[c:lower()]
  if class then return (c:lower()==c and "\\p{" or "\\P{")..class.."}" end
  if c=="x" or c=="X" then
    -- Inside a union, expand %X to the gaps around 0-9, A-F and a-f.
    -- This keeps the set one character wide for frontier lookbehind.
    if inside and c=="X" then return "\\x00-\\x2f\\x3a-\\x40\\x47-\\x60\\x67-\\x{10ffff}" end
    return inside and "0-9A-Fa-f" or (c=="x" and "[0-9A-Fa-f]" or "[^0-9A-Fa-f]")
  end
  if c=="z" then return "\\x00" end
  if c=="Z" then return inside and "\\x01-\\x{10ffff}" or "[^\\x00]" end
  return c:match("%p") and "\\"..c or c
end

-- Recursive subpatterns used by %b are defined after all user captures.
-- Drop their spans before rex sees them. Empty Lua captures return a
-- one-based character position instead of the empty string.
local function withCaptures(source, hidden, positions)
  local r = rex.new(source)
  local bind = r.bind
  r.bind = function(s)
    local search = bind(s)
    local at = next(positions) and indexes(s)
    return function(init)
      local spans = search(init)
      if not spans then return end
      for i=#spans,#spans-2*hidden+1,-1 do spans[i] = nil end
      if at then
        spans.positions = {}
        for index in pairs(positions) do
          local byte = spans[2*index+1]
          if byte then
            local lo,hi = 1,#at
            while lo<hi do
              local mid = math.floor((lo+hi)/2)
              if at[mid]<byte then lo=mid+1 else hi=mid end
            end
            spans.positions[index] = lo
          end
        end
      end
      return spans
    end
  end
  return r
end

local function pattern(p,plain)
  local out, defs, positions = {"(?s)"}, {}, {}
  local i, captures = 1,0
  local function take()
    assert(i<=#p,"incomplete UTF-8 pattern")
    local c = p:match("^"..charpattern,i)
    assert(c,"invalid UTF-8 pattern")
    i = i+#c
    return c
  end
  local function set()
    local parts = {"["}
    if p:sub(i,i)=="^" then parts[2]="^"; i=i+1 end
    local c = take()
    repeat
      if c=="%" then c=escaped(take(),true)
      elseif c=="\\" or c=="[" or c=="]" then c="\\"..c end
      parts[#parts+1] = c
      c = take()
    until c=="]"
    return table.concat(parts).."]"
  end
  local function delimiter()
    return ("\\x{%x}"):format(scalar(take()))
  end
  while i<=#p do
    local c = take()
    local piece = c
    if plain then
      if c:match("%p") then piece = "\\"..c end
    elseif c=="%" then
      c = take()
      if c=="f" then
        assert(take()=="[","missing set after %f")
        local group = set()
        -- Both virtual neighbours of the string are NUL characters.
        local nul = rex.match("\0",group) ~= nil
        piece = "(?<!"..group..")"..(nul and "(?!\\A)" or "")
          .."(?="..group..(nul and "|\\z" or "")..")"
      elseif c=="b" then
        local a,b = delimiter(),delimiter()
        if a==b then
          piece = a.."[^"..a.."]*+"..b
        else
          local name = "bal"..(#defs+1)
          piece = "(?&"..name..")"
          defs[#defs+1] = "(?<"..name..">"..a.."(?:[^"..a..b.."]++|"..piece..")*+"..b..")"
        end
      elseif c:match("%d") then
        local n = tonumber(c)
        assert(n>0 and n<=captures,"invalid capture index")
        piece = positions[n] and "(?!)" or "\\g{"..c.."}"
      else piece = escaped(c,false) end
    elseif c=="[" then piece = set()
    elseif c=="(" then
      captures = captures+1
      if p:sub(i,i)==")" then positions[captures] = true end
    elseif c=="\\" or c=="|" or c=="{" or c=="}" then piece = "\\"..c
    elseif c=="-" then piece = "*?"
    elseif c=="$" then piece = i>#p and "\\z" or "\\$"
    elseif c=="^" and i>2 then piece = "\\^"
    end
    out[#out+1] = piece
  end
  if #defs>0 then out[#out+1] = "(?(DEFINE)"..table.concat(defs)..")" end
  local source = table.concat(out)
  if #defs>0 or next(positions) then return withCaptures(source,#defs,positions) end
  return source
end
-- Search with Lua patterns. Positions are characters here, but bytes in rex.
function u.find(s,p,i,plain)
  local at = indexes(s)
  i = math.max(1,relative(i or 1,#at))
  if not at[i] then return nil end
  local result = {rex.find(s,pattern(p,plain),at[i])}
  if not result[1] then return nil end
  local a,b = result[1],result[2]
  return u.len(s:sub(1,a-1))+1,u.len(s:sub(1,b)),unpack(result,3)
end
function u.match(s,p,i)
  local at = indexes(s)
  local pos = at[math.max(1,relative(i or 1,#at))]
  if pos then return rex.match(s,pattern(p),pos) end
end
function u.gmatch(s,p) return rex.gmatch(s,pattern(p)) end
function u.gsub(s,p,repl,n)
  local text,total = rex.gsub(s,pattern(p),repl,n)
  return text,total
end
utf8 = u
if package and package.loaded then
  package.loaded.utf8 = u
  package.loaded["lua-utf8"] = u
end
