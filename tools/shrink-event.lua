-- Startup regression for a listener that itself fills its console.
local name, calls = "shrink-spec", 0
assert(createMiniConsole(name, 0, 0, 300, 100))
setConsoleBufferSize(name, 100, 10)
local invalid = false
local id = registerAnonymousEventHandler("sysBufferShrinkEvent", function(_, window, removed)
  if window == name then
    calls = calls + 1
    if removed <= 0 then invalid = true end
    if calls == 1 or calls >= 3 then echo(name, string.rep("nested\n", 110)) end
  end
end)
echo(name, string.rep("row\n", 110))
assert(not invalid and calls == 2, "shrink callbacks: " .. calls)
echo(name, string.rep("again\n", 110))
assert(not invalid and calls == 10, "unbounded listener: " .. calls)
killAnonymousEventHandler(id)
os.exit(0)
