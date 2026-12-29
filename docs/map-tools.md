# Room tools

See [Explore areas and rooms](atlas.md) for pan, zoom, floors and route previews.

Choose **Tools** in the sidebar or right-click a room on the map. To work on another
room, pick it in the room list. If a script added a menu, expand it and choose an action.
Actions can run Lua and send commands to the game.

You can change a room's name, symbol, environment, travel weight, route lock and X/Y/floor
coordinates. Moving a room moves its custom exit lines with it. Edit exits separately
under **Directional exits**. Changes affect the loaded map until you save a copy.

## Load a map and walk a route

In the launcher, enter the file under **Options → Map → Map file** and, if needed, your
**Room ID**. A new game shows the **Map** tab after you have opened it once.

In a [terminal](terminal.md), `--map PATH` opens a Mudlet binary map, a JSON map or an
IRE-style XML map before packages and scripts load. M\*st doesn't change the original
file. `--room ID` overrides the starting position. XML maps need it, or a mapper script
that sets the location.

Replace the game address, map path and room number in this example.

    mist --terminal game.example 443 --tls --web --map town.json --room 1

Here `mist` means `./mist` on Linux and `.\mist.exe` on Windows. `--web` opens the console
with the map in your browser.

### Walk to a room

In the sidebar, search by room name or area, or enter a destination ID. Check the
highlighted path and directions, then choose **Start walk**. Clicking a distant room on
the map walks there at once, unless **Preferences → Mapper → Show the route before
walking** is on. Clicking a room marked “Move” still sends one command immediately.

![A four-step route previewed on the map of a made-up game](walk.png)

The game mapper or a Lua script must update your room after each move. M\*st waits up to
ten seconds per step. The walk stops if you end up somewhere unexpected, the next exit
closes or the connection drops. To cancel it, choose **Stop walk** or type a command. A
command already sent to the game can't be taken back.

## Inspect a terrain floor

Drag the [isometric terrain map](preferences.md#isometric-terrain-preview) to pan, or
click it or focus it with Tab and use the arrow keys. The mouse wheel zooms around the
pointer while the map has focus or is expanded. **Home** recenters without changing zoom.
**Fit** returns to your room and resets zoom, rotation and pan.

Click a stair to preview its landing. Dragging across a stair doesn't open the preview.
None of this sends movement commands.

## Doors and one-way links in 3D

A white chevron points along a mapped one-way exit. Doors appear on the side of the room
they lead from:

- split green bar: open
- solid gold bar: closed
- red cross: locked door or route

The symbols disappear when you zoom far out, so paths stay readable. Only links between
rooms in the current scene are marked.

On terrain tiles, turn on **Names** and zoom in to see room names. Long names are
shortened. Hover over a room for its door states and one-way destinations. Select stairs
to check the direction and locks on both sides of the landing. These previews never send a
movement command.

## Terrain lighting

Choose **Day**, **Dusk** or **Night** next to the floor selector, for the isometric map
and stair previews. Dusk and night add lamps beside roads, lit windows, glints on water
and fireflies in forests. The player marker, stairs and exit lines keep their daytime
colors.

Lighting starts at **Day** and stays as you set it in this view while you pan, zoom and
change floors. It doesn't read or change the game clock, change the saved map or reveal
rooms the game has hidden.

### Follow game lighting and weather

In **Log → Inspect room data → Preview sources**, check **Use game lighting and weather on
3D tiles** and choose **Save sources**. This is saved with the profile and works with or
without live terrain.

The lighting selector then follows the game whenever it sends a matching lighting value.
Your own choice returns when that reading disappears. Rain, snow and fog are still
overlays on the isometric map. Clear skies remove them.

For example, a GMCP packet might contain
`Room.Info {"num":14,"timeOfDay":"evening","weather":"rain"}`. If you are in room 14, the
map shows dusk and rain. MSDP room fields such as `ROOM_VNUM`, `ROOM_LIGHTING` and
`ROOM_WEATHER` work the same way. Each reading needs a room ID in the same packet. Choose
exact sources if readings conflict. M\*st doesn't guess from descriptions, numeric codes
or your clock.

## Room population

In **Log → Inspect room data → Preview sources**, enable **Show player and NPC counts in
3D** and save. The 3D heading shows the counts for the room you are in. The terrain view
shows them too while you view your own floor. Zero means the game reported zero. Missing
or ambiguous counts are left out.

For example, `Room.Info {"num":14,"players":2,"npcs":0}` shows two players and zero NPCs
while the map places you in room 14. GMCP and MSDP room fields can supply a count or a
list. Lists are counted without keeping character names. The game decides whether it
includes your character. M\*st sends no extra requests to the game.

On tiles at least 100 pixels wide, cyan figures are players and amber figures are NPCs, up
to four of each. They don't stand for particular characters. Use the totals for larger
groups.

Choose **Population** in the terrain toolbar for live totals in your current room, even
while you view another floor. Each count shows the protocol and field it came from, such
as `GMCP · Room.Info.players`. An unavailable value means M\*st has no confirmed count, so
check the source settings and room ID in the inspector. You can hide player or NPC figures
for this session, but totals stay visible. The panel closes when you move to another room.

## Perspective camera and floors

In the 3D preview, use the camera buttons, or focus the canvas and press **Left/Right** to
rotate, **Up/Down** to tilt, and **+** or **−** to zoom. **Home** or **Reset** restores
the script camera and keeps your floor filters. Grid areas stay overhead and only zoom.

Zoom magnifies only the rooms already loaded. The controls send no movement commands and
don't change Lua settings. Changing areas or a new script camera resets your adjustments.

**Show floors** appears when the scene has several levels. Uncheck **Above** to hide all
floors higher than your room, or **Below** to hide all lower ones. Clear both to see only
your floor. The heading shows the visible and total floor counts. These choices follow you
and last for the session. They don't affect the terrain view or script camera settings.

## Terrain layers

**Above** shows solid blue outlines one floor up and **Below** shows dashed gold outlines
one floor down. You can use both. Only rooms on the selected floor respond to clicks.
Change floors with the floor picker. **Cutaway** replaces building roofs with a stylized
interior. None of this edits the map or moves you.

## Live terrain

1. Open **Log → Inspect room data → Preview sources**.
2. If several sources are available, choose **Room ID** and **Terrain** from the same
   feed.
3. Check **Use live terrain in 3D** and choose **Save sources**.

In the **3D map**, look for **Live terrain** next to the floor count. Your room's marker
uses that terrain in perspective view. In the [isometric
preview](preferences.md#isometric-terrain-preview), your tile uses the live material and
its label shows **(live)**. Only your room changes, even if several rooms share its
environment ID.

A saved environment kit takes priority. If a reading is missing, unrecognized or for
another room, the map looks as usual. To turn this off, clear the checkbox and save again.
It doesn't change the saved map, navigation or package maps.

## Tsunami automatic mapping

Connect to the Tsunami preset using TLS on port 8023 or SSH on port 22 or 2222. Both
tsunami.thebigwave.net and thebigwave.net are recognized. Plain Telnet doesn't start
automatic sync. Choose **Map** to see your position. You don't need a package or separate
UI. On a fresh profile, M\*st requests your explored rooms once the game sends a live
`gmcp.room` packet.

If you see vitals and an empty map, type `gmcp enable room` after login and then `look`.
`gmcp map` shows the server's scope and how many rooms it sent. Once the server registers
the map, `gmcp map update` can request a full refresh. The game limits full refreshes.

M\*st sends a random map ID and layout version with `Map.Sync`. It keeps that ID in your
profile's local map and saves changes after a complete sync. It imports coordinates,
compass exits, floor connections and selected terrain types, and ignores command exits
from the server. Changing from account to character scope hides missing synced rooms.
Older snapshots can still contain those rooms.

The mapper keeps track of the exits it adds. When the server corrects a destination, the
mapper updates the exit if it still matches the last sync. If the destination is missing,
it remembers the pending link across restarts. A direction left out of an update stays as
it is. So do exits and stubs without tracking data, protected exits, and directions you
change or clear in Room tools.

The built-in mapper stays out of existing third-party maps, maps you load yourself,
replays and profiles with a recognized mapper package. It also stops while a script has
set `mudlet.mapper_script = true`, as Mudlet's own mapping scripts do. It doesn't enable
server modules or change your account's map scope.

### Using your own map instead

A script or package that draws its own map can turn Mist's off:

```lua
setConfig("mistBuiltInMap", false)
```

This works for every game. Mist's map, **Show map** and the **Map** button disappear, and
the Tsunami mapper stops adding rooms. The sidebar goes too, and with it the vitals and
movement buttons. The map data and mapping functions still work, as do maps the script
places itself with `createMapper`, Geyser or `createMapView`.

The setting lasts until the game is closed, so removing the package can never leave a
player without a map. Set it each time the package loads, and turn the map back on when
the package is removed:

```lua
registerAnonymousEventHandler("sysUninstall", function(_, name)
  if name == "MyMap" then setConfig("mistBuiltInMap", true) end
end)
```

### Using a standalone package

The built-in mapper needs no package. If your UI already manages Tsunami's map, don't
install this one. To use the standalone [TsunamiMapper
package](https://thebigwave.net/mudlet/TsunamiMapper.mpackage) instead, install it through
**Toolbox → Package Manager → Install from file**. Review it first and install only if you
trust its Lua code. After login, type `tmap setup` and `look`.

## Keeping the map between sessions

Without a **Map file** in the connection, Mist saves a changed map to `map/autosave.dat`
in the profile about 10 seconds after the first change. Maps that take long to write are
saved less often. It also saves when you disconnect or close the profile. If a save fails,
Mist says so once in the console and keeps trying every two minutes.

A fresh live session restores the map before loading packages. It takes the autosave or
the newest timestamped DAT created by Lua `saveMap()`, whichever was written last. If that
file is unreadable, it tries the others. For example, TsunamiMapper uses the saved map ID
to request missing explored rooms from the server. Named exports, replay sessions and
profile resets don't trigger this restore.

A **Map file** you set always takes precedence, and Mist never saves over it on its own.

On Tsunami, `gmcp map` shows the current scope and sent room count. If the map needs it,
`gmcp map update` asks for a full resend, which the server limits. Short capped lines on
the 2D map mark unexplored compass exits. Hover over the room for all its unexplored
directions.

## Delete selected rooms

Save a copy first if you may need the rooms back.

1. Shift-click one or more rooms on the local map, then open **Tools → Delete selected
   rooms**.
2. Review the names, IDs, outgoing exits and the number of other rooms that will lose
   links. Ordinary incoming exits may become stubs, depending on the map setting. Special
   exits into removed rooms disappear.
3. Check the review box and press **Delete**. This changes the map in memory.

The rooms must be visible on the current floor and can't include the player's room or a
saved location for another profile. M\*st checks the selection and affected rooms again
before deleting. Reopen Tools after map changes. You can't delete when Lua hides
`deleteRoom`, during hidden input, or when more than 256 other rooms or 256 KiB of review
data are involved.

## Undo a room edit

Open **Tools** and choose **Undo last …** to reverse the last room creation, deletion,
exit edit, [exit line edit](atlas.md#draw-an-exit-line), group change or individual room
edit. Reopen Tools to check the result.

There is one undo step per session, kept in memory, and no redo. The button appears only
when there is something to undo. There is no undo on maps with more than 2,048 rooms, 256
areas or 4 MiB of comparison data, except for [Repair layout](#repair-layout). Keep a map
copy for long-term recovery.

Undo clears routes and selections. It doesn't roll back Lua callbacks, restore view
centers, change a saved map file or cover atlas labels.

M\*st first checks the player location, menu revision, map generation, exits and full room
and area state again. A script edit since then can block undo even when the button is
still there.

## Save a map

Apply any room edits first. Then open **Tools → Save map copy**, enter a name and choose
**DAT** or **JSON**. **Save copy** writes the complete map, including areas outside the
current view. For example, a DAT copy called Harbour becomes `map/map-Harbour.dat` inside
the current profile. Use letters, digits, spaces, underscores or dashes, up to 100 UTF-8
bytes, and a new name for each copy.

To open the copy, select it under **Map file** in the connection manager and save the
profile. Until then the original file and launch settings stay unchanged. Server packages
may manage or replace the map during startup.

The desktop and browser use the same map writers as Lua `saveMap` and `saveJsonMap`. See
the [map compatibility notes](../PORTING.md#map-files) before sharing files.

## Copy a map to other games

If you play the same world with several characters, open **Tools → Copy map to other
games**, tick the saved games and choose **Copy map**. Each one gets the complete map and
uses it the next time it opens. Its previous map stays in its `map` folder, so nothing is
overwritten.

Three kinds of game can't take a copy:

- A game that is open in Mist now. Close it first, or its own map would replace the copy.
- A game with a **Map file** in its settings always starts with that file. Clear the
  setting to use the copy.
- A saved game you have never opened isn't listed.

Mist can't see games opened outside the desktop app, such as in a terminal. Close those
yourself before copying.

## Change several rooms together

Use **Select** or Shift-click to mark at least two rooms on the map. Choose **Tools**,
leave the target at **Selected rooms** and check the room IDs.

- To move the group, enter a whole number of cells east or north, from −8 through 8.
  Negative values go west or south. Rooms stay on this floor and custom exit lines move
  with them.
- Set a positive travel weight or an environment number for every selected room. A blank
  field keeps each room's own value. The route lock menu can include or exclude all
  selected rooms from routes.
- **Apply to selected rooms** applies these changes together. Reopen the tools to check
  the result.

A room can move into a space another selected room is leaving. Any other room in the way,
even a hidden one, blocks the entire change. After the move, all selected rooms must be
within four cells of the player in each axis. Moving the player's room moves the centre of
that view too.

If the selection, editable fields, exit revision or custom line geometry changed before
the edit was applied, nothing is changed. Selections with over 1 MiB of comparison data
can't be edited together. Use smaller groups.

## Add a room

Choose the room to start from and expand **Add adjacent room**. Enter a name and choose a
free position. The eight compass directions stay on the same floor and in the same area.
Only positions within four cells of the player in each axis are offered. Hidden rooms take
up their cells too.

**No connection**, the default, leaves the room isolated. **One way** adds an exit from
the selected room, and **Both ways** adds a return exit too. A connection can replace an
unexplored stub. Occupied and protected exits stay as they are.

**Add room only** gives the room the lowest available positive ID and closes the dialog.
Other unsaved room edits are discarded. You stay where you are. Reopen the tools to see
the new room. If the position or exit changed meanwhile, check the map before trying
again.

## Repair layout

Shift-click two or more rooms on the local map and open **Tools → Repair layout** to see
the proposed coordinates. Each two-way compass exit places its neighbour one cell away.
One-way paths, stairs and special exits don't count. The player's room stays fixed if
selected. Otherwise the lowest selected room ID does.

**Apply layout only** moves the listed rooms together and leaves routes, room properties
and exits as they are. It is blocked by a disconnected selection, inconsistent directions,
occupied cells, a room with custom lines that would move, or a room that would leave the
local view. Try a smaller group.

To undo it, reopen Tools and choose **Undo last layout repair** before another edit. This
remembers only the selected positions, so the ordinary 2,048-room limit doesn't apply.
Changes to the selected rooms, moving away or another room taking an old position can
prevent undo.

## Directional exits

Choose a room, expand **Directional exits** and pick one of the twelve standard
directions. The current destination appears beside each one. Then choose what it leads to:

- Another room on the local map. The list has only visible rooms in the same area and
  floor, within four cells of the player in each axis.
- **Unexplored stub** marks an exit without a destination.
- **None** clears the exit.

The preview shows the current and proposed destinations for each affected direction.

**Add return exit** also connects the opposite direction at the new destination, if it is
free or a stub. M\*st checks both ends before changing either. Existing return paths are
never removed automatically. To disconnect both ways, clear each direction separately.

**Apply exit only** closes the dialog and discards unsaved edits to the room fields.
Reopen the tools to check your change. If the map's exits changed while the tools were
open, even one you weren't editing, nothing is applied.

Directions with locks, doors, custom weights, custom lines or matching special exit
commands are protected, and the preview explains why. Use Lua to manage those exits.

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

Choose **Select** to mark multiple rooms before opening **Tools**. Invoking an action for
a room outside the selection replaces the selection with that room. Lua receives the event
name, action key and selected room IDs in numeric order. When the target is **Map
actions** with no rooms selected, Mudlet passes the event name, action key, key again,
event name, parent, display text and any extra action arguments.

## Compatibility

- A mouse press on any view of the map, with any button, raises
  `sysMapWindowMousePressEvent` and then `sysMapWindowMousePressed`. Neither has
  arguments. This includes the room atlas in 2D and 3D. Presses are ignored while
  disconnected and during hidden input.
- Mist only: after those two events, a press on a room raises `mistMapRoomClick` with the
  room ID, the button (`left`, `middle` or `right`) and the view (`map` or `atlas`). A
  drag that starts on a room counts.
- Mist only: `mistMapRoomHover` gives the room ID under the pointer, or `nil` when it
  leaves, and the view. It is raised only when the room changes, at most about 8 times a
  second, so rooms crossed quickly may be skipped. It is ignored while disconnected and
  during hidden input.
- `addMapMenu`, `addMapEvent`, `removeMapMenu` and `removeMapEvent` manage session state.
  Removing a menu also removes its descendants. Missing parents and cyclic groups remain
  queryable but do not appear on screen.
- `getMapMenus(true)` returns metadata by unique name. `getMapMenus()` maps display names
  to parent names. `getMapEvents()` includes the argument list.
- `setMapMenuPriority` and `getMapMenuPriority` control ordering. Lower numbers appear
  first. Ties put groups before actions, then sort by unique name.
- `hideMapMenuItem`, `showMapMenuItem` and `getHiddenMapMenuItems` track Mudlet's built-in
  item names. The editor honors `configureRoom`, `moveRoom` for group shifts,
  `moveToPosition`, `createRoom`, `setExits` and `deleteRoom`. The atlas also honors
  `createLabel` for labels, and `customLine`, `createCustomLine` and `setExits` for exit
  lines. `downloadMap` hides [Download map from the
  game](game-packages.md#when-a-game-offers-a-map). Other built-in operations are not
  rendered yet.
- The menu snapshot considers the first 1024 groups and actions combined, displays at most
  128 entries across 12 levels, and limits unique names to 512 bytes and displayed text to
  128 characters. Menu arguments and event names stay with the host.
- A change of map, origin, menu revision or selection can invalidate an action. The host
  ignores edits when the room has changed, is hidden, or is outside the local map. Rooms
  with names exceeding 640 bytes or symbols exceeding 128 bytes are omitted from editing.
  Open the tools again to check changes. Without a **Map file**, Mist [saves the change
  automatically](#keeping-the-map-between-sessions). With one, save a map copy to keep it.

## Import a map from a package

While an archive is mounted, Lua can load its maps directly. Use
`loadMap("Charts/world.dat")` for binary maps, `loadMap("Charts/world.xml")` for XML or
`loadJsonMap("Charts/world.json")` for JSON. Replace `Charts` with the installed package
name. Explicit paths under `getMudletHomeDir()` work too. The archive takes precedence
over an existing file at the same path until the package is unloaded, unless a script
changed that file through Mist (see [runtime packages](runtime-packages.md)).

Use a different path to save changes. The map save functions reject mounted resource
paths. Calling `loadMap()` without a path still selects from the profile's saved maps on
disk.

## Map import limits

Mist accepts binary maps up to 256 MiB and JSON maps up to 192 MiB. Each format allows
100,000 room records across all areas, including duplicates. A rejected import leaves the
active map in place.

The JSON limit has room for an indented 100,000-room map with eight exits per room. Mist
also limits the number of separators and the combined cost of arrays, objects and fields,
including unknown fields, before it builds the JSON tree. A dense document can exceed
those limits even if it fits the byte limit. Mist checks the file size before allocating
and bounds the read in case the file grows.

Each encoded PNG label in a binary map may take at most 2 MiB including its signature,
chunk headers and checksums. An oversized label fails the import before the image is
copied. Mist keeps the encoded bytes of accepted labels on save.

These are Mist limits. Mudlet at `e78d575` reads binary room records to the end of the
stream and uses JSON room counts for progress reporting. Those loaders have no equivalent
explicit byte or room limit. The largest of 233 binary maps checked locally was 23,301
bytes, so much larger maps with embedded artwork fit.
