# Map repair and image export

Call `auditAreas()` after importing inconsistent room data. It runs the map
audit, repairs invalid IDs and exits, updates player and view references
when IDs change, and rebuilds area membership, bounds and the routing
graph's indexes. Routes are recalculated on demand. It returns no Lua
values and leaves pending edits and queued events in place.

When an explicit binary or JSON map load needs repairs, Mist writes a
report to `log/errors.txt` in the profile and prints its title. The report
groups map, area and room issues. A log failure leaves a loaded map intact.

Lua image labels accept bounded static PNGs and literal XPM3 rows with
hexadecimal RGB or transparent colours. Mist scales the image at creation
to the requested zoom, with limits of 4096 pixels per side, 4,194,304
pixels overall and 2 MiB for the encoded PNG.

## Export PNG maps

```lua
-- Use the player's area and floor.
local ok, reason = exportAreaImage(nil, "here.png")
if not ok then echo(reason .. "\n") end

-- Export one floor of area 12, then all its visible floors.
assert(exportAreaImage(12, "basement.png", -1))
assert(exportAreaImage(12, "harbor.png", true))
```

The third argument accepts an integer floor or `true`. Omitting it selects
the player's floor, falling back to zero when no player room is known.
Pass an explicit area ID when there is no player room. An unknown area,
an unavailable default area or a `false` floor returns `nil, reason`.
Validation failures return `false, reason`. An accepted export returns `true`.
A filesystem error during a save appears on the console as `Failed to save
image to` followed by the path and reason. Without a console, the function
returns `false, reason` for that error as well.

The exporter runs synchronously without an open map window. Choose an
existing directory. Relative paths use the process working directory.
One floor uses the supplied filename. With `true`, each floor gets its own
file, such as `harbor_level_-1.png` and `harbor_level_0.png`. PNG is the
only format and the default if the suffix is omitted. Existing writable
regular files are replaced. Symlink targets are refused. All images are
staged before publication, so rendering errors leave old files intact.
Each file is renamed separately, so a failure during renaming can leave
some floors updated.

All floors share bounds. The diagram shows visible rooms with environment
colors, IDs where space permits, ordinary connections, directional stubs
and up/down markers. Gold outlines the player and orange indicates locks.
The image includes labels stored as pictures, but omits other labels, symbols, custom
paths, special exits and Qt styling. If the pictures exceed the drawing
budget, the console says how many were left out.
Exports require at least one visible room on the requested floors. Limits
are 128 floors, 8,192 pixels per side, 16,777,216 pixels per image and
33,554,432 pixels per export. Excessive overlapping geometry can also
exceed the drawing budget.
