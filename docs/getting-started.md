# Playing in the desktop window

[Download M\*st](../README.md#download) and start it. If you used the Windows Setup, it is in
the Start menu. Otherwise unpack it and run `mist` (`mist.exe` on Windows). The connection
manager opens.

To build it yourself, see the [desktop launcher](../desktop/README.md).

## Connect to a game

1. Choose a game under **Find games**, which fills in its address and port. Or enter them
   yourself in **Connect to**. The game's website lists both.
2. Choose the transport. Use **TLS** or **SSH** if the game offers it. Telnet is
   not encrypted.
3. Choose **Connect**. The game window opens.

![Connection manager with a new game filled in](launcher.png)

**Save** remembers the settings without connecting. **My games** opens a saved game
again. **Remove** takes a game off the list and keeps its files.
**Options** has settings for scripts, logging and maps.

If you use a screen reader, turn on **Screen reader mode** here first. See
[Playing with a screen reader](screen-reader.md).

If something does not work, see [troubleshooting](troubleshooting.md).

## In the game window

Type a command and press **Enter**. **Up** and **Down** recall earlier commands.
The smiley beside **Send** opens a list of emoji, if the game's text can carry them.
**Help → Take a tour** points out each part of the window. M\*st offers the tour once, in the
first game you save. **Help** explains the rest.

The menus:

- **Toolbox:** triggers, aliases, timers, scripts, keys, highlights, variables, packages,
  backups and the notepad.
- **Log:** output review, script errors, recording and sharing.
- **Map:** the map, vitals and movement controls.
- **Options:** Preferences, timestamps, the compact input line, history, multiline input,
  switches to mute all media, script sounds or game sounds, and
  [screen reader mode](screen-reader.md).

To add packages to this game, choose **Toolbox → Package Manager** (Alt+O).
**Toolbox → Notepad** (Alt+N) keeps notes for this game. It stays open while you play and
saves by itself to `notes.txt` in the profile folder.

![A game window with a chat panel, a map and three gauges drawn by a script, using a made-up game](desktop.png)

### Reading

- [Shift+Page Up and Shift+Page Down](scroll.md#read-earlier-pages) go through earlier output.
  Ctrl+F searches the page you see.
- You can [install a font](preferences.md#find-and-use-a-monospace-font) in Preferences.
- If letters show up wrong in an older game, see
  [server encodings and Telnet events](telnet.md) and
  [DOS and Medievia character sets](encodings.md).
- When a game suggests a command (MXP), you can
  [review it](telnet.md#review-commands-suggested-by-the-game) before you put it in your
  command line to edit.

- If you mix up some colors, M\*st can [shift them](color-vision.md).

### Maps

- Open [Areas](area-graph.md) to browse connected areas and preview a route.
- In the [3D preview](map-tools.md#perspective-camera-and-floors), select the map, then turn
  and tilt it with the arrow keys. **Home** resets the camera.
- If a package has its own map panel, the view of nearby rooms appears there.

### What scripts and packages can add

Scripts and packages can show labels, gauges, mini consoles, scroll boxes, command fields and
[multiline editors](editors.md), and define [keyboard shortcuts](keys.md). A package can
reserve space around the game text with borders. You can move, resize and dock
[Geyser user windows](user-windows.md) inside the console.
[Console functions and session logs](console-port.md) covers logging from Lua and what gets
recorded.

M\*st also runs in [a terminal](terminal.md) and in
[a browser on your own computer](local-browser.md).

## Working with a profile

- [Create aliases, timers, keys, triggers and scripts](automation-editor.md)
- [Look at, change and save your scripts' variables](variables.md)
  while connected.
- Test triggers and aliases against sample text in the editor while connected.
- [Switch between profiles, show several side by side or detach tabs](../desktop/README.md#profile-tabs) without reconnecting.
- [Find actions and manage shortcuts](action-search.md) with **Ctrl+K**.
- [Store Lua data in SQLite](database.md) across profile restarts.
- [Manage command history and display settings](preferences.md) in a game.
- [Add rooms, connect exits and save a map](map-tools.md) using the sidebar.
- [Back up, move or restore your games](backup.md).
- [Review transcripts and share server presets](../desktop/README.md) from the connection manager.
- [Replay recorded sessions](replay.md) and [search earlier output](scroll.md).

## Record and play a session

To record a game, enter a new `.dat` file in **Record this connection** under **Options →
Replay** in the launcher. A new game shows that tab after you have opened it once. In a
[terminal](terminal.md), add `--record session.dat` to the command. Keep the file private: it
holds everything the game sent, including protocol data.

**Open replay** in the same tab plays a recording without connecting to a game. The file holds
the game's data with its timing, and M\*st redraws the screen from it. The
[replay guide](replay.md) covers stepping through packets, changing speed and loading a file
from Lua.

    mist --terminal --replay session.dat --web

Here `mist` means `./mist` on Linux and `.\mist.exe` on Windows.

## Browser sign-in

If your game has a sign-in site, you can use a [passkey](passkey.md) instead of a
password. Choose TLS, set **Sign in** to **Browser passkey** and enter the site's address.
Tsunami needs no address. The profile remembers your choice. Reconnecting opens the browser
again.
