# Console compatibility

## Insert links from a trigger

During a trigger callback, `insertLink` and `insertPopup` leave the main
console cursor in place. To insert two links in reading order at the same
column, insert the rightmost one first or use `moveCursor` between calls.
`selectCaptureGroup` follows the original text as it shifts. If `deleteLine`
removed the last row and the cursor no longer points at text, insertion
returns nil and a message. A rejected link or popup retains no Lua callback.

## Rejoin prose wrapped by the game

If the game breaks long descriptions at a fixed column, use a startup script
to tell the client where the game wraps. For an 80-column game, use

```lua
setConfig("undoServerWrapWidth", 80)
setConfig("undoServerWrap", true)
```

The default is off. The width accepts 20 through 500 UTF-16 units. This
setting changes the text seen by triggers and logs before the console
wraps it to your window. It does not change the replay recording.

The client holds likely prose within 15 columns of the game width for up
to 300 ms per segment. It joins a continuation when its first word would
have been a tight fit or overflowed. Repeated two-word openings, list
markers, deep indentation and sentence endings help prevent false joins.
The client keeps the first segment's timestamp and each character's style.
It limits joined paragraphs to 8,192 units.

Prompts, blank lines, echo-mode changes and disconnects end a paragraph.
Hidden input and `feedTriggers` text bypass joining. Text from an offline
`feedTelnet` call is joined like game text. This is a heuristic.
Disable it for games where triggers depend on exact physical lines.

## Logging a session

A trusted Lua script can start a UTF-8 transcript in the profile's `logs`
directory and retrieve its path. Plain text without timestamps is the
default. To save a styled HTML file with UTC timestamps, set both options
before starting the log.

```lua
setConfig("logInHTML", true)
setConfig("logTimestamps", true)
local ok, message, path, status = startLogging(true)
if ok then
    appendLog("Session started\n")
    echo("Log opened\n")
end
-- Later in the session
startLogging(false)
```

The fourth return value is 1 when started, 0 when stopped, −1 if already
running or −2 if already stopped. Repeated requests return nil as the first
value. An I/O failure stops logging and returns nil and a diagnostic on the
current or next `startLogging` call. Files are exclusively created, with
mode 0600 on Unix. Each start creates a separate file.

The transcript includes committed game lines before wrapping and Lua
trigger edits. Prompt markers add no newline. Main-console `echo`,
`echoLink`, `echoPopup` and explicit `appendLog` writes are included.
`appendLog` supplies its own newlines. Commands shown on the main console
are included. Incomplete lines, input typed during Telnet remote echo, mini
consoles and game lines committed during remote echo are excluded. Concealed game text is masked. Scripts can still
write sensitive data and logs can include private messages. Treat logs as
private.

Both options take effect on the next file. Timestamps prefix committed
game rows, including prompts, in `HH:mm:ss.zzz` format. HTML logs preserve
game colours and text styles. Lua output is escaped plain text, so
`appendLog` cannot insert active markup. To capture timing and replay
incoming game data instead, see [session recording](replay.md).

## Trigger text and cursor movement

The global `line` holds the incoming game text for a trigger pass. Moving
the cursor, replacing selected text or clearing the console leaves that
snapshot intact. A nested `feedTriggers` call gives inner triggers their
own line and restores the outer value on return.

`getCurrentLine()`, `selectString` and `selectSection` use the editing
cursor. Ordinary `selectCaptureGroup` applies the captured UTF-16 columns
to the row under that cursor. Move back to the original row first if you
want to edit the matching text. Delayed filtered triggers can select a
capture from an earlier retained row.

`isPrompt()` normally reports the row under the cursor. If a prompt
trigger clears the console, it can still check the original prompt flag
during that pass. The empty row left behind is not itself a prompt.

## Lua functions

- `createBuffer(name)` creates a hidden console. `pasteWindow(name)` inserts
  a selection copied via the profile's clipboard at the destination cursor.
- `setConsoleBufferSize([name,] lines, batch [, maximum])` and
  `getConsoleBufferSize([name])` use the Rust buffer limits. The main
  console maximum is ten million lines. Resizing does not preallocate them.
- `getColumnCount` and `getRowCount` use the host's reported main grid,
  initially 80 by 24. Named windows and `getMainConsoleWidth` use the
  same 96 dpi monospace estimate as `calcFontSize`.
- `getBackgroundColor` reads the window colour. `getFgColor` and
  `getBgColor` read the first selected cell. `isAnsiFgColor` and
  `isAnsiBgColor` use Mudlet's default colour 0 followed by bright
  and ordinary pairs 1 through 16. `isPrompt()` reads the cursor row.
- `getTimestamp([name,] line)` and `getTime()` use local time, as in
  Mudlet. Saved logs keep UTC stamps and file names. `getTime()`
  returns a table by default. `getTime(true)` returns a string.
  Custom formats accept numeric year, month, day, 24-hour, minute,
  second and millisecond tokens and quoted literal text. Localized names
  and time zones are unavailable.

## Incoming OSC 8 links

Click a marked label in the main graphical console to review the full
address and origin. No request goes to that site on receipt or review.
You can copy the address. Standalone browsers also offer opening a new
tab after review. See [website addresses](telnet.md#review-website-addresses)
for the limits shared with MXP.

A game can style a link with `config=` JSON in the OSC 8 address: colours,
underline, bold, a tooltip, a hover look, a spoiler and timed or event-based
hiding. A spoiler shows blank text until you activate it. Commands a link
suggests open the same review as
[MXP suggestions](telnet.md#review-commands-suggested-by-the-game). A menu can
give each choice a name, shown beside the exact command, and can offer web
addresses, which open the address review. A game can also mark links as
choices in a group: the one you use shows as selected. Styling
changes the display only. Triggers and logs see the text the game sent.

A `file://` address is a file of the game, never one on your computer. It is a link only while the game
offers its files, and opens in the [Files window](files.md).

## Copy formatted console text

Select text in the main console or a mini console and right-click. This also
works while disconnected and in replays. **Copy** puts plain text on the
clipboard. **Copy with formatting** offers both HTML and plain text to the
destination application when the browser supports rich clipboard writes.
**Copy as HTML** copies the HTML source as text for pasting into an editor.

The formatted options preserve row breaks, colours, bold, italic,
underlining and strikethrough. They omit link destinations, commands,
tooltips and script callbacks. The client builds the HTML from selected
text without copying the live console markup. Only plain copy is offered
for selections beyond 65,536 UTF-16 units or 2,048 text runs, or if the
browser's selection differs from the rendered text. In a browser, hold
Shift while right-clicking for its own menu.

Selected text elsewhere, such as in a dialog, help or the Connections
window, has a menu with **Copy** only.
