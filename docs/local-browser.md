# Playing in your browser from your own computer

Add `--web` to a command in an interactive [terminal](terminal.md). M\*st connects to
the game and opens its console in your default browser.

    mist --terminal game.example 443 --tls --web

In these examples `mist` is the program from the [download](../README.md#download):
`./mist` on Linux, `.\mist.exe` on Windows. Relative paths start in its `data` folder.
In a source build use `target/debug/mist-client` instead of `mist --terminal`.

This is not the [browser version](browser.md), which runs entirely inside the browser.
Here the client and its Lua scripts run on your computer, and the browser only shows them.

**Keep the link private.** Anyone with it can control the game and save Lua that runs on your computer. Reopen the
original terminal link after a refresh. Closing the tab leaves the game
connected. Use Disconnect to end the session.

![Default game window with sample text from a local test server](console.png)

Use the arrow keys for command history. Type the start of an earlier
command first, such as `wh`, and Up recalls the newest one that begins
that way, such as `who`. Press Tab to complete a word from
script suggestions or recent output. Shift+Tab cycles backwards. Press
Escape then Tab to move focus away from a matching word. Scroll back
to pause the view. Scripts can also [scroll and show timestamps](scroll.md)
in the main console and mini consoles.

Use **Console only** in the menu bar to temporarily hide package panels.
Press **Shift+Enter** to [review and send multiple commands](multiline.md).

[Console highlights](highlights.md) let you style selected text and share settings across groups of rules.

The launcher can save [profile details and command history](preferences.md).
Choose a character name, server encoding and optional history file under
**Options → Session**.

The console masks input and disables history when the server negotiates
Telnet remote echo. Ordinary input stays in tab memory unless you opt into a plain-text history file.
Never type a password in ordinary mode or over plain TCP.

On Windows, a profile can log in by itself with a
[saved password](../desktop/README.md#saved-passwords).

Toggle the side panel for nearby rooms and GMCP vitals. Scripts can keep
other locations visible in [secondary map views and a three-floor perspective panel](views.md). Once the client
knows your location, the map shows room symbols, text and PNG labels,
environment colours and vertical exits. Hover over a room to see its name, room ID and
environment ID. Movement buttons send standard direction commands.

The map opens at the last saved place. It says **Last known location** until the
game or a script sets your room on this connection, and again after you
disconnect. `centerview` counts as setting it. The panel also says when you are
not connected or when GMCP is off, because no vitals can arrive then.

To mark rooms without moving, choose **Select** and click or tap rooms.
Choose **Done** to return to movement. You can also Shift-click to toggle
one room. **Clear** removes the selection. Scripts can inspect the selected
room IDs with `getMapSelection().rooms` and clear them with `clearMapSelection()`.

Right-click a room or choose **Tools** to edit it or invoke a scripted
map action. Live sessions without a selected map file keep map changes in the
profile and restore them next time. With a selected file, save changes with
**Save map copy** or Lua.
See [room tools and map menus](map-tools.md) for examples.

Use the plus and minus buttons to zoom and click the percentage to reset
the view. Zoom follows the current area. Lua scripts can adjust both the
sidebar and embedded map with `setMapZoom(10)` for 200% or `setMapZoom(20)`
for 100%.

## How the page opens

On Linux and macOS the browser is given a small HTML file that only you can read, so
the session token stays off the command line. It holds a single-use code
that expires after 60 seconds. The file is in your Downloads folder, or your
home folder if there is none, and is removed after a minute or when M\*st closes.

If the browser cannot read it, open the printed Console URL yourself. See
[browser sandbox permissions](console-launch.md). With `--web --no-browser`, or
when stderr is redirected, no browser opens and you use the printed URL.
