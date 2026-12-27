# Keyboard shortcuts

The browser and desktop console handle shortcuts in the main command line and when the page body has focus. Other input fields, including package editors, keep their own key handling. Shortcuts are suspended during password entry and while disconnected, except the menu shortcuts such as **Alt+R** for Reconnect.

Pass a trusted file with `--script` to try these bindings.

```lua
local key, mod = mudlet.key, mudlet.keymodifier
local scout = tempKey(key.F2, function() send("look") end)
tempKey(mod.Control + mod.Shift, key.J, function()
  if holdingModifiers(mod.Control + mod.Shift) then send("jump") end
end)

if exists("Navigation", "keybind") == 0 then
  assert(permGroup("Navigation", "key"))
  permKey("North", "Navigation", mod.Keypad, key["8"], [[send("north")]])
end
local code, modifiers = getKeyCode("North")
disableKey("Navigation")
enableKey("Navigation")
killKey(scout)
```

- `tempKey([modifiers,] code, action)` accepts a function or Lua source. It returns the temporary ID. Use that ID to remove the binding with `killKey`.
- `permKey(name, parent, [modifiers,] code, source)` accepts Lua source. Use an empty parent for a top-level shortcut. `--automation PATH` saves named definitions and group states. Saveable groups must themselves be named Lua definitions.
- `enableKey` and `disableKey` affect all bindings with the given name. `getKeyCode` accepts an ID or name. `exists` and `isActive` use the type `"keybind"`. Pass `true` as the third argument of `isActive` to check ancestors.
- Trusted package XML imports active keys and their group paths. A key's command runs before its Lua script. Reload the package to restore these shortcuts.

## Dispatch limits

The first active binding in tree order wins. The console advertises up to 4,096 distinct key combinations. Each shortcut request carries a binding ID, key code and exact modifier mask. Rust checks this combination against current registrations before dispatch. Unbound keystrokes stay in the browser until a command is submitted.

The UI uses logical printable characters, F1 through F35, common navigation and editing keys, and Shift, Control, Alt, Meta and Keypad. Keyboard layouts, OS shortcuts and browser-reserved keys affect which events reach the page. IME composition is ignored. Modifier-only and GroupSwitch bindings are unsupported. `holdingModifiers` compares the mask for the current key dispatch and sees zero outside it. The line-oriented terminal client does not receive key events.
