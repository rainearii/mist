# Mapper information overlays

Use a trusted startup script or package to add lines of text to the sidebar
map and embedded mapper. Each label has one callback. Explicitly enable new
labels after registering them.

```lua
registerMapInfo("Location", function(id, selected, area, displayArea)
  local subject = selected > 0 and "Selection" or "Player"
  local x, y, z = getRoomCoordinates(id)
  return string.format("%s at %d, %d, %d", subject, x, y, z),
         true, false, 122, 226, 211
end)
enableMapInfo("Location")
disableMapInfo("Short")
```

The callback receives the room ID, selection count, room area ID and displayed
area ID. With a selection the room is nearest the selection's centre.
Otherwise it is the player's room. Return text and optional bold, italic,
red, green and blue values. RGB components range from 0 to 255. Missing or
invalid colours use the default. Return an empty string to omit the line.

- `getMapInfo()` returns a table of labels and enabled flags. The built-in
  `Short` line starts enabled. `Full` starts disabled and shows area, room and
  coordinates followed by the area’s X, Y and Z ranges across all floors.
  Y increases northward, as in `getRoomCoordinates`. The ranges update as
  rooms are moved, added or removed. Use `enableMapInfo("Full")` and
  `disableMapInfo("Short")` to switch to the detailed overlay.
- Replacing a label preserves its enabled flag and moves it to the end.
  `disableMapInfo(label)` hides it. `killMapInfo(label)` removes it.
  Enabling, disabling or removing an unknown label returns nil and a message.
- The host evaluates callbacks once per shared graphical update when a
  room is mapped. Avoid sending commands or performing expensive work in
  them. An error skips that line. The client reports up to 17 distinct
  errors per registration.
- Each frame includes up to 32 nonempty entries of 512 characters each.
  The canvas reserves at most its upper 36 percent for text so the player
  stays visible. Its accessible description includes lines that do not fit.
  Registrations and toggles last for the session.
