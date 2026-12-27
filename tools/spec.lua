-- Minimal Busted subset used by Mudlet at e78d575. Keep reporting independent
-- of globals the tests replace (including print, io and assert).
local check, exit, format, pcall = assert, os.exit, string.format, pcall
local log = check(io.open("cases.tsv", "w"))
local function report(status, name, detail)
  local function clean(s) return (tostring(s or ""):gsub("[%c]+", " ")) end
  log:write(status, "\t", clean(name), "\t", clean(detail), "\n")
  log:flush()
end
local matchers = {}
match = {
  has_match=function(p) return setmetatable({test=function(x)
    return type(x) == "string" and x:match(p)
  end}, matchers) end,
  is_ref=function(ref) return setmetatable({test=function(x)
    return rawequal(x,ref)
  end}, matchers) end,
}
local function same(a, b, seen)
  if getmetatable(b) == matchers then return b.test(a) end
  if a == b then return true end
  if type(a) ~= "table" or type(b) ~= "table" then return false end
  seen = seen or {}
  if seen[a] then return seen[a] == b end
  seen[a] = b
  for k,v in pairs(a) do if not same(v,b[k],seen) then return false end end
  for k in pairs(b) do if a[k] == nil then return false end end
  seen[a] = nil
  return true
end

local function pack(...) return {n=select("#", ...), ...} end
local function watch(t, key, fn)
  local old = t[key]
  local s = {calls={}}
  function s:revert() t[key] = old end
  function s:clear() self.calls = {} end
  function s.returns(...)
    local values = pack(...)
    fn = function() return unpack(values, 1, values.n) end
    return s
  end
  t[key] = setmetatable(s, {__call=function(self,...)
    self.calls[#self.calls+1] = {vals=pack(...)}
    return fn(...)
  end})
  return s
end
spy = {on=function(t,k) return watch(t,k,t[k]) end,
       new=function(fn) return watch({},1,fn or function() end) end}
function stub(t,k,...)
  if type((...)) == "function" then return watch(t,k,(...)) end
  return watch(t,k,function() end).returns(...)
end
-- Verify both forms before loading a spec, including nil return slots.
do
  local target = {}
  local constant = stub(target, "call", 42, nil, false)
  check(same(pack(target.call("ignored")), pack(42, nil, false)))
  constant:revert()
  local replacement = stub(target, "call", function(x) return x + 1 end)
  check(target.call(41) == 42)
  replacement:revert()
  check(target.call == nil)
end
local function calls(s)
  local function matcher(neg)
    return {
      called=function(n)
        local count = #s.calls
        check(((n == nil and count > 0) or count == n) ~= neg, "calls: "..count)
      end,
      called_with=function(...)
        for _,v in ipairs(s.calls) do
          if same(v.vals,pack(...)) then return check(not neg, "unexpected call") end
        end
        check(neg, "missing call")
      end,
    }
  end
  local yes, no = matcher(false), matcher(true)
  return {was=yes, was_not=no, was_called=yes.called, was_called_with=yes.called_with,
          was_not_called=no.called, was_not_called_with=no.called_with}
end
local predicates = {
  same=same, equal=function(a,b) return a == b end,
  truthy=function(x) return x end, falsy=function(x) return not x end,
  is_true=function(x) return x == true end, is_false=function(x) return x == false end,
  matches=function(p,s) return s:match(p) end,
  has_error=function(fn,want)
    local ok, err = pcall(fn)
    if ok then return false end
    if want == nil or err == want then return true end
    -- Lua 5.1 error(message, level) prefixes a source and a line number.
    -- Compare the complete message after removing that one location.
    if type(err) ~= "string" or type(want) ~= "string" then return false end
    local message = err:match("^[^\n]-%.lua:%d+: (.*)$")
    return message ~= nil and message == want
  end,
  error_matches=function(fn,pattern,start,plain)
    local ok, err = pcall(fn)
    return not ok and string.find(tostring(err), pattern, start, plain)
  end,
}
for _,k in ipairs({"nil","function","boolean","string","table","number"}) do
  predicates["is_"..k] = function(x) return type(x) == k end
end
predicates.is_truthy, predicates.is_falsy = predicates.truthy, predicates.falsy
predicates.equals, predicates.is_equal = predicates.equal, predicates.equal
local yes, no = {}, {}
for k,fn in pairs(predicates) do
  local function test(negative)
    return function(a,b,c,d)
      local matched
      if k == "error_matches" then matched = fn(a,b,c,d) else matched = fn(a,b) end
      if (not not matched) == negative then
        error(format("%s%s (%s, %s) %s",negative and "not " or "",k,
          tostring(a),tostring(b),tostring(c or "")),2)
      end
      return a
    end
  end
  yes[k], no[k] = test(false), test(true)
end
yes.is_not_true, yes.is_not_nil, yes.not_equals = no.is_true, no.is_nil, no.equal
yes.are, yes.is, yes.Not, yes.are_not, yes.is_not = yes, yes, no, no, no
yes.has_no, yes.spy, yes.stub = {errors=no.has_error}, calls, calls
assert = setmetatable(yes, {__call=function(_,...) return check(...) end})

local root = {name="", children={}}
local suite, finalizers = root
local function append(item) table.insert(suite.children,item) end
function it(name,fn) append({name=name,fn=fn}) end
function describe(name,fn)
  local parent = suite
  local node = {name=name,children={}}
  append(node)
  suite = node
  local ok, err = pcall(fn)
  suite = parent
  if not ok then node.err = err or "error without message" end
end
context = describe
for _,hook in ipairs({"setup","teardown","before_each","after_each"}) do
  _G[hook] = function(fn)
    suite[hook] = suite[hook] or {}
    table.insert(suite[hook], fn)
  end
end
function finally(fn) table.insert(finalizers,fn) end
-- Lua can throw arbitrary tables. A field named "pending" is not a skip.
local pending_key = {}
local function pending_reason(err)
  return type(err) == "table" and rawget(err, pending_key)
end
function pending(reason)
  reason = reason or "pending"
  if finalizers then error({[pending_key]=reason},0) end
  append({name=reason,skip=reason})
end
local function invoke(hooks,err)
  for _,fn in ipairs(hooks or {}) do
    local ok, why = pcall(fn)
    if not ok and (not err or pending_reason(err)) then err = why or "error without message" end
  end
  return err
end
local stack = {}
local function run(node,path,blocked)
  path = path == "" and node.name or path.." / "..node.name
  if node.children then
    stack[#stack+1] = node
    if not blocked then blocked = invoke(node.setup) end
    if node.err then report("fail",path.." (registration)",node.err) end
    for _,child in ipairs(node.children) do run(child,path,blocked) end
    local err = invoke(node.teardown)
    if err then report("fail",path.." (teardown)",err) end
    stack[#stack] = nil
    return
  end
  if node.skip then return report("skip",path,node.skip) end
  finalizers = {}
  local err = blocked
  for _,s in ipairs(stack) do err = err or invoke(s.before_each) end
  if not err then err = invoke({check(node.fn)}) end
  err = invoke(finalizers,err)
  finalizers = nil
  for i=#stack,1,-1 do err = invoke(stack[i].after_each,err) end
  local reason = pending_reason(err)
  if reason then report("skip",path,reason)
  else report(err and "fail" or "pass",path,err) end
end
-- Fresh self-test profiles run mudlet-base-ui.xml:3976 before the suite.
-- Supply its one-time seed for the protocol tests in this isolated profile.
if os.getenv("SPEC"):match("Telnet_spec%.lua$") then
  setConfig("enableMSDP", true)
end
local ok, err = pcall(dofile,os.getenv("SPEC"))
if not ok then root.err = err or "error without message" end
run(root,"")
log:close()
exit(0)
