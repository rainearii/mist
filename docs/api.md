# Script functions

M\*st runs Mudlet's script functions, so the
[Mudlet manual](https://wiki.mudlet.org/w/Manual:Lua_Functions) is the main reference.
This page lists what only M\*st has and where our guides describe the rest.

M\*st has 644 of the 645 functions built into Mudlet `e78d575`, plus Mudlet's own Lua
library. The missing one, `errorc`, is hidden from scripts, as
[Porting notes](../PORTING.md) explain. A function that exists can still behave
differently, see [differences for scripts](script-conversion.md).

## Only in M\*st

| Function | What it does |
| --- | --- |
| `setRoomLook`, `getRoomLook`, `resetRoomLook` | [Shape, color and size](views.md#looks-for-the-3d-view) of a room in the 3D map |
| `setEnvLook`, `getEnvLook`, `resetEnvLook` | The same for every room of an environment |
| `setAreaLook`, `getAreaLook`, `resetAreaLook` | Background, light and fog of an area in the 3D map |
| `setRoomModel`, `setEnvModel` | [Draw rooms as a model](views.md#models-for-the-3d-view) from a package |
| `setEnvShader`, `clearEnvShader` | [Paint rooms with a shader](views.md#shaders-for-the-3d-view) from a package |
| `addMapMarker`, `moveMapMarker`, `removeMapMarker` | [Markers](views.md#script-markers-and-paths) on the map |
| `addMapPath`, `removeMapPath` | [A line through rooms](views.md#script-markers-and-paths) on the map |
| `escapeHtml(text)` | [Shows text from the game safely](html.md#text-from-the-game) in a label |
| `getConnectionTransport()` | [How the game is connected](#connection) |
| `mistChatAdd(line)` | [Adds a line to the chat panel](chat-panel.md#for-scripts) |
| `mistVisionColors()` | [Colors for players who mix some up](color-vision.md#for-packages) |
| `mistInsertText(text)` | [Puts text in the command line](automation-editor.md) from a key script |
| `mistOpenText(title, text, save)`, `mistTextSaved(title, saved, words)` | [Opens a text for the player to edit](files.md#for-scripts) in the Files window |
| `utf8.nfc(text)` | [Joins letters and accents](#text) |

A package that should also run in Mudlet can check first:

```lua
if addMapMarker then
  addMapMarker("shop", 12, {label = "Shop"})
end
```

### Debugging

As in Mudlet, `debug.getinfo` tells a script where a function or a call comes from, and `debug.traceback`
lists the calls that led to a line:

```lua
local function greet() end
local about = debug.getinfo(greet, "S")
echo(about.short_src .. ", line " .. about.linedefined .. "\n")
echo("Now at line " .. debug.getinfo(1, "l").currentline .. "\n")
```

`getinfo` takes a function or a call level. For a call level it leaves out the function itself. The rest of
Lua's `debug` library, such as `debug.sethook` and `debug.getlocal`, is not there.

### Connection

`getConnectionTransport()` returns three values: the kind of connection, whether it is
encrypted, and the SSH channel.

```lua
local kind, encrypted, channel = getConnectionTransport()
if kind ~= "none" and not encrypted then
  echo("This connection is not encrypted.\n")
end
```

| Connection | Kind | Encrypted | Channel |
| --- | --- | --- | --- |
| None | `none` | false | empty |
| Telnet | `telnet` | false | empty |
| TLS | `tls` | true | empty |
| SSH | `ssh` | true | `shell` or `subsystem` |

### Text

An accented letter can be one character or a letter followed by an accent. The two look
the same but do not compare as equal. `utf8.nfc(text)` returns the joined form.

```lua
local typed = "e\204\129"
assert(typed ~= "\195\169")
assert(utf8.nfc(typed) == "\195\169")
```

`utf8.isnfc(text)` says whether text is already joined, and `utf8.normalize_nfc(text)`
returns the joined text and whether it was joined before.

## Guides by subject

| Subject | Guide |
| --- | --- |
| Triggers, aliases, timers, keys | [Editor](automation-editor.md), [triggers with several conditions](complex.md), [shortcuts](keys.md) |
| Scripts, events, saved variables | [Named scripts and events](scripts.md), [variables window](variables.md) |
| Text, colors, links | [Formatting](format.md), [right-click menu entries](mouse.md), [scrolling](scroll.md) |
| Labels, windows, buttons | [Text in labels](html.md), [windows](user-windows.md), [layout](layout.md), [buttons](buttons.md), [toolbars](toolbar.md), [command lines](editors.md) |
| Pictures | [SVG](svg.md), [animations](movies.md) |
| Map | [Map tools](map-tools.md), [views](views.md), [map in a window](embedded-map.md), [information line](mapinfo.md), [export](export.md) |
| Files, web requests, programs | [Files and requests](script-io.md), [database](database.md) |
| Game protocols | [Telnet, GMCP, MSDP and others](telnet.md), [encodings](encodings.md) |
| Sound and speech | [Media](media.md), [speech](speech.md) |
| Patterns | [Regular expressions](rex.md), [spelling](spelling.md) |
| Chat and status | [IRC](irc.md), [MudMaster chat](mmcp.md), [Discord](discord.md) |
| Packages | [Packages](packages.md), [modules](modules.md), [installing during play](runtime-packages.md) |
| Settings and information | [Preferences](preferences.md), [version and memory](diagnostics.md) |
| Testing | [Test mode](test-mode.md), [replay](replay.md) |
