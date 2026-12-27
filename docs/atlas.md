# Explore areas and rooms

Choose **Explore** under the map while connected and standing in a known
room. A gold ring shows your location and a green ring marks your
selection. Squares use the environment color. An orange border means the room
is locked for routing.

- Leave the top field blank and choose **Find** to list areas with visible
  rooms. Enter a name or ID to search both rooms and areas, then select
  a match. An exact room ID takes priority. The area overview starts on
  the first visible floor by room ID. A specific room opens centered.
- A **Preview** heading indicates a different area. Your character stays
  in place. Choose **Player** to return to the original area. Label edits
  are available only in the player's area.
- Drag the map or focus it and press the arrow keys. Roll the mouse wheel
  over a location to zoom there, or use the plus and minus keys. **Fit
  floor** or Home restores the overview, including custom exit bends.
- Use the floor selector to change altitude. **Player** returns to your
  location. These actions only change the view.
- **Back** and **Forward** retrace the last 64 room and floor views,
  including exits to other areas. They restore your pan and zoom if the
  destination still occupies the same coordinates. Choosing a different
  destination after going back clears the forward list. These controls
  send no movement commands. Close the atlas to clear the history.
- Select a square or list entry to inspect its coordinates, environment,
  weight and directional exits. Follow an exit button to inspect its
  destination, including on another floor or in another area.
- Search by name or room ID across all loaded floors. Press Enter to go
  to the first match. The list shows the first 200 matches plus the
  selected room and exact ID when applicable.
- Choose **3D** to see every floor at once. The selected floor keeps its
  colors and the others fade. Arrow keys pan, and Shift with arrow keys
  orbits. You can also drag to orbit, Shift-drag or right-drag to pan,
  and roll the mouse wheel to zoom. Click a room to select it. **Fit
  floor** or Home frames the selected floor. Plus, minus and **Player**
  move the 3D camera. Custom exit paths and text labels lie flat on
  their floor. A path between floors leaves its stairs in place. Picture
  and temporary labels are left out. Editing a label or a path returns to
  the 2D map. If WebGL2 is unavailable or lost, the atlas returns to 2D.
  Packages can restyle the rooms, see [Looks](views.md#looks-for-the-3d-view).
- Choose **Preview route** for an unlocked destination. The host checks
  your position, area membership, exit revision and displayed destination
  details before planning. Reviewing a route sends no movement commands.
  Start walking separately in the sidebar.

The view loads on demand. The atlas resolves connections once per floor
and skips drawing rooms and exits outside the view while panning
or zooming. Long connections that cross the view remain visible even when
both rooms are off screen. Custom paths include all bends when checking
visibility, and keep their dash spacing as you pan. Use **Refresh** to see changes made by scripts.
Moving to another room, changing profiles or entering a password prompt
closes the view.

Map searches return up to 200 matches, examining at most 4,096 areas
and 65,536 room entries. Use a room ID for a direct lookup beyond those
limits. Each area view includes up to 8,192 visible rooms, examining at
most 65,536 area entries. The player (if present) and focused destination
are always included. A partial area indicator appears
when a limit is reached. Names are clipped to 120 characters. The overview
draws standard connections between visible rooms on the same floor.
The details show standard exits to visible rooms in any area. Special
commands and exits to hidden rooms are omitted.

## Draw an exit line

In the player's area, select a room and choose **Line** beside a
directional exit to a different room on the same floor. Choose a color,
stroke pattern and optional arrowhead. Click the map to insert bends
before the endpoint. **Undo bend** removes the most recent bend.
**Straight to destination** replaces all points with the destination.
Choose **Apply line** to change the drawing or **Cancel** to discard it.

**Remove line** asks for confirmation. Removing the line leaves the
exit and its travel settings intact. The reverse direction has its own
style. [Room undo](map-tools.md#undo-a-room-edit) covers the last
applied edit on supported maps. If the connection uses a **Map file**,
save a map copy to keep changes. Otherwise Mist
[saves them automatically](map-tools.md#keeping-the-map-between-sessions).

The editor checks the room pair, exit revision and previous stroke
again on apply. It accepts opaque paths with 1–128 points and coordinates
within ±1,000,000. If any surveyed path exceeds these limits or all
paths together exceed 8,192 points including origins, the atlas falls
back to straight lines and disables editing. Scripts can hide the editor
through `setExits`, `customLine` or `createCustomLine` menu restrictions.

## Place text labels

Choose **Labels** and select **New text label** or an existing entry.
Enter the text, then click the map to place its upper left corner. Drag
to pan. You can also enter X, Y and floor values directly. A green
rectangle previews the placement on the chosen floor. Adjust point size,
text and fill colors, fill opacity, layering and scaling before choosing
**Apply label**. Choose **Labels** again to leave without applying.

To remove an entry, select it, choose **Delete label** and confirm the
label number. If a script changed that entry, refresh and check it again.
Changes affect the loaded map and are visible to Lua. If the
connection uses a **Map file**, use [Save map copy](map-tools.md#save-a-map)
to keep them.

The editor accepts up to 256 characters across eight lines, 1–100 points
and coordinates between −1,000,000 and 1,000,000. It skips temporary,
image and unsupported labels. Creation stops at 512 total labels per
area. The editor is unavailable for larger areas by label count and
when scripts hide the built-in `createLabel` action.

## Repair a floor layout

Choose an anchor room in your current area, then **Preview layout repair**.
The preview follows compass exits on the anchor's floor, giving two-way
connections priority over one-way links. Each step is one grid square.
The anchor, player, locked rooms and rooms with custom exit lines stay
fixed. The planner skips hidden rooms, occupied destinations and conflicting
moves. It stops at 256 proposals and is available in areas with up to
65,536 rooms when the game UI allows coordinate edits.

Review the old and proposed coordinates. Only checked rooms move. Leave
any positions you placed by hand unchecked. The proposal is computed once,
so moving only part of a chain may leave a longer connection. No exits,
labels or game commands change. **Undo layout repair** restores the last
batch in memory while the floor and exits remain unchanged. Refresh after
script edits. If the connection uses a **Map file**, save a map copy to
keep your layout.
