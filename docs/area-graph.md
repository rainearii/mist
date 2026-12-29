# Area graph and route preview

Open **Areas** beside the room search box. The selected area has an outlined button. Lines
show connections in either direction, and thicker lines mean more exits, including special
exits. Select a nearby area to see its rooms. **My area** returns to the area you're in.
Choose a room to preview the route. Only **Start walk** starts sending directions.

A connection here can be one-way or locked. The route planner checks the actual path when
you choose a destination.

The diagram updates only when you open it, select an area or change pages. It shows up to
64 areas, neighbours of the selected area first, and up to 256 links, starting with those
of the selected area. Areas with identical or widely spaced coordinates are spread out on
a compact grid. Destinations are listed by room ID, 40 per page, without hidden and locked
rooms. For areas not shown, use the ordinary room search by area name.

## Lua

`getAreaGraph()` returns the full graph. The `areas` table is keyed by area ID. Each entry
has `name`, `rooms` (count), `radius`, `x`, `y` and `pinned`. The empty default area is
omitted. The `links` array contains one record per pair, with `from` (smaller ID), `to`
(larger ID) and `exits` (count across both directions).

```lua
local graph = getAreaGraph()
for _, edge in ipairs(graph.links) do
  echo(graph.areas[edge.from].name .. " ↔ " .. graph.areas[edge.to].name .. "\n")
end
```

`setAreaGraphPosition(id, x, y)` pins an area. Coordinates must be finite and within
±10^15. `resetAreaGraphLayout(true)` retains pins while recalculating other positions.
Omit the argument or pass false to release pins as well.

Lua stores coordinates in the map user data key `system.areaGraphLayout`. Generating a new
layout marks the map as changed. Opening the browser alone does not change map data.
Automatic positions follow a breadth-first traversal of each component on a grid, so
generated positions can differ from Mudlet's.
