# Geyser user windows

Desktop and browser sessions display user windows inside the console workspace.
Each window has its own scrollback and can contain labels, gauges, mini
consoles, scroll boxes, links and command fields. The command line on the
window itself is optional. In a trusted startup script, try the following.

```lua
local deck = Geyser.UserWindow:new{
  name = "deck", titleText = "Ship status", width = 320, height = 180,
  x = 15, y = 18
}
echoUserWindow("deck", "Ready for orders.\n")
local cargo = Geyser.Label:new({
  name = "cargo", x = 8, y = 45, width = "50%", height = 26
}, deck)
cargo:echo("Cargo")
cargo:setClickCallback(function() send("inventory") end)
enableCommandLine("deck")
setCmdLinePlaceholder("deck", "Crew chat")
setCmdLineAction("deck", function(line) send("say " .. line) end)
```

Drag the title to move the window. Use the lower right corner to resize
a floating window. The menu docks it at an edge or returns it to floating
mode. With auto-dock enabled, dropping the title within 12 pixels of an
edge docks it there. Windows sharing an edge split the available space
equally. The central console and percentage-sized children resize with
their containers. The close button hides the window and its children.
Choose **Window → Dockable script windows** and pick the title to reopen a closed
window or switch to its tab. This also leaves **Console only** mode.
Hover over a title to see its Lua name. Scripts can still call
`showWindow("deck")`. If the list is empty, check **Log → Show errors**
and the script’s startup alias. Labels and mini consoles drawn directly
on the main console have their own package controls.

## Move a window out of the game

Choose **Move to its own window** in the window's docking menu or next to its
name under **Window → Dockable script windows**. The window becomes a real desktop window that you can put on a second monitor. Labels,
gauges, links and command lines keep working in it, and so do your own keys.
[Map views](views.md#secondary-map-views) can move out in the same way.

Choose **Bring back**, or close the desktop window, to return it to its old place.
Its text and scroll position stay as they are.

- Only you can move a window out. A script cannot, whatever it passes to
  `openUserWindow`. Up to eight windows of one game can be separate at a time.
- The profile remembers which windows are separate, and where. The desktop app
  opens them again when the script creates them. A window whose monitor is
  gone opens on a screen that is there.
- In a browser, choose **Window → Reopen separate windows** after a restart. The
  browser must allow pop-ups for the page. If it does not, M\*st says so.
- While a window is separate, its size is the size of the desktop window. Scripts
  get the usual `sysUserWindowResizeEvent`, and a size they set waits
  until the window comes back.
- Hiding the window from a script closes the desktop window. Showing it
  opens it again.
- Closing the game closes its separate windows. Reloading the page or resetting
  the profile closes them too. They then open again as after a restart.
- Search, settings and other dialogs open in the game's own window.
- **Always on top** applies to the game's window only.

## Set a precise position and size

Choose **Move…** in the window’s docking menu. Enter the left and top
offsets and outer width and height in pixels. **Center** keeps the size
and adjusts the offsets. **Fit workspace** fills the available area.
**Apply** or Enter makes the window float with the chosen dimensions.
Cancel or Escape leaves the original placement intact. The title bar
adds 30 pixels to the height reported by `getUserWindowSize`.

## Resize a dock

Drag the divider between a dock and the main console. Releasing the
pointer changes the size of all windows along that edge together. Lua
gets the final size so scripts can lay out their controls once per drag.

For keyboard control, Tab to the divider and use the arrow keys to move
it in 10-pixel steps. Home and End choose the smallest and largest sizes.
Double-click the divider or press Enter to restore automatic sizing.

The four edges remember their sizes separately, for each profile, also after
a restart. They are kept in `own-windows.json`.
The workspace limits how much space docks can take, especially with
windows on opposite edges.

## Group windows into tabs

Dock two or more windows on the same edge, then choose **Tabs** above
the group. Click a title to switch windows. With a tab focused, use Left
or Right to cycle, or Home and End to jump to the first or last tab.
Choose **Split** to see all windows on that edge together again.

Each edge has its own mode and selection in the current webview. Switching
tabs keeps unsent drafts and lets Lua continue updating the other windows.
Inactive tabs still count as visible to Lua. Closing or moving the selected
window reveals a remaining tab. A single window uses the full edge with
no tab strip. Reloading the webview returns to split mode.

## Lua state and persistence

- `windowVisible(name)` checks the visibility of the item and its parents.
  `getUserWindowTitle`, `getUserWindowStyleSheet` and `getLabelText` read
  the current model values.
- `echoUserWindow`, `clearUserWindow` and `closeUserWindow` append to,
  clear or hide a window. Hiding a panel preserves console text but
  discards unsent keyboard input.
- Call `saveWindowLayout()` to save user window geometry and docking sides
  in the profile's `window-layout.json`. Use `loadWindowLayout()` to restore
  existing windows. When opening a user window, set `restoreLayout=true`
  in its Geyser constructor to pick up saved geometry. A script must still
  create the windows and their contents. Neither text nor commands are saved.
- Geometry changes raise `sysUserWindowResizeEvent` when the content
  dimensions change. Window resizing uses pixels and excludes the title bar.

## Limits

The layout file is specific to this client and limited to 1 MiB. It keeps the
place inside the game. Separate windows are remembered in `own-windows.json`
next to it, without a call from a script. It does not import Qt state. Window consoles
use the same capture limits as mini consoles, including the latest 64 rows,
and share the widget tree limit. Multiple windows on the same edge can
be cramped on small screens.

After building the console, run `CHROMIUM=/path/to/chromium node ui/window-test.mjs`
and `node ui/own-window-test.mjs`. `node ui/map-window-test.mjs` checks the map in these windows.
Set `MUD_CLIENT` when the executable is outside the default target directory.

### TideglassUI settings and colour picker

With a built console and Chromium, run these checks against trusted copies.
Each run uses a fresh temporary profile and a loopback server.

```sh
TIDEGLASS_UI_PACKAGE=/path/to/TideglassUI.mpackage node ui/tideglass-test.mjs
TIDEGLASS_UI_PACKAGE=/path/to/TideglassUI-settings-fixed.mpackage node ui/tideglass-test.mjs
```

In Mist the original archive times out after 90 seconds at
`ui/tideglass-test.mjs:49`, waiting for `TacticalUI.settings_theme1` to
become visible. The settings-fixed archive passes picker drag and theme
persistence across restart. The archives also differ in preference defaults.
The theme is saved over a settings file that the package ships. Mist keeps
that copy in the profile folder (see [runtime packages](runtime-packages.md)).

The original package leaves the theme button's parent explicitly hidden.

1. `custom/bootstrap.lua:41` starts the minimal waves layout. With settings
   closed, `custom/minimal-waves.lua:207–210` calls `:hide()` on registered
   widgets including `settings_pager_content`. This is the `P.content` label
   inside the scroll box. The pager reparents the theme buttons into that
   label (`custom/settings.lua:421–447`).
2. Clicking `settings_open` toggles `U.settingsOpen` and calls `U.layout()`
   (`custom/settings.lua:81`). The responsive layout dispatches to
   `P.layout` (`custom/responsive.lua:31–32`). It shows the frame, scroll
   box and individual theme buttons, but only moves and resizes `P.content`
   (`custom/settings.lua:477–503`).
3. The fixed package calls `P.content:show()` immediately after
   `P.scroll:show()`. It also exempts the colour picker widgets from the
   hide loop while settings are open and explicitly shows the picker
   children in `custom/colour-picker.lua`.

This is a package visibility issue under Mudlet's Geyser rules. Mist loads
byte-identical copies of Mudlet `e78d575`'s `GeyserLabel.lua:1564–1590`
and `GeyserContainer.lua:155–196`. A label delegates to the container
implementation. Showing a parent calls `:show(true)` on its children, which
clears only `auto_hidden`. An explicit `:hide()` sets `hidden`, and a button's
own `:show()` returns before displaying it while its container stays hidden.
The Mudlet comparison is based on source inspection. Only Mist ran the
browser checks.

## Moving an active field

A script can use `setWindow` to move a mini console between a visible
user window and the main surface. The active field keeps keyboard focus,
its draft and the selection direction when it moves or changes stacking
order. Scripted edits still apply. Hiding or closing a window can remove
its fields, and hidden input clears drafts.

## Widget deletion events

Deleting a widget raises an event with its Lua name. Handlers can look up
other windows, delete a sibling, or immediately reuse the deleted name.

| Lua call | Event |
| --- | --- |
| `deleteLabel` | `sysLabelDeleted` |
| `deleteMiniConsole` | `sysMiniConsoleDeleted` |
| `deleteScrollBox` | `sysScrollBoxDeleted` |
| `deleteCommandLine` | `sysCommandLineDeleted` |
| `deleteTextEdit` | `sysTextEditDeleted` |

`deleteMiniConsole` also accepts user windows and hidden buffers.
A failed deletion returns `false` and a message. Hiding a widget or
closing a panel preserves the widget and does not raise a deletion event.
Deleting a scroll box or user window also releases its native descendants.
Move any children you want to keep with `setWindow` first. M*st cleans
up the subtree immediately, before dispatching the event for the explicitly
deleted widget. Qt can delay descendant cleanup until its next event loop.
If the subtree hosted the main command line, it returns to the footer and
`sysMainCommandLineMoved` fires before the deletion event.
