# Legacy toolbar buttons

To make buttons without a script, use **Buttons** in the
[automation editor](automation-editor.md#buttons). This page covers Lua and
Mudlet packages.

Create a toolbar and buttons in a trusted startup script. Each profile has
its own controls in the browser and desktop console.

```lua
local bar = assert(tempButtonToolbar("Travel", 0, 0))
local look = assert(tempButton("Travel", "Look", 0))
setButtonStyleSheet("Look", "QPushButton { color: #fedcba; }")
registerAnonymousEventHandler("sysButtonClicked", function(_, id, name)
  if id == look then send("look", false) end
end)
```

- `tempButtonToolbar(name, location, orientation)` creates a toolbar.
  Locations 0, 1 and 2 dock at the top, left and right. Location 3 places
  an overlay at the top right. A nonzero orientation stacks buttons vertically.
- `tempButton(toolbarName, text, orientation)` creates a momentary button.
  Nonzero orientation rotates the text. Both constructors return numeric IDs.
  Choose a unique name. Temporary controls last until the profile closes.
- `showToolBar(name)` and `hideToolBar(name)` apply to docked toolbars.
  On a bar from the editor they turn the bar on or off and the profile keeps it.
  `setButtonStyleSheet(name, css)` supports the same restricted base styles
  as labels, including text and background colors. On a button from the
  editor the profile keeps the new style.
- `sysButtonClicked` is a client extension. It receives the ID and name
  after the button command and script run. The host ignores clicks while
  disconnected, during hidden input and after the toolbar is hidden.

## Imported push-down buttons

Each active top-level XML `ActionGroup` creates a toolbar. Choose a nested
group to open its menu. Expand subgroups to find commands, then choose
an `Action` to close the menu and run it. Escape or a click outside closes
the menu without running a command. Only leaf actions execute scripts or
send commands. Inactive groups and their descendants are skipped.

Push-down buttons toggle between their down and up commands.
Commands run through aliases before the button script. `getButtonState()`
reports the most recent press as 2 for down and 1 for up or momentary.

Use `getButtonState(nameOrId)` to read a push-down button's boolean state.
`setButtonState(nameOrId, checked)` returns whether the value changed, without
running its command or script. Both forms with a target reject momentary
buttons. Use the item type `"button"` with `findItems`, `ancestors`,
`exists` and `isActive`.

Each profile supports 512 controls, including toolbars. Names are limited to
256 UTF-8 bytes and style sheets to 4096 bytes. XML actions support up to
64 levels below the toolbar. A bar keeps its rows or columns, up to 99, and a
button its text direction. Icon files, custom positions and detachable Qt
windows are unavailable.
Uninstalling a package removes its imported toolbars. For extension menu
commands, see [command actions](toolbar.md).
