# Explore areas and rooms

Choose **Explore** under the map while connected and standing in a known room. A gold ring
shows where you are and a green ring marks your selection. Squares use the environment
color. An orange border means the room is locked for routing.

## Find a room or area

- Leave the top field blank and choose **Find** to list areas with visible rooms. Enter a
  name or ID to search both rooms and areas, then select a match. An exact room ID comes
  first. An area opens on the first visible floor by room ID, and a specific room opens
  centered.
- Searching by name or room ID covers all loaded floors. Enter goes to the first match.
  The list shows the first 200, plus the selected room and exact ID when applicable.
- Select a square or list entry to see its coordinates, environment, weight and
  directional exits. An exit button shows its destination, including on another floor or
  in another area.
- A **Preview** heading means you're looking at a different area. Your character stays in
  place. You can edit labels only in the area you're in.

## Move around the map

None of these controls send movement commands.

- Drag the map, or focus it and press the arrow keys. Roll the mouse wheel over a location
  to zoom there, or use the plus and minus keys. **Fit floor** or Home shows the whole
  floor again, including custom exit bends.
- The floor selector changes altitude. **Player** returns to your area and location.
- **Back** and **Forward** go through the last 64 room and floor views, including exits to
  other areas. They restore your pan and zoom if the destination still has the same
  coordinates. Choosing a different destination after going back clears the forward list,
  and closing the atlas clears the history.
- **3D** shows every floor at once, see [3D view](#3d-view).
- **Refresh** shows changes made by scripts.

Moving to another room, changing profiles or entering a password prompt closes the view.

## Preview a route

Choose **Preview route** for an unlocked destination. M\*st first checks your position,
area membership, exit revision and the displayed destination details. This sends no
movement commands. Start walking separately in the sidebar.

## 3D view

The selected floor keeps its colors and the others fade. Drag or press Shift with the
arrow keys to orbit. Shift-drag, right-drag or the arrow keys pan. Roll the mouse wheel to
zoom. Click a room to select it. **Fit floor** or Home frames the selected floor. Plus,
minus and **Player** move the 3D camera.

Custom exit paths and text labels lie flat on their floor. A path between floors leaves
its stairs in place. Picture and temporary labels are left out. Editing a label or a path
returns to the 2D map, and so does WebGL2 being unavailable or lost. Packages can restyle
the rooms, see [Looks](views.md#looks-for-the-3d-view).

## Limits

Map searches return up to 200 matches and look at no more than 4,096 areas and 65,536 room
entries. Use a room ID to find a room beyond those limits. Each area view includes up to
8,192 visible rooms and looks at no more than 65,536 area entries. Your room, if present,
and the focused destination are always included. A partial area indicator appears when a
limit is reached.

Names are cut at 120 characters. The overview draws standard connections between visible
rooms on the same floor. The details show standard exits to visible rooms in any area.
Special commands and exits to hidden rooms are left out.

The view loads on demand and works out connections once per floor. While panning or
zooming, it skips rooms and exits outside the view. Long connections that cross it stay
visible even when both rooms are off screen. For custom paths all bends count, and dash
spacing stays the same as you pan.

## Draw an exit line

1. In the area you're in, select a room and choose **Line** beside a directional exit to a
   different room on the same floor.
2. Choose a color, stroke pattern and optional arrowhead.
3. Click the map to add bends before the endpoint. **Undo bend** removes the most recent
   one. **Straight to destination** replaces all points with the destination.
4. Choose **Apply line** to change the drawing or **Cancel** to discard it.

**Remove line** asks for confirmation. The exit and its travel settings stay. The reverse
direction has its own style. [Room undo](map-tools.md#undo-a-room-edit) covers the last
applied edit on supported maps. If the connection uses a **Map file**, save a map copy to
keep changes. Otherwise Mist [saves them
automatically](map-tools.md#keeping-the-map-between-sessions).

When you apply, the editor checks the room pair, exit revision and previous stroke again.
It accepts opaque paths with 1–128 points and coordinates within ±1,000,000. If any
surveyed path exceeds these limits or all paths together exceed 8,192 points including
origins, the atlas draws straight lines and turns off editing. Scripts can hide the editor
through `setExits`, `customLine` or `createCustomLine` menu restrictions.

## Place text labels

1. Choose **Labels** and select **New text label** or an existing entry.
2. Enter the text, then click the map to place its upper left corner, or enter X, Y and
   floor values. Drag to pan. A green rectangle previews the placement on the chosen
   floor.
3. Adjust point size, text and fill colors, fill opacity, layering and scaling.
4. Choose **Apply label**, or choose **Labels** again to leave without applying.

To remove an entry, select it, choose **Delete label** and confirm the label number. If a
script changed that entry, refresh and check it again.

Changes affect the loaded map and are visible to Lua. If the connection uses a **Map
file**, use [Save map copy](map-tools.md#save-a-map) to keep them.

A label can have up to 256 characters across eight lines, 1–100 points and coordinates
between −1,000,000 and 1,000,000. The editor skips temporary, image and unsupported
labels. You can't add labels once an area has 512 in total. The editor is unavailable for
areas with more, and when scripts hide the built-in `createLabel` action.

## Repair a floor layout

Choose an anchor room in your current area, then **Preview layout repair**. The preview
follows compass exits on the anchor's floor and puts each room one grid square further.
Two-way connections come before one-way links.

Review the old and proposed coordinates. Only checked rooms move, so leave any positions
you placed by hand unchecked. The proposal is computed once, so moving only part of a
chain may leave a longer connection. No exits, labels or game commands change.

The anchor, player, locked rooms and rooms with custom exit lines stay fixed. Hidden
rooms, occupied destinations and conflicting moves are skipped. The preview stops at 256
proposals. It is available in areas with up to 65,536 rooms when the game UI allows
coordinate edits.

**Undo layout repair** restores the last batch in memory while the floor and exits remain
unchanged. Refresh after script edits. If the connection uses a **Map file**, save a map
copy to keep your layout.
