# Area graph and route preview

Open **Areas** beside the room search box. The selected area has an outlined
button. Lines show connections in either direction. Thicker lines represent
more exits, including special exits. Select a nearby area to see its rooms.
**My area** returns to the player's area. Choose a room to preview the route.
Only **Start walk** starts sending directions.

The diagram is a snapshot taken when you open it, select an area or change
pages. It includes up to 64 areas, preferring neighbours of the selected area,
and up to 256 links, preferring links incident to the selection. Areas with
identical or widely spaced coordinates are separated on a compact grid.
Destinations appear in room ID order, 40 per page, excluding hidden and locked
rooms. For areas outside this view use the ordinary room search by area name.
A connection on this graph can be one-way or locked. The route planner checks
the actual path when you choose a destination.

## Lua

`getAreaGraph()` returns the full graph. The `areas` table is keyed by area
ID. Each entry has `name`, `rooms` (count), `radius`, `x`, `y` and `pinned`.
The empty default area is omitted. The `links` array contains one record per
pair, with `from` (smaller ID), `to` (larger ID) and `exits` (count across
both directions).

```lua
local graph = getAreaGraph()
for _, edge in ipairs(graph.links) do
  echo(graph.areas[edge.from].name .. " ↔ " .. graph.areas[edge.to].name .. "\n")
end
```

`setAreaGraphPosition(id, x, y)` pins an area. Coordinates must be finite and
within ±10^15. `resetAreaGraphLayout(true)` retains pins while recalculating
other positions. Omit the argument or pass false to release pins as well.

Lua stores coordinates in the map user data key `system.areaGraphLayout`.
Generating a new layout marks the map as changed. Opening the browser alone
does not change map data. Automatic positions follow a breadth-first traversal
of each component on a grid, so generated positions can differ from Mudlet's.
