# Room tools

See [Explore areas and rooms](atlas.md) for pan, zoom, floor navigation and route previews.

In the sidebar choose **Tools** or right-click a room on the map. Use the room list to switch targets. When a script adds a menu, expand it and choose an action. Actions can invoke Lua and send commands to the game.

The editor changes room name, symbol, environment, travel weight, route lock and X/Y/floor coordinates. Moving a room offsets its custom exit lines by the same amount. Edit exits separately under **Directional exits**. Changes affect the loaded map until you save a copy.

## Load a map and walk a route

In the launcher, enter the file under **Options → Map → Map file** and, if needed,
your **Room ID**. A new game shows the **Map** tab after you have opened it once. In a [terminal](terminal.md), use `--map PATH` to open a Mudlet binary map, a JSON map or an IRE-style
XML map before loading packages and scripts. The client leaves the
original file unchanged. Use `--room ID` to override the starting position.
XML maps need this option or a mapper script to set the location.

Replace the game address, map path and room number in this example.

    mist --terminal game.example 443 --tls --web --map town.json --room 1

Here `mist` means `./mist` on Linux and `.\mist.exe` on Windows. `--web` opens the
console with the map in your browser. In the sidebar, search
by room name or area, or enter a destination ID. Review the
highlighted path and directions before choosing **Start walk**. Clicking a
distant room on the map walks there at once, unless **Preferences → Mapper →
Show the route before walking** is on.
Clicking a room marked “Move” still sends one immediate command.

![A four-step route previewed on the map of a made-up game](walk.png)

The game mapper or a Lua script must update the current room after each
move. The client waits up to ten seconds per step. It stops if the location
is unexpected, the next exit closes, or the connection drops. Choose
**Stop walk** or type a command to cancel. A command already sent to
the game cannot be recalled.

## Inspect a terrain floor

Drag the [isometric terrain map](preferences.md#isometric-terrain-preview)
to pan. Click the canvas or focus it with Tab to use the arrow keys.
**Home** recenters without changing zoom. The mouse wheel zooms around
the pointer while the canvas has focus or the map is expanded.

A click on a stair still previews its landing. Dragging across a stair
leaves the preview closed. **Fit** returns to your room and resets zoom,
rotation and pan. These controls never send movement commands.

## Doors and one-way links in 3D

A white chevron points along a mapped one-way exit. Doors appear on the
side of the room they lead from. A split green bar means open, a solid
gold bar means closed and a red cross marks a locked door or route.
At small scales the symbols disappear to keep paths readable.

On terrain tiles, turn on **Names** and zoom in to see room names.
Long labels are shortened to fit. Hover a room to read its door states and one-way
destinations. Select stairs to check the direction and locks on both
sides of the landing. These previews never send a movement command.
Only links between rooms in the current scene are marked.

## Terrain lighting

Choose **Day**, **Dusk** or **Night** next to the floor selector. The
isometric map and stair previews share the lighting. Dusk and night add
lamps beside roads, lit windows, glints on water and fireflies in forests.
The player marker, stairs and exit lines keep their daytime colors.

Lighting starts at **Day**. The choice stays in this view while you pan,
zoom and change floors. It does not read or change the game clock, change
the saved map or reveal rooms the game has hidden.

### Follow game lighting and weather

In **Log → Inspect room data → Preview sources**, check **Use game
lighting and weather on 3D tiles** and choose **Save sources**. This
profile setting works independently of live terrain. When a matching
lighting value arrives, the lighting selector follows the game. Your
manual choice returns when that reading disappears. Rain, snow and fog
are static overlays on the isometric map. Clear skies remove the overlay.

For example, a GMCP packet might contain
`Room.Info {"num":14,"timeOfDay":"evening","weather":"rain"}`.
The mapper uses dusk lighting and rain if the player is in room 14.
The same rules apply to MSDP room fields such as `ROOM_VNUM`,
`ROOM_LIGHTING` and `ROOM_WEATHER`. Choose exact sources if readings
conflict. Each reading needs a room ID in the same packet. The client
doesn't infer conditions from descriptions, numeric codes or your clock.

## Room population

In **Log → Inspect room data → Preview sources**, enable **Show player
and NPC counts in 3D** and save. The 3D heading reports the current room.
The terrain view also shows counts on the player’s floor. Zero means the
game reported zero. Missing or ambiguous counts are omitted.

For example, `Room.Info {"num":14,"players":2,"npcs":0}` shows two players
and zero NPCs while the map places you in room 14. GMCP and MSDP room
fields can supply a count or a list. The inspector counts list entries
without keeping character names. The game decides whether it includes
your character. No extra requests are sent to the game.

At tile widths of 100 pixels or more, cyan figures represent players
and amber figures represent NPCs. The view draws up to four of each.
Use the totals for larger groups. The figures have no individual identities.

Choose **Population** in the terrain toolbar to see live totals for your
current room, even when viewing a different floor. Each count shows
the protocol and field it came from, such as `GMCP · Room.Info.players`.
An unavailable value
means the client has no confirmed count. Check the source settings and
room ID in the inspector. You can hide player or NPC figures independently
for this session. Totals stay visible. The panel closes when you move
to another room.

## Perspective camera and floors

In the 3D preview, use the camera buttons or focus the canvas and press
**Left/Right** to rotate, **Up/Down** to tilt, and **+** or **−** to zoom.
**Home** or **Reset** restores the script camera and keeps your floor filters.
Grid areas stay overhead and allow zoom only.

Zoom magnifies the rooms already loaded for the preview. These controls
send no movement commands and leave Lua settings unchanged. Changing
areas or receiving a new script camera resets the local adjustments.

In the 3D preview, **Show floors** appears when the scene spans multiple
levels. Uncheck **Above** to hide all floors higher than your room, or
**Below** to hide all lower floors. Clear both to isolate your floor.
The heading reports the visible and total floor counts. These choices
follow you as you move and last for the session. They leave the terrain
view and script camera settings unchanged.

## Terrain layers

Choose **Above** for solid blue outlines one floor up or **Below** for
dashed gold outlines one floor down. Both work together. Only rooms on the
selected floor respond to clicks. Use the floor picker to change floors.
**Cutaway** replaces building roofs with a stylized interior. These
controls change the view without editing the map or moving your character.

## Live terrain

Open **Log → Inspect room data → Preview sources**. Choose **Room ID**
and **Terrain** from the same feed if several sources are available. Check
**Use live terrain in 3D** and choose **Save sources**.

In the **3D map**, look for **Live terrain** next to the floor count.
The current room’s marker uses that terrain in perspective view. In the
[isometric preview](preferences.md#isometric-terrain-preview), the current
tile uses the live material and the label shows **(live)**. Only the
player room changes, even if several rooms share its environment ID.

A saved environment kit takes priority. If a reading is missing,
unrecognized or belongs to another room, the map keeps its normal
rendering. To turn off live terrain, clear the checkbox and save again.
This setting leaves the saved map, navigation and package maps untouched.

## Tsunami automatic mapping

Connect to the Tsunami preset using TLS on port 8023 or
SSH on port 22 or 2222. Both tsunami.thebigwave.net and thebigwave.net
are recognized. Choose **Map** to see your position. On a fresh profile
the client requests your explored rooms once the game sends a live
`gmcp.room` packet. No package or separate UI is required.

If you see vitals and an empty map, type `gmcp enable room` after login
and then `look`. Type `gmcp map` to check the server's scope and sent
count. Once the server registers the map, `gmcp map update` can request a
full refresh. The game limits full refreshes.

The client sends a random map ID and layout version with `Map.Sync`.
It keeps that ID in your profile's local map and saves changes after
a complete sync. It imports coordinates, compass exits, floor connections
and selected terrain types. It ignores server-supplied command exits.
Changing from account to character scope hides missing synced rooms.
Older snapshots can still contain those rooms.

The mapper tracks each exit it adds.
When the server corrects a destination, the mapper updates the exit if it
still matches the last sync. If the destination is missing, the mapper
remembers the pending link across restarts. Omitting a direction from an
update leaves it alone. The mapper preserves exits and stubs without
tracking data, protected exits and directions you change
or clear in Room tools.

The built-in mapper leaves existing third-party maps, explicitly loaded
maps, replays and profiles with a recognized mapper package alone. It also
stops while a script has set `mudlet.mapper_script = true`, as Mudlet's own
mapping scripts do. It doesn't enable server modules or change your account's map scope.
Plain Telnet does not start automatic sync.

### Using your own map instead

A script or package that draws its own map can turn Mist's off:

```lua
setConfig("mistBuiltInMap", false)
```

This works for every game. Mist's map, **Show map** and the **Map** button
disappear, and the Tsunami mapper stops adding rooms. The sidebar goes too,
so vitals and the movement buttons are hidden with it. The map data and the
mapping functions still work, as do maps the script places itself with
`createMapper`, Geyser or `createMapView`.

The setting lasts until the game is closed, so removing the package can
never leave a player without a map. Set it each time the package loads, and
turn the map back on when the package is removed:

```lua
registerAnonymousEventHandler("sysUninstall", function(_, name)
  if name == "MyMap" then setConfig("mistBuiltInMap", true) end
end)
```

### Using a standalone package

The built-in mapper needs no package. To use the standalone
[TsunamiMapper package](https://thebigwave.net/mudlet/TsunamiMapper.mpackage)
instead, install it through **Toolbox → Package Manager → Install from file**. Review it and
install only if you trust its Lua code. After login, type `tmap setup`
and `look`. Skip installation if your UI already manages Tsunami's map.

## Keeping the map between sessions

When the connection has no **Map file**, Mist saves a changed map to
`map/autosave.dat` in the profile about 10 seconds after the first change.
Maps that take long to write are saved less often. It also saves when you
disconnect or close the profile. If a save fails, Mist says so once in the
console and keeps trying every two minutes.

A fresh live session restores the map before loading packages. It takes the
autosave or the newest timestamped DAT created by Lua `saveMap()`,
whichever was written last. If that file is unreadable, it tries the
others. For example, TsunamiMapper uses the saved map ID to request missing
explored rooms from the server. Named exports, replay sessions and profile
resets do not trigger this restore. An explicit map file always takes
precedence, and Mist never saves over it on its own.

On Tsunami, use `gmcp map` to check the current scope and sent room count.
If the map needs refreshing, `gmcp map update` asks for a full resend.
The server limits full refreshes.
Short capped lines on the 2D map mark unexplored compass exits. Hover over
the room for the full list of unexplored directions.

## Delete selected rooms

Save a copy first if you may need to undo this change. Shift-click one or
more rooms on the local map, then open **Tools → Delete selected rooms**.
Review the names, IDs, outgoing exits and the number of other rooms that
will lose links. Ordinary incoming exits may become stubs according to the
map setting. Special exits into removed rooms disappear. Check the review
box and press **Delete** to apply the change in memory.

The selection must be visible on the current floor and cannot include the
player or a saved location for another profile. The client checks the
selection and affected rooms again before deletion. Reopen Tools after
map changes. The option is unavailable when Lua hides `deleteRoom`, during
hidden input, or when more than 256 other rooms or 256 KiB of review
data are involved.

## Undo a room edit

Open **Tools** and choose **Undo last …** to reverse the last room
creation, deletion, exit edit, [exit line edit](atlas.md#draw-an-exit-line),
group change or individual room edit. The
button appears only when the client has a checkpoint. Reopen Tools to
verify the result. Undo invalidates routes and selections. It does not
roll back Lua callbacks, restore view centers, modify a saved map file or
cover atlas labels.

The client checks the player location, menu revision, map generation,
exits and full room and area state again at the time of undo. A subsequent
script edit can invalidate the checkpoint even when the button is still
visible. There is one checkpoint in memory per session, with no redo.
The client skips checkpoints above 2,048 rooms, 256 areas or 4 MiB of
comparison data. Keep a map copy for long-term recovery.

## Save a map

Apply any pending room edits first. Then open **Tools → Save map copy**,
enter a name and choose **DAT** or **JSON**. **Save copy** writes the
complete map, including areas outside the current view. For example,
saving a DAT copy called Harbour creates `map/map-Harbour.dat` inside
the current profile. Use letters, digits, spaces, underscores or dashes
up to 100 UTF-8 bytes. Choose a new name for each copy.

To reopen the copy, select it under **Map file** in the connection
manager and save the profile. The original file and launch settings stay
unchanged until you do so. The desktop and browser use the same map
writers as Lua `saveMap` and `saveJsonMap`. See the
[map compatibility notes](../PORTING.md#map-files) before sharing files.
Server packages may manage or replace the map during startup.

## Copy a map to other games

Playing the same world with several characters? Open **Tools → Copy map to
other games**, tick the saved games and choose **Copy map**. Each one gets
the complete map and uses it the next time it opens. Its previous map stays
in its `map` folder, so nothing is overwritten.

Three kinds of game cannot take a copy:

- A game that is open in Mist now. Close it first, or
  its own map would replace the copy.
- A game with a **Map file** in its settings always starts with that file.
  Clear the setting to use the copy.
- A saved game you have never opened is not listed.

Mist cannot see games opened outside the desktop app, such as in a terminal.
Close those yourself before copying.

## Change several rooms together

Use **Select** or Shift-click to mark at least two rooms on the map.
Choose **Tools** and leave the target at **Selected rooms**. Verify the
room IDs before applying changes.

- Enter a whole number of cells to shift the group east or north. Use
  negative values for west or south. Each shift accepts −8 through 8.
  Rooms stay on this floor and custom exit lines move with their rooms.
- Set a positive travel weight or an environment number for every selected
  room. A blank field preserves each room’s original value. The route
  lock menu can include or exclude all selected rooms from routes.
- **Apply to selected rooms** submits these changes together. Reopen the tools to check the result.

A move can use a space another selected room will leave. An unselected
occupant, including a hidden one, blocks the entire change. After a shift
all selected rooms must remain within four cells of the player in each
axis. Moving the player's room moves the centre of that view too.
The host rejects the whole request if the selection, editable fields,
exit revision or custom line geometry changed before it applied the edit.
Very large selections with over 1 MiB of comparison data cannot be edited
together. Use smaller groups.

## Add a room

Choose the room to start from and expand **Add adjacent room**. Enter a name and choose a free position. The eight compass directions stay on the same floor and in the same area. Only positions within four cells of the player in each axis are offered. Hidden rooms also occupy their cells.

The default **No connection** leaves the room isolated. Choose **One way** to add an exit from the selected room, or **Both ways** to include a return exit. A connection can replace an unexplored stub. Occupied and protected exits stay intact.

**Add room only** assigns the lowest available positive room ID and closes the dialog. Other unsaved room edits are discarded. The player stays in place. Reopen the tools to inspect the new room. If the position or exit changed during editing, check the map before trying again.

## Repair layout

Shift-click two or more rooms on the local map. Open **Tools → Repair
layout** to see the proposed coordinates. The player’s room stays fixed
if selected. Otherwise the lowest selected room ID stays fixed. Each
two-way compass exit places its neighbour one cell away. One-way paths,
stairs and special exits do not determine placement.

**Apply layout only** moves the listed rooms together. It leaves routes,
room properties and exits intact. A disconnected selection, inconsistent
directions, occupied cells, moving a room with custom lines or leaving
the local view blocks the operation. Try selecting a smaller group.

Reopen Tools and choose **Undo last layout repair** before another edit.
This operation remembers only selected positions, so the ordinary
2,048-room snapshot limit does not apply. Changes to the selected rooms,
moving away or another room taking an old position can prevent undo.

## Directional exits

Choose a room, expand **Directional exits** and pick one of the twelve standard directions. The current destination appears beside each direction. Choose another room on the local map to connect it, **Unexplored stub** to mark an exit without a destination, or **None** to clear it. The destination list is limited to other visible rooms in the same area and floor within four cells of the player in each axis.

The preview shows the current and proposed destinations for each affected
direction. For protected exits it explains what prevents editing.

**Add return exit** also connects the opposite direction at the new destination if it is free or a stub. The client checks both ends before applying either change. Existing return paths are never removed automatically. To disconnect both ways, clear each direction separately.

**Apply exit only** closes the dialog and discards unsaved edits to the room fields. Reopen the tools to verify your change. The host ignores stale edits, including requests after another connection changed. Directions with locks, doors, custom weights, custom lines or matching special exit commands are protected. Use Lua to manage those exits.

## Script actions

A script can add a menu and an action with a named event.

```lua
addMapMenu("survey", nil, "Survey")
addMapEvent("nameRoom", "surveyRoom", "survey", "Show room names")
registerAnonymousEventHandler("surveyRoom", function(event, key, ...)
  for _, id in ipairs({...}) do
    if type(id) == "number" then
      echo(getRoomName(id) .. "\n")
    end
  end
end)
```

Choose **Select** to mark multiple rooms before opening **Tools**. Invoking an action for a room outside the selection replaces the selection with that room. Lua receives the event name, action key and selected room IDs in numeric order. When the target is **Map actions** with no rooms selected, Mudlet passes the event name, action key, key again, event name, parent, display text and any extra action arguments.

## Compatibility

- A mouse press on any view of the map, with any button, raises `sysMapWindowMousePressEvent` and then `sysMapWindowMousePressed`. Neither has arguments. This includes the room atlas in 2D and 3D. Presses are ignored while disconnected and during hidden input.
- Mist only: after those two events, a press on a room raises `mistMapRoomClick` with the room ID, the button (`left`, `middle` or `right`) and the view (`map` or `atlas`). A drag that starts on a room counts.
- Mist only: `mistMapRoomHover` gives the room ID under the pointer, or `nil` when it leaves, and the view. It is raised only when the room changes, at most about 8 times a second, so rooms crossed quickly may be skipped. It is ignored while disconnected and during hidden input.
- `addMapMenu`, `addMapEvent`, `removeMapMenu` and `removeMapEvent` manage session state. Removing a menu also removes its descendants. Missing parents and cyclic groups remain queryable but do not appear on screen.
- `getMapMenus(true)` returns metadata by unique name. `getMapMenus()` maps display names to parent names. `getMapEvents()` includes the argument list.
- `setMapMenuPriority` and `getMapMenuPriority` control ordering. Lower numbers appear first. Ties put groups before actions, then sort by unique name.
- `hideMapMenuItem`, `showMapMenuItem` and `getHiddenMapMenuItems` track Mudlet's built-in item names. The editor honors `configureRoom`, `moveRoom` for group shifts, `moveToPosition`, `createRoom`, `setExits` and `deleteRoom`. The atlas also honors `createLabel` for labels, and `customLine`, `createCustomLine` and `setExits` for exit lines. `downloadMap` hides [Download map from the game](game-packages.md#when-a-game-offers-a-map). Other built-in operations are not rendered yet.
- The menu snapshot considers the first 1024 groups and actions combined, displays at most 128 entries across 12 levels, and limits unique names to 512 bytes and displayed text to 128 characters. Menu arguments and event names stay with the host.
- A change of map, origin, menu revision or selection can invalidate an action. The host ignores edits when the room has changed, is hidden, or is outside the local map. Rooms with names exceeding 640 bytes or symbols exceeding 128 bytes are omitted from editing. Open the tools again to check changes. Without a **Map file**, Mist [saves the change automatically](#keeping-the-map-between-sessions). With one, save a map copy to keep it.

## Import a map from a package

While an archive is mounted, Lua can load its maps directly. Use
`loadMap("Charts/world.dat")` for binary maps, `loadMap("Charts/world.xml")`
for XML or `loadJsonMap("Charts/world.json")` for JSON. Replace `Charts`
with the installed package name. Explicit paths under `getMudletHomeDir()`
work too. The archive takes precedence over an existing file at the same
path until the package is unloaded, unless a script changed that file
through Mist (see [runtime packages](runtime-packages.md)).

Use a different path to save changes. The map save functions reject
mounted resource paths. Calling `loadMap()` without a path still selects
from the profile's saved maps on disk.

## Map import limits

Mist accepts binary maps up to 256 MiB and JSON maps up to 192 MiB.
Each format allows 100,000 room records across all areas, including
duplicates. The JSON limit accommodates an indented 100,000-room map
with eight exits per room. Before building the JSON tree, Mist also
limits the number of separators and the combined cost of arrays, objects
and fields, including unknown fields. A dense document can exceed those
limits even if it fits the byte limit. Mist checks the file size before allocating
and bounds the read in case the file grows. A rejected import leaves
the active map in place.

These are Mist limits. Mudlet at `e78d575` reads binary room records to
the end of the stream and uses JSON room counts for progress reporting.
Those loaders have no equivalent explicit byte or room limit.

The largest of the 233 binary maps checked locally was 23,301 bytes.
These limits leave room for substantially larger maps with embedded
artwork. Each encoded PNG label in a binary map may occupy at most
2 MiB including its signature, chunk headers and checksums. An oversized
label fails the import before the reader copies the image. Mist preserves
the encoded bytes of accepted labels on save.
