# Geyser multiline editors

Use `Geyser.TextEdit` to add a plain-text scratchpad to the main window, a
scroll box or a user window. Enter inserts a newline. By default Tab inserts
a tab and Shift+Tab moves focus back. Call `setTabMovesFocus(true)` to use Tab
for forward keyboard navigation.

```lua
local notes = Geyser.TextEdit:new {
  name = "notes", x = 20, y = 20, width = 320, height = 140
}
notes:setPlaceholder("Captain's log")
notes:setFont("monospace")
notes:setFontSize(12)
notes:setStyleSheet("color: #e2ebf0; background-color: #162430;")
notes:setTabMovesFocus(true)

local count = Geyser.Label:new {
  name = "count", x = 20, y = 168, width = 200, height = 26
}
count:echo("Count bytes")
count:setClickCallback(function()
  count:echo(#notes:getText() .. " bytes")
end)
setLabelLiveRegion("count", "polite")
```

The underlying Lua functions are `createTextEdit`, `deleteTextEdit`,
`getTextEditText`, `setTextEditText`, `clearTextEdit`, `setTextEditReadOnly`,
`setTextEditPlaceholder`, `setTextEditTabMovesFocus`, `setTextEditFont`,
`setTextEditFontSize` and `setTextEditStyleSheet`. The browser uses installed
fonts and the same limited style rules as labels. Read-only editors still
accept scripted updates. Script writes and read-only changes invalidate
pending user edits.

Treat edits as shared session data. Scripts and other connected views can
read them. Avoid secrets. Typing updates the Lua widget without adding a
command to history or sending a line to the MUD. Saving notes across sessions
requires a script. The browser limits each editor to 8192 UTF-8 bytes,
excludes NUL characters and hides the field when its complete value cannot
fit the widget snapshot. Fields are also hidden during password entry and
while disconnected.

## Label accessibility

`getLabelAccessibleName`, `getLabelAccessibleRole`, `getLabelToolTip` and
`getLabelLiveRegion` report label state. `setLabelLiveRegion` accepts
`off`, `polite` and `assertive`. A click or release callback normally makes
a label a button. Use `setLabelAccessibleRole` with `text` to suppress this
or an empty string to restore the automatic role.

`setLabelAccessibleValue(name, value, min, max)` clamps the value to the
given range, which defaults to 0 through 100. A label with a value becomes
a progress bar unless it acts as a button. `getLabelAccessibleValue` returns
the value and both bounds, or nil after `clearLabelAccessibleValue`.

## Command line menus and colors

Right-click a command line with registered actions to open its menu.
Use the arrow keys and Enter to choose an action, or Escape to dismiss it.
Shift plus right-click opens the normal menu of a text field instead, which
fields without custom actions always show. In the desktop app that menu only
has what edits text, such as Cut, Copy and Paste.

```lua
setCommandForegroundColor(220, 240, 255)
setCommandBackgroundColor(20, 30, 40, 240)
addCommandLineMenuEvent("Check inventory", "checkBag")
registerAnonymousEventHandler("checkBag", function(event)
  send("inventory", false)
end)

local chat = Geyser.CommandLine:new{name="chat", x=5, y=30, width=180, height=30}
setCommandForegroundColor("chat", 255, 190, 90)
addCommandLineMenuEvent("chat", "Check inventory", "checkBag")
removeCommandLineMenuEvent("Check inventory")  -- leaves the chat action in place
```

Each function accepts an optional command line name first. Colors use RGB
channels from 0 to 255 and optional alpha, default 255. Explicit command
colors take precedence over the field's style sheet. Colors and actions
last for the lifetime of the field in the current session.

Registering an existing label replaces its action. Each field allows 64
items with labels up to 256 UTF-8 bytes and event names up to 512 bytes.
The event receives just its name. Opening the menu does not transmit a
draft or the selected text. Actions are unavailable during hidden input
and while disconnected.

As in Mudlet, `sendCmdLine("draft")` fills the main command line and
selects the text. It does not submit a command. The browser withholds
scripted edits during hidden input and may apply them when ordinary
input resumes.

## Recall in widget command fields

Call `enableCommandLine` with a mini console or user window name to show a
command field along its bottom edge. A mini console keeps the field in
place while its output scrolls. Use `disableCommandLine` to remove it.

```lua
local lookout = Geyser.MiniConsole:new{
  name="lookout", x=10, y=30, width=240, height=120
}
enableCommandLine("lookout")
addCmdLineSuggestion("lookout", "harbour")
setCmdLineAction("lookout", function(text)
  echo("lookout", "Noted " .. text .. "\n")
end)
```

Type `har` and press Tab to complete the suggestion. Press Enter to run
the action. Each attached field and standalone Geyser command line has
its own in-memory history. Up recalls recent submissions and Down returns
to the unfinished draft. A leading space skips history. Empty lines and
consecutive duplicates are skipped too.

History is bounded to 100 entries and 32,768 UTF-16 units per field. Hidden
input, disconnecting, removing a field or hiding its window clears recall
and drafts. Switching dock tabs preserves both. Widget history stays in
the current webview and is separate from saved main console history.
