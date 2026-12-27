# Extension commands

This page is for scripts. To make button bars without a script, use
**Buttons** in the [automation editor](automation-editor.md#buttons).

Use `addCommand` in a trusted package or startup script to create a button in
the desktop and browser console. A button can also appear under **Extensions**.
A click, menu selection or command shortcut raises `sysCommandClicked` with the
numeric command ID. The handler decides what to do.

```lua
local look = assert(addCommand{
  name = "Look", icon = "◎", tooltip = "Inspect the room",
  menuPath = "Exploration/Room", shortcut = "Ctrl+F3",
})
registerAnonymousEventHandler("sysCommandClicked", function(_, id)
  if id == look then send("look", false) end
end)
```

- Omit `surfaces` for both locations. Use `"toolbar"`, `"menu"`, or a list of
  those names to choose. A shortcut and a slash-separated menu path each
  require menu placement. Invalid requests return nil and a diagnostic.
- `disableCommand(id)` and `enableCommand(id)` update both locations.
  `removeCommand(id)` retires the ID. The host checks that an action is still
  present and enabled before dispatch. It blocks actions during password
  input and disconnection.
- `setCommandChecked(id, false)` makes a button checkable, initially off.
  Each activation toggles it before the handler runs. Set the desired state
  explicitly from Lua to override the toggle.
- `setCommandTooltip(id, text)` and `setCommandIcon(id, glyph)` update
  the label's help text and icon. The browser displays short text icons
  of up to three code points. It never loads an image path for an icon.
- `setCommandPinned(id, true)` orders the command first within its profile.
  Each window belongs to one profile, so pins do not cross profiles.
- `setCommandPulse(id, true, "#ff4444", "#cc0000", 500)` highlights the
  toolbar button. The colors and half-cycle in milliseconds are optional.
  Use three- or six-digit RGB hex or common color names. The renderer
  limits each half-cycle to at least 300 ms and uses a static indicator
  for reduced motion. Call `setCommandPulse(id, false)` to clear it.

## Limits

Commands last for the profile session. Scripts should remove them on package
uninstall. Up to 512 actions may be active at a time, with 1,024 bytes per
string field. The terminal does not render a toolbar.

Shortcuts use one key with optional Ctrl, Shift, Alt and Meta modifiers.
Supported keys include ASCII letters and digits, F1 through F35, Tab, Esc,
Return and Space. Shortcuts work in the main command line and on the page
body. Operating system or browser shortcuts may take precedence. Existing
[Lua key bindings](keys.md) have priority.
