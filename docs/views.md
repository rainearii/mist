# Map views

## Pan the local map

Drag the sidebar map with a mouse, pen or touch. With the map focused,
use the arrow keys to move the camera one room at a time. Press Home or
click **Recenter** to bring the player back to the middle.

Panning changes only the sidebar camera. Click a room to move or walk
there, Shift-click to select, or right-click for room tools. Dragging does
not send movement commands. The camera can move up to four rooms in each
direction within the current nine-by-nine preview. Zoom and resize preserve
the offset. Moving to another room or replacing the map resets it.

## Read the connections

On 2D maps, a chevron halfway along a line points in the only mapped
direction between two rooms. A plain line can represent a return route
through a different exit. A special exit can count as a return route
even when it requires a command. Locks and door state still govern movement.

A short capped line marks an unexplored exit. A short turquoise arrow
marks a compass exit to a different area or floor. Triangles at the upper
and lower right corners mark up and down exits. Hover over a room on
the local or embedded map to see the transition destinations. The markers
themselves do not send commands.

### Doors and room highlights

The local, embedded and secondary maps show a green gap for an open
door, an amber bar for a closed door and double red bars for a locked
door or a route blocked by `lockExit`. Each marker sits on the side
of the room that owns the exit. Hover over the room on the primary
or embedded map for details, including vertical and in/out doors.
Only compass directions have door markers.

Lua `highlightRoom` draws a two-colour glow below rooms and paths.
The 2D renderer limits the radius to ten grid steps and ignores
non-positive or non-finite radii. Use `unHighlightRoom` to clear it.
The atlas and perspective view do not show these overlays.

## Player marker

Your room has a gold ring. A script can choose another marker, and so can a map
in JSON format:

```lua
setConfig("mapPlayerRoomStyle", "customRing")     -- or "redRing", "blueYellowRing", "original"
setConfig("mapPlayerRoomOuterColor", "#00ff00")   -- the two colours of customRing
setConfig("mapPlayerRoomInnerColor", "#ff00ff")
setConfig("mapPlayerRoomOuterDiameter", 120)      -- 50 to 200, percent of the room
setConfig("mapPlayerRoomInnerDiameter", 70)       -- 0 to 96, percent of the ring; 0 fills it
```

`original` brings the gold ring back. The 3D area map uses the marker's main colour
and its size. Set these each time the profile loads: only a map saved as JSON keeps them.

## Secondary map views

Open a second view to keep a destination in sight while the player moves.
In the graphical console each view floats over the game. The circle marks the
centre room of that view. A red dot, or the [marker you chose](#player-marker), marks the room you are in. Route planning, editing and movement stay on the primary map.

- Drag the heading to move a view, and the lower right corner to resize it.
  With the keyboard, focus **✥** or the corner and use the arrow keys.
- **3D** shows the whole area in 3D. Drag to turn it, hold Shift or use the
  right button to move, and use the wheel to zoom. It follows the view's
  centre and zoom. Without WebGL2, or while your own room is not on the map,
  the view stays 2D and says why.
- **Dock** puts a view in the sidebar, below the local map, and **Float**
  takes it out again. In the sidebar, click the heading to collapse or expand
  it. A collapsed view keeps its camera and ID.
- **Move to its own window** makes a view a desktop window, for example on a
  second monitor. **Bring back** or closing that window returns it. See
  [Move a window out of the game](user-windows.md#move-a-window-out-of-the-game).
- **✕** closes a view, like `closeMapView`.

A view's place, size and 3D setting last until it closes. They are not saved,
except that a view in its own window opens there again next time.

Use **−** and **+** under a view to zoom in steps of 25 percentage points.
Click the percentage to reset to 100%. **Player** centres that view on the
player's current room once, keeping its zoom. It stays there when you move.

**▲** and **▼** go to the nearest floor above or below that has visible
rooms, and are unavailable when there is none. The list shows another area.
Choosing your own area centres on your room. For any other area the view
stays on the same floor if it is used there, and otherwise goes to the
floor with the most rooms. It takes the zoom saved for that area.

These actions update the same camera that Lua reads. They and **✕** are
unavailable during hidden input, disconnection and replay.

Try this script once the player has a mapped location. Replace the target
with another room ID to watch a different location.

```lua
local target = assert(getPlayerRoom())
local view = assert(createMapView())
assert(centerview(target, view))
assert(setMapZoom(15, 0, view))
local info = assert(getMapViewInfo(view))
echo("Watching room " .. info.centeredRoomId .. " on floor " .. info.zLevel .. "\n")
tempAlias("^unwatch$", function() closeMapView(view) end)
```

- `createMapView(areaId)` returns a positive ID. Omit the area or pass zero
  to start in the player's area. A different area starts on its first
  visible room in ID order. An empty area displays a waiting panel.
- `centerview(roomId, viewId)` centres a secondary view without moving the
  player. If the room is deleted, the view falls back to the first visible
  room in its area.
- `getMapViewInfo(id)` returns `areaId`, `centeredRoomId`, `zoom` and
  `zLevel`. A centre ID of zero means no room is available.
- `setMapZoom(units, 0, id)` and `getMapZoom(0, id)` control one view.
  Smaller values zoom in. Rendering is bounded to 25–400% of default.
- `getMapViewIds()` returns open secondary IDs in creation order.
  `closeMapView(id)` closes one. `closeAllMapViews()` returns the number
  closed. Closing or reloading the map discards secondary views.

Up to eight views can coexist. Each shows the same-floor neighbourhood
of the centre: four rooms each way at 100% or closer, and up to 16 each way
when zoomed out. Several open views share that extra reach, so each shows
less. Views display text and PNG labels for their own floor and
area, plus custom exit lines and arrows. All views share a limit of 16
distinct PNGs and 8 MiB per frame, with the primary map taking priority.
The perspective panel adds new PNGs only while half of that is free.
Selections and custom information overlays stay on the primary map.

Mudlet's views are also windows that float, dock and switch to 3D one by one.
It differs in these ways: its views can dock at any edge of the window, and the
wheel zooms its 2D views too. Here a view docks only in the sidebar, and a 2D
view zooms with its buttons.

## Perspective panel

Use the graphical console sidebar to see how the current floor connects to the
floors above and below. The panel is off by default. Enable **3D preview** in
**Options → Preferences → Mapper**. Clear **Use terrain tiles in 3D
preview** for the multi-floor view. **Show floors above the current floor** and
**Show floors below the current floor** preview changes live.
Choose **Save for profile** to keep the current choices for this
profile. You can also change both switches in **Perspective floors**.
Your current floor always stays visible.

Under **Perspective camera**, set the distance, tilt, azimuth and roll.
Drag the 3D canvas, or focus it and use the arrow keys, to preview angles. Opening
Preferences copies the preview angles into the form. Choose **Apply for
session** to try them or **Save for profile** to restore them on the next launch. Home returns
the canvas to the current profile or Lua camera. The + and − keys magnify
the current view. Save the preview under **Perspective camera → Magnification**
to restore it across sessions. Distance changes how much of the map is loaded. Grid areas keep the fixed overhead view. Terrain tiles have
separate rotation controls. A Lua script can change the camera after load.

From Lua, use the `mistFloorsAbove` and `mistFloorsBelow` configuration
keys to change the view for the session. For example, to enable the
panel and choose a camera from a trusted script, use the following.

```lua
assert(setConfig("show3dMapView", true))
assert(setMapPerspective(1, 45, 270))
tempAlias("^turnmap$", function() shiftMapPerspective(0, 30, 0) end)
tempAlias("^flatmap$", function() setConfig("show3dMapView", false) end)
```

- `setMapPerspective(distance, tilt, azimuth)` resets roll to zero. Distance
  ranges from 0.05 to 5000, with 1 as the local view. Tilt ranges from
  0.01 to 82 degrees from overhead. At azimuth 270, north points up.
- `shiftMapPerspective(vertical, horizontal, rotation)` subtracts vertical
  from tilt and adds horizontal to azimuth and rotation to roll, in degrees.
  Nonfinite inputs return nil and a diagnostic. Both functions require
  `show3dMapView` and `experiment.3dmap.modernmapper` (on by default for
  the latter). Grid areas always look straight down. An absolute change
  there applies only the distance and returns nil with a diagnostic.
- The white ring marks the player. Rooms on other floors are fainter.
  Room, environment and area looks, package models, and markers and paths
  appear as they do in the Area map's 3D view, with the background and
  lighting an area look sets. Environment symbols show on the player's
  floor, on rooms without a model. The view projects up to one room per cell
  in the current area. At distance 1 or closer, the camera shows up to
  four steps along X and Y and one floor above and below. Zoom out with
  `setMapPerspective(2, 45, 270)` to see up to eight steps along X and Y
  and two floors above and below. Greater distances shrink the scene
  without fetching additional rooms. The panel displays up to 16,384
  connections. These limits leave the 2D movement range unchanged.
  Custom exit lines and up to 128 labels, text or picture, lie flat on their floor. A line
  between floors leaves its stairs in place.
  Package shaders are not drawn, and clicking a room does
  nothing: movement and editing stay on the 2D map.
- The rooms are drawn with WebGL2. Without it, or if the graphics context
  is lost, the panel shows flat circles instead: gold outlines mark other
  floors and dashed lines cross floors. Custom lines and labels still show,
  but looks, models and markers do not.
  Closing and opening the panel tries WebGL2 again.
- `setDefaultAreaVisible(true)` includes the default area in the next area
  browser query even when empty. False hides it unless it contains the
  player. The setting lasts for this session. Saved layout and Lua area
  lists are unchanged.

## Environment kits

The perspective panel draws upright terrain symbols inside rooms. Waves
indicate water, a tree indicates forest, lane markings indicate a road,
and a house indicates a building. Plain rooms have no symbol. Symbols
are omitted when the room radius falls below five CSS pixels. The main
2D view keeps its existing room colors and symbols.

```lua
assert(setMapEnvironmentKit(301, "water"))
local kit, named = getMapEnvironmentKit(301)
assert(kit == "water" and named)
assert(getMapEnvironmentKits()[301] == "water")
assert(setMapEnvironmentKit(301, nil))
```

- Set a kit by environment ID. Accepted names are `plain`, `water`,
  `forest`, `road` and `building`. Omit the name or pass nil or an
  empty string to clear the override.
- With no override, the single query returns a color-based guess and
  false. Blue and cyan suggest water, green suggests forest, and gray,
  dark or muted brown suggests a road. Other colors suggest buildings.
  The renderer skips guesses for undefined environments.
- The plural query returns a snapshot of valid overrides only. The map
  stores them as JSON under `system.mapStyle.environmentKits`. Save
  the map to keep them. Unrecognized entries are preserved. The setter
  refuses to overwrite invalid JSON or a non-object value.

## Looks for the 3D view

Scripts can restyle rooms in the 3D views: the atlas, the perspective
panel and secondary map views. The 2D maps ignore looks.

```lua
assert(setEnvLook(301, {shape = "cylinder", color = {40, 90, 200}, opacity = 0.6}))
assert(setRoomLook(1, {shape = "cone", scale = {1, 1, 3}, glow = 0.5}))
assert(setAreaLook(getRoomArea(1), {background = {5, 8, 20}, light = 0.6, fog = 0.4}))
assert(getRoomLook(1).shape == "cone")
assert(resetRoomLook(1))
```

| Room and environment field | Value |
| --- | --- |
| `shape` | `box`, `sphere`, `cylinder`, `cone` or `pyramid` |
| `color` | `{red, green, blue}`, whole numbers from 0 to 255 |
| `scale` | `{x, y, z}`, each from 0.1 to 4. Rooms grow up from their floor |
| `opacity` | 0 to 1. A room at 0 can still be clicked |
| `glow` | 0 to 1. Brightens the room in its own color |
| `height` | -2 to 2. Raises or lowers the room and its exit lines |

| Area field | Value |
| --- | --- |
| `background` | `{red, green, blue}` behind the rooms |
| `light` | 0 to 2. 1 is the usual light |
| `fog` | 0 to 1. Fades rooms beyond the middle of the view into the background |

- A room's own field wins over its environment's, field by field.
- Setting a look changes only the fields you pass. The matching
  `resetRoomLook`, `resetEnvLook` and `resetAreaLook` clear them all.
- `getRoomLook`, `getEnvLook` and `getAreaLook` return what was set on
  that room, environment or area, not the combined result.
- An unknown field or a value out of range changes nothing. The call
  returns nil and a message.
- Looks are stored in the map's user data. Save the map to keep them.
- An open atlas shows new looks after **Refresh**.

## Models for the 3D view

Scripts can also draw rooms as glTF models from an installed package.
Mist ships no models. The 2D maps ignore them.

```lua
assert(setEnvModel(301, "Harbor/pier.glb"))
assert(setRoomModel(1, getMudletHomeDir() .. "/Harbor/ship.glb", {scale = 0.8, rotation = 90}))
assert(setRoomModel(1, nil))
```

- The file is a `.glb` in the package's own folder. The path starts at the
  profile folder. Web addresses are refused.
- `scale` is 0.01 to 100. `rotation` is -360 to 360 degrees, counterclockwise
  seen from above.
- One glTF unit is one map step, and y is up. The model stands where the plain
  shape stands, around the file's zero point.
- A room's own model wins over its environment's. `nil` removes a model.
- Of the room's look only `height` moves the model. It keeps its own colors, and
  draws without metal shine.
- Clicks and hovers work on the model itself.
- A room keeps its plain shape while the model loads, or if the file is missing
  or not accepted. The calls do not check that the file exists.
- Models are stored in the map's user data. Save the map to keep them.
- An open atlas shows new models after **Refresh**.

| Limit | Value |
| --- | --- |
| File | 8 MiB, one self-contained `.glb`, no animations or compressed meshes |
| Mesh | 65,536 vertices, 50,000 triangles and 64 parts |
| Textures | PNG or JPEG, 2048 pixels a side, 4,194,304 pixels in all |
| One area | 8 different files and 1,000,000 triangles. Rooms past that stay plain |

## Shaders for the 3D view

A script can paint every room of an environment with a shader from an
installed package. They show in the Area map's 3D view only. Rooms with a model ignore
them.

```lua
assert(setEnvShader(301, "Harbor/water.frag", {speed = 1}))
assert(clearEnvShader(301))
```

The file holds GLSL ES 3.00 with this function. It may define others.

```glsl
void room(inout vec3 color, inout vec3 glow, vec3 at, vec3 normal, float time) {
  color = mix(color, vec3(0.0, 0.1, 0.4), 0.5 + 0.5 * sin(at.x * 4.0 + time));
}
```

- `color` starts as the room's own color. Light and fog apply afterwards.
- `glow` starts black and is added whatever the light is. Both are linear RGB
  from 0 to 1.
- `at` is the place on the map: x east, y north, z up. One floor is 1.5 high.
- `normal` points out of the surface, in the same directions.
- `time` is seconds times `speed`, which is 0 to 10. At 0, the default, the
  room is drawn once. Above 0 the view redraws about 30 times a second. Time
  stands still if the system asks for reduced motion.
- Shape, scale, opacity and glow from the room's look still count.
- A room stays plain if the file is missing, not accepted or does not compile.
  The calls do not check that the file exists.
- Shaders are stored in the map's user data. Save the map to keep them.
- An open atlas shows new shaders after **Refresh**.

| Limit | Value |
| --- | --- |
| File | `.frag`, 16 KiB, ASCII, no `#` directives |
| Source | An installed package's own archive. Artwork downloaded separately does not count |
| One area | 8 different files. Rooms past that stay plain |

### Permission

Shaders run on the graphics card. They cannot read files or use the network,
but a bad one can freeze the map or the whole screen. So Mist asks once for
each package, and draws its rooms plain until you choose **Allow**. A new or
changed shader asks again. **Don't allow** also covers later versions. Change
your mind with **Package shaders** in the atlas.

If the graphics card gives up while a package's shaders are on, Mist turns them
off until it is reopened.

Your answers are in `mist/shaders/allowed.json` in the host's
[configuration folder](terminal.md#ssh), for all profiles. No script function
can answer for you. A script that can write files with your permissions could
still edit that file, so install only packages you trust.

## Script markers and paths

Mist scripts can draw over the sidebar, package maps and atlas without changing
which room a click selects. The 2D views show the current area and floor. The
3D atlas projects all floors in the viewed area. A missing, hidden or off-area
room breaks a path, and a path of one room draws nothing. Room markers follow the room's coordinates. A marker at
explicit coordinates is independent of any room there.

```lua
addMapMarker("shop", 12, {label="Shop", color={255,196,64}, size=0.6})
moveMapMarker("shop", {area=2, x=4, y=0, z=1})
addMapPath("walk", {12,13,14}, {color={104,226,198,210}, width=4})
removeMapMarker("shop")
removeMapPath("walk")
```

Add replaces the same name within its kind. Move accepts a room ID or position
and preserves the style. Move and remove return false for a missing name.
Success returns true. Invalid rooms, areas or limits return nil and a message.
Malformed positions, lists and options raise errors.

Names take 1–128 bytes. Colors take RGB or RGBA bytes. Markers default to
gold with size 0.5 map units (0.1–3) and no label (up to 64 characters).
Paths default to mint with width 3 CSS pixels (1–20). Use at most 1,000
markers and 100 paths, each with 1–1,000 room IDs and 10,000 IDs combined.
These overlays live with the profile's map menus, survive map replacement
and clear on profile reload. Map files do not store them.

## Custom exit lines

The local sidebar and embedded 2D map display custom lines from a loaded
map or Lua. For an existing east exit on floor 0, the following path goes
through a bend and ends with an arrow.

```lua
addCustomLine(1, {{1, 1.5, 0}, {2, 0, 0}}, "east", "dash dot line", {70, 200, 235}, true)
```

Points use absolute map coordinates. The client starts at the source
room and draws solid, dashed, dotted, dash-dot and dash-dot-dot strokes.
A custom line replaces the straight connection between those rooms.
Removing the custom line restores the default stroke. Secondary maps
and the perspective view draw custom lines too. Walking and room hit testing
are unchanged.

Both endpoints must be visible on the current floor. The client examines
up to 128 lines per source room and draws at most 128 paths with 2,048
points in total including origins. It skips a path if it has over 128
supplied points, extends more than 64 units along either axis from its
source, or cannot fit in the remaining budget.
