# Embedded maps

A package can place the nearby map in its own layout with `createMapper`
or Geyser. You can use this map without opening the sidebar. When the
package map is visible, the sidebar keeps route planning, vitals and
movement. Choose **Show second map** for an independent view. **Console
only** hides the package layout and restores the map in an open sidebar.
To leave only the package's map, see
[Using your own map instead](map-tools.md#using-your-own-map-instead).

- `createMapper("deck", x, y, width, height)` puts the map inside the
  [user window](user-windows.md) `deck`. It moves, docks and hides with it.
- The embedded map shares the stacking order of the widgets around it.
  `raiseWindow("mapper")` brings it forward and `lowerWindow("mapper")`
  moves it behind the other widgets. A package can raise a chat console
  over the map, then hide the console to restore map interaction.
- Hover over a room for its name and available action. Click a room with a
  direct, usable exit to take one step through normal aliases. The client
  checks the exit again before sending. A click on any other room
  walks there, one confirmed step at a time, and the sidebar stays as it is.
  Send any command to stop. To review first, choose **Preferences → Mapper →
  Show the route before walking**: the click then opens the route in the
  sidebar and **Start walk** begins it.
- Shift-click rooms to change the shared selection. Right-click to open
  [room tools](map-tools.md). The sidebar's selection mode applies to both maps.
- Drag to pan or focus the map and use the arrow keys. The wheel changes
  the embedded zoom in steps of 25 percentage points between 100% and 250%.
  Home recentres the map and restores the package zoom.
- Each map keeps its own view. Moving to another room recentres both.
  Changing areas or changing the package zoom replaces the local wheel zoom.
  Wheel changes stay in the current console and do not write the profile.

## The map window

`openMapWidget` opens the map in a window of its own, as in Mudlet:

```lua
openMapWidget(500, 60, 300, 240) -- floating: x, y, width, height
openMapWidget("left")            -- docked: left, right, top, bottom or f to float
setMapWindowTitle("Coast")
closeMapWidget()
```

You can drag, resize, dock and close it like a
[script's window](user-windows.md), put it in a tab or move it out of the game.
**Window → Dockable script windows** opens it again after you close it.
`getMapWidgetGeometry` returns where you put it.

A profile has one map of this kind, so `openMapWidget` fails after `createMapper`,
and `createMapper` fails while the map window is open. A script window named
`Map window` takes the map window's place, so give yours another name.
`saveWindowLayout` does not save the place of the map window.

## Limits

Movement is disabled while disconnected, during hidden input or while
a walk is running. The embedded map covers the same nine-by-nine, single-floor
neighbourhood as the sidebar. Use the [atlas](atlas.md) for larger areas.
