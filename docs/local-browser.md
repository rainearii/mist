# Playing in your browser from your own computer

Add `--web` to a command in an interactive [terminal](terminal.md). M\*st connects to
the game and opens its console in your default browser.

    mist --terminal game.example 443 --tls --web

In these examples `mist` is the program from the [download](../README.md#download):
`./mist` on Linux, `.\mist.exe` on Windows. Relative paths start in its `data` folder.
In a source build use `target/debug/mist-client` instead of `mist --terminal`.

This is not the [browser version](browser.md), which runs entirely inside the browser.
Here the client and its Lua scripts run on your computer, and the browser only shows them.

**Keep the link private.** Anyone with it can control the game and save Lua that runs on
your computer. After a refresh, reopen the original terminal link. Closing the tab leaves
the game connected. Use Disconnect to end the session.

![Default game window with sample text from a local test server](console.png)

- The arrow keys go through command history. Type the start of a command first, such as
  `wh`, and Up recalls the newest one that begins that way, such as `who`.
- Tab completes a word from script suggestions or recent output. Shift+Tab cycles
  backwards. Escape then Tab moves focus away from a matching word.
- Scroll back to pause the view. Scripts can also [scroll and show timestamps](scroll.md)
  in the main console and mini consoles.
- **Console only** in the menu bar temporarily hides package panels.
- **Shift+Enter** lets you [review and send multiple commands](multiline.md).
- [Console highlights](highlights.md) style selected text and share settings across groups
  of rules.

The launcher can save [profile details and command history](preferences.md). Choose a
character name, server encoding and optional history file under **Options → Session**.

When the server negotiates Telnet remote echo, the console masks input and disables
history. Ordinary input stays in tab memory unless you opt into a plain-text history file.
Never type a password in ordinary mode or over plain TCP. On Windows and Linux, a profile can log in
by itself with a [saved password](../desktop/README.md#saved-passwords).

Toggle the side panel for nearby rooms and GMCP vitals. Once the client knows your
location, the map shows room symbols, text and PNG labels, environment colours and
vertical exits. Hover over a room for its name, room ID and environment ID. Movement
buttons send standard direction commands. Scripts can keep other places visible in
[secondary map views and a three-floor perspective panel](views.md).

The map opens at the last saved place. It says **Last known location** until the game or a
script (`centerview` counts) sets your room on this connection, and again after you
disconnect. The panel also says when you are not connected or when GMCP is off, because
then no vitals can arrive.

To mark rooms without moving, choose **Select** and click or tap them, then **Done** to
return to movement. Shift-click also toggles one room. **Clear** removes the selection.
Scripts read the selected room IDs with `getMapSelection().rooms` and clear them with
`clearMapSelection()`.

Right-click a room or choose **Tools** to edit it or use a scripted map action. A live
session without a selected map file keeps map changes in the profile and restores them
next time. With one, save them with **Save map copy** or Lua. See [room tools and map
menus](map-tools.md) for examples.

The plus and minus buttons zoom. Click the percentage to reset the view. Zoom follows the
current area. Lua can set the zoom of the sidebar and embedded map with `setMapZoom(10)`
for 200% or `setMapZoom(20)` for 100%.

## How the page opens

On Linux and macOS the browser is given a small HTML file that only you can read, so
the session token stays off the command line. It holds a single-use code
that expires after 60 seconds. The file is in your Downloads folder, or your
home folder if there is none, and is removed after a minute or when M\*st closes.

If the browser cannot read it, open the printed Console URL yourself. See
[browser sandbox permissions](console-launch.md). With `--web --no-browser`, or
when stderr is redirected, no browser opens and you use the printed URL.
