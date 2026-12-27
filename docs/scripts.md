# Named scripts and automation lookup

Use a trusted Lua startup file to create a script. Start the client with
`--automation PATH` to save its source, name, parent and enabled state
between runs. The desktop and browser client also save it without that option once
you have saved rules for the profile in the [Script editor](automation-editor.md). The file can execute Lua on startup. Use a file you control.

```lua
if exists("Travel", "script") == 0 then
  assert(permGroup("Travel", "script"))
  permScript("Directions", "Travel", [[
    function goHome() send("recall") end
  ]])
  enableScript("Travel")
  enableScript("Directions")
end
```

Like Mudlet, `permScript(name, parent, source)` runs the body immediately
and creates a disabled script. Use an empty parent for a top-level item.
An empty source creates a group. On startup the client restores definitions
and runs enabled bodies after loading packages, before the startup file.
Disabled scripts and scripts with disabled ancestors wait until enabled.
Switching a script off and back on does not rerun a body that already ran.

`getScript(name, position)` returns the source and numeric ID. A missing
script returns -1 and a message. Position defaults to 1 in creation order.
`setScript(name, source, position)` and `appendScript(name, source, position)`
run the resulting body and return the ID. A failed replacement keeps the old
source. Lua side effects before a runtime error can remain. The client does
not rerun the old source on failure.

`enableScript(name)` and `disableScript(name)` affect every match. They
gate XML event handlers. Globals and anonymous handlers created by the body
remain independent. The package loader exposes active XML scripts by name
and removes their XML handlers on uninstall. XML script folders are flattened.
Active folders with a script body run before their children. Empty folders
add no script and disabled folders suppress their descendants.
Changes to package scripts last until unload. Persistent scripts cannot be
created under a package script.

## Inspecting automation

Use item types `script`, `alias`, `trigger`, `timer`, `keybind` and `button`.

- `findItems(name, type, exact, caseSensitive)` returns matching IDs in
  creation order. Both flags default to true. Set both to false for a
  case-insensitive substring search.
- `ancestors(id, type)` lists parents from nearest to outermost. Each
  entry has `name`, `id`, `node` and `isActive`. The client infers
  group versus item from the definition and has no distinct package nodes.
- `isAncestorsActive(id, type)` checks only parents. Use
  `isActive(id, type, true)` to include the item itself.

## Delays and event tests

`wait(milliseconds)` blocks the session thread and returns no values.
It takes exactly one argument. Nonpositive durations return immediately.
Use `tempTimer(seconds, callback)` for delayed actions during play so the
session can continue processing commands, server data and timers.

When the client process has the `MUDLET_TEST_MODE` environment variable
set, Lua tests can use three additional helpers. Without it each helper
returns nil and a diagnostic.

```lua
tempTimer(0.01, function() raiseEvent("ready", "north", nil, 3) end)
local event, direction, gap, count = waitForEvent("ready", 500)
assert(event == "ready" and direction == "north" and gap == nil and count == 3)
```

- `waitForEvent(name[, timeoutMs])` runs due profile timers and returns
  the first matching event name and arguments after its handlers finish.
  The name is case-sensitive. The return values preserve nil positions and
  references to tables and functions. Timeout returns nil and a diagnostic.
  The default timeout is 3,000 ms.
- `pumpEvents([durationMs])` runs due profile timers for the given time
  and returns true. The default duration is 50 ms.
- `rearmLazyGlobals()` tries to reinstall the handlers for deferred
  captures. It returns a success flag and `"absent"` for the Lua write
  barrier. It leaves script-defined handlers in place.

The two timer helpers clamp durations to 0–30,000 ms. Zero runs one pass.
They allow up to 16 nested calls and skip timers whose callbacks are
already running. A callback can take longer than the requested timeout.
Network input, UI requests and asynchronous host work resume when Lua
returns to the host. Use these helpers for timer-driven events.

## Profile events and saved variables

A startup script can register handlers before the first connection. This example
counts profile starts across sessions. Use a writable profile directory you
trust. `loadVars()` reads `SavedVariables.lua` as Lua code through `table.load`.

```lua
registerAnonymousEventHandler("sysLoadEvent", function(_, fresh)
  if not fresh then return end
  loadVars()
  visits = (visits or 0) + 1
  remember("visits")
  printDebug(f"visit {visits}")
end)

registerAnonymousEventHandler("sysExitEvent", function()
  if visits then assert(saveVars()) end
end)
```

The second argument to `sysLoadEvent` is true on initial startup, including
offline playback, and when a rewind reconstructs the profile. A profile reset
passes false. Reconnecting keeps the existing Lua state without firing either
profile event. `sysExitEvent` runs at shutdown before the final checkpoint.
A forced termination can skip it. Reset and rewind discard the old Lua state
without an exit event, so call `saveVars()` explicitly before either if needed.

`remember` selects globals by name. The client only saves and restores them
when the script calls the corresponding helper. To keep a variable without a
script, tick **Save this variable** in [Toolbox → Variables](variables.md).
Those variables use the same file, and `saveVars()` writes them too.

String interpolation evaluates Lua expressions, so keep the template itself
under your control.

## Named captures

Use a named regex group when you want to edit one value in a line.
For example, this trigger expands a currency abbreviation and then
selects the amount for colouring, even though the first edit moved it.

```lua
if mudlet.supports.namedPatterns then
  tempRegexTrigger([[^(?<currency>gp) (?<amount>[0-9]+)$]], function()
    replaceWildcard("currency", "Gold")
    if selectCaptureGroup("amount") == 1 then
      setFgColor(255, 215, 0)
      deselect()
    end
  end)
end
```

For input `gp 42`, the displayed line becomes `Gold 42`. The original
captures remain available as `matches.currency` and `matches.amount`.
A group can be on a wrapped continuation row. If the group itself spans
rows, selection fails. Check for `1` before formatting or replacing text
because Lua considers both `0` and `-1` true.

For triggers with several conditions, pass a second argument to select a
capture from a specific row of `multimatches`. For example,
`selectCaptureGroup("shade", 1)` selects the named capture in the first
condition, and `selectCaptureGroup(2, 2)` selects the first subgroup in the
second condition. The row number counts conditions starting at 1, even
when several match the same line. Selection can fail if an earlier line
has been edited or removed from scrollback. Check the return value before
applying a style.
