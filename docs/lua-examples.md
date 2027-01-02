# Lua startup scripts and examples

A startup script can register aliases, triggers and events before connecting.
See [profile events and saved variables](scripts.md#profile-events-and-saved-variables)
to keep selected Lua globals across sessions.
In the launcher, enter its path under **Options → Scripts → Lua startup script**.
Choose **Review script…**, then **Trust this version**. Do this again whenever the
file changes. In a [terminal](terminal.md), pass `--script PATH`.

For example, save this as `demo.lua` to add a shortcut and show hit points
on games that send GMCP Char.Vitals.

```lua
tempAlias("^l$", function() send("look", false) end)
registerAnonymousEventHandler("gmcp.Char.Vitals", function()
  local hp = gmcp.Char.Vitals.hp
  if hp then echo("HP " .. tostring(hp) .. "\n") end
end)
```

Scripts can add [map information overlays](mapinfo.md), customize
[fonts and console formatting](format.md) and use [local speech
voices](speech.md) where supported.

For more advanced automation, combine [multiline triggers](complex.md)
with [HTTP requests and file watches](script-io.md). Use
[profile snapshots](preferences.md#portable-profile-snapshots) to
restore configuration and permanent automation. You can also
[audit a map and export PNG floor plans](export.md).

The graphical console lets you [review web links and share clipboard text](sharing.md).
Trusted scripts can use [IRC](irc.md) with `--irc`,
[Discord status](discord.md) unless you limit it in Preferences,
and [child processes](script-io.md#child-processes) with `--allow-spawn`.
IRC and child processes are off by default.

Scripts can [add right-click actions to console selections](mouse.md)
and [inspect version and memory usage](diagnostics.md).
Scripts [cannot read hidden spoilers](console-privacy.md) in the console.
Scripts can [adapt layouts to touch and narrow windows](layout.md),
[check spelling](spelling.md) and [show notifications](preferences.md). Desktop profiles can
[exchange events](preferences.md#events-between-desktop-profiles).
Scripts can also [style the game view](app-style.md).

Packages can [animate GIF labels](movies.md), [extract local ZIP files](script-io.md),
play [local sound, music and video](media.md), create
[legacy button toolbars](buttons.md) and add [clickable label
links](html.md) to send or prefill commands.

Use [named scripts](scripts.md) to save Lua definitions and inspect
automation groups. Add [toolbar and menu commands](toolbar.md) or
[customize SVG labels and cursors](svg.md) in the graphical console.
To test a trigger or GMCP handler before connecting, see
[simulating input](telnet.md#testing-with-simulated-input).

For a game that offers MSDP, opt in before connecting. This example
requests reports for the `HEALTH` variable. Variable names depend on
the game.

```lua
setConfig("enableMSDP", true)
registerAnonymousEventHandler("sysProtocolEnabled", function(_, protocol)
  if protocol == "MSDP" then sendMSDP("REPORT", "HEALTH") end
end)
registerAnonymousEventHandler("msdp.HEALTH", function()
  echo("HP " .. msdp.HEALTH .. "\n")
end)
```

For ATCP games, call `setConfig("enableGMCP", false)` in the startup
script. An incoming `Room.Num` message updates `atcp.RoomNum`, raises
`RoomNum` with the value, then sets the map position for a positive room ID.
M\*st ignores ATCP messages named like its own events, such as `sysLoadEvent`.

In the browser and desktop console, scripts can add clickable text and
popup menus. Use Tab to focus a link, Enter to open its menu, arrow keys
to choose an action and Escape to close it. Links are inactive during
password entry.

```lua
echoLink("Look", function() send("look", false) end, "Look around")
echo("  ")
echoPopup("Travel",
  {function() send("north", false) end, function() send("south", false) end},
  {"Choose a direction", "North", "South"})
echo("\n")
```

To react to red text in incoming game lines, add this trigger. The first
argument selects ANSI red and the second accepts any background.

```lua
tempAnsiColorTrigger(1, -1, function()
  echo("Red text " .. table.concat(matches, " / ") .. "\n")
end)
```

To highlight a captured word and start a repeating timer, add these
definitions to the startup script. Disable the reminder with
`disableTimer("Reminder")`.

In the terminal, named definitions last for the session unless you pass
`--automation`. The desktop and browser client also save them once you have saved
rules for this profile in the [Script editor](automation-editor.md). A startup script
runs every time, so check first or each start adds a duplicate, for example with
`if exists("Loot", "trigger") == 0 then`.

```lua
permRegexTrigger("Loot", "", {"^You find (.+)[.]$"}, [[
  if selectCaptureGroup(2) == 1 then
    setFgColor(255, 200, 100)
    deselect()
  end
]])
permTimer("Reminder", "", 300, [[echo("Five minutes elapsed.\n")]])
enableTimer("Reminder")
```

## Keep named automation between sessions

In the desktop or browser client, open **Toolbox → Script editor**
or choose a category in the same menu. [Save and apply](automation-editor.md)
stores rules in the profile’s `mist-automation.json` by default.
Only open trusted profile directories. Enabled scripts run on connection.

Pass `--automation PATH` to load and save the Lua definitions created by
`permAlias`, `permTimer` and the permanent trigger functions. **Use a trusted,
private path.** The JSON contains Lua source that can run with your account's
permissions. Use a separate file for each game and character.

To save the loot trigger and reminder above, put just those definitions in
`setup.lua` and run the first command once. Use the second command on
subsequent launches.

    mist --terminal game.example 443 --tls --automation ./mariner.json --script setup.lua
    mist --terminal game.example 443 --tls --automation ./mariner.json

Definitions load before packages and the startup script. Running the same
setup again can create duplicates. Use `exists("Loot", "trigger") == 0` to
guard a definition that belongs in a recurring script. Temporary callbacks,
XML definitions and Lua globals stay out of the file. Supply any packages
or helper functions you still need on every launch.

Stopwatches can share the same automation file. This starts a running
watch once and includes time spent offline. A stopped watch keeps its
last reading.

```lua
if not getStopWatchTime("voyage") then
  local id = createStopWatch("voyage", true)
  setStopWatchPersistence(id, true)
end
echo("Elapsed seconds " .. getStopWatchTime("voyage") .. "\n")
```
