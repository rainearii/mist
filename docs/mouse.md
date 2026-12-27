# Console context actions

Right-click the main log, a mini console or a user window's output to
open a script menu. With text selected, Mist's own actions follow the
script's, including **Copy**, **Copy with formatting** and **Copy as HTML**. Arrow keys move between actions. Enter activates the
focused action and Escape or a click elsewhere closes the menu. With no
actions registered and no text selected, a right-click does nothing in the
desktop app. In a browser it opens the browser's menu, as does
Shift-right-click.

```lua
assert(addMouseEvent("inspect", "inspectArea", "Inspect selection", "Report selected rows"))
registerAnonymousEventHandler("inspectArea", function(_, key, window, x1, y1, x2, y2)
  if x1 then
    echo(string.format("%s rows %d through %d\n", window, y1, y2))
  else
    echo("Select text in " .. window .. " first.\n")
  end
end)
```

- `addMouseEvent(key, event, display, tooltip)` returns true. Display
  defaults to the unique key and tooltip defaults to an empty string.
  Keys are sorted lexically. Up to 64 actions can be present. Keys and
  display labels allow 256 UTF-8 bytes each, events 512 and tooltips 1024.
- `getMouseEvents()` returns a fresh table indexed by key. Entries have
  `"event name"`, `"display name"` and `"tooltip text"` fields.
- `removeMouseEvent(key)` returns true. Missing keys and duplicate adds
  return nil and a diagnostic. Replacing an action invalidates old clicks.
- The handler receives the event name, key, console name and four selection
  coordinates. Columns count UTF-16 units, rows count buffer lines. Both
  start at zero and the second endpoint is inclusive. Selection is captured
  when the menu opens. Only coordinates travel to the host.
- Without a selection, all four coordinates are nil. The same applies when
  endpoints fall outside rendered text, on timestamps or in an uncommitted
  prompt. Cross-console selections are unsupported. A changed or trimmed
  row can invalidate the action. Lua's programmatic selection is separate.
- The host suppresses actions while disconnected and during hidden
  input. Mist's Copy items stay.
- Command fields have their own [menu API](editors.md). Scripts can add map
  actions with [`addMapMenu` and `addMapEvent`](map-tools.md).
