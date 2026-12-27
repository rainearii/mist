# Playing in the desktop window

[Download M\*st](../README.md#download) and start it: from the Start menu if you used
the Windows Setup, otherwise unpack it and run `mist` (`mist.exe` on Windows). The connection manager opens. To build it yourself, see the
[desktop launcher](../desktop/README.md).

## Connect to a game

1. Enter the game's address and port in **Connect to**. The game's website lists
   both. M\*st comes without a list of games.
2. Choose the transport. Use **TLS** or **SSH** if the game offers it. Telnet is
   not encrypted.
3. Choose **Connect**. The game window opens.

![Connection manager with a new game filled in](launcher.png)

**Save** remembers the settings without connecting. **My games** opens a saved game
again. **Remove** takes a game off the list and keeps its files.
**Options** has settings for scripts, logging and maps.

If something does not work, see [troubleshooting](troubleshooting.md).

## In the game window

Type a command and press **Enter**. **Up** and **Down** recall earlier commands.
**Help** explains the rest, and **Help → Take a tour** points out each part of
the window. M\*st offers the tour once, in the first game you save.
**Toolbox** contains triggers, aliases, timers, scripts, keys, highlights,
variables, packages, backups and the notepad. **Log** contains output review, script errors, recording
and sharing. **Map** shows the map, vitals and movement controls.
**Options** contains Preferences, timestamps, the compact input line, history,
multiline input and switches to mute all media, script sounds or game sounds.
You can [install a font](preferences.md#find-and-use-a-monospace-font) in Preferences.
**Toolbox → Notepad** (Alt+N) keeps notes for this game. It stays open while
you play and saves by itself to `notes.txt` in the profile folder.
To add packages to this game, choose **Toolbox → Package Manager** (Alt+O).

![A game window with a chat panel, a map and three gauges drawn by a script, using a made-up game](desktop.png)

The window can show labels, gauges, mini consoles, scroll boxes, command fields
and [multiline editors](editors.md). Scripts and packages can define
[keyboard shortcuts](keys.md). You can move, resize and dock [Geyser user windows](user-windows.md)
inside the console. A package can reserve space around the game log with borders.
See [console functions and session logs](console-port.md) for the
Lua logging controls and details of what gets recorded.
Use [Shift+Page Up and Shift+Page Down](scroll.md#read-earlier-pages)
to browse retained output. Ctrl+F searches the displayed page.
You can [review MXP command suggestions](telnet.md#review-commands-suggested-by-the-game)
before putting one in your command line for editing.
The nearby-room view fills an embedded mapper when present.
In the [3D preview](map-tools.md#perspective-camera-and-floors), focus the map to rotate and tilt with the arrow keys. Press **Home** to reset the camera.
Open [Areas](area-graph.md) to browse connected areas and preview a route.
For games using a legacy character set, see [server encodings and Telnet
events](telnet.md) and [DOS and Medievia character sets](encodings.md).

M\*st also runs in [a terminal](terminal.md) and in
[a browser on your own computer](local-browser.md).

## Working with a profile

- [Create aliases, timers, keys, triggers and scripts](automation-editor.md)
- [Look at, change and save your scripts' variables](variables.md)
  while connected.
- Test triggers and aliases against sample text in the editor while connected.
- [Switch between profiles or detach tabs](../desktop/README.md#profile-tabs) without reconnecting.
- [Find actions and manage shortcuts](action-search.md) with **Ctrl+K**.
- [Store Lua data in SQLite](database.md) across profile restarts.
- [Manage command history and display settings](preferences.md) in a game.
- [Add rooms, connect exits and save a map](map-tools.md) using the sidebar.
- [Back up, move or restore your games](backup.md).
- [Review transcripts and share server presets](../desktop/README.md) from the connection manager.
- [Replay recorded sessions](replay.md) and [search earlier output](scroll.md).

## Record and play a session

Use **Record this connection** under **Options → Replay** in the launcher to
capture a game. A new game shows that tab after you have opened it once. In a
[terminal](terminal.md), add `--record session.dat` to the command.
Keep the file private. It includes server messages and protocol data.

Use **Open replay** under **Options → Replay** to inspect a saved
session without connecting to a game. A recording stores timed incoming
game data. The client reconstructs the display during playback. The [replay guide](replay.md)
covers stepping through packets, changing speed and loading a file from Lua.

    mist --terminal --replay session.dat --web

Here `mist` means `./mist` on Linux and `.\mist.exe` on Windows.

## Browser sign-in

For Tsunami over TLS, set **Sign in** to **Browser passkey** to use a
[passkey](passkey.md) instead of a password.
The profile remembers the choice. Reconnecting opens the browser again.
Outgoing GMCP and automatic map sync are unavailable in this mode, so use
direct TLS or SSH if you need them.

The [OpenID Connect login plan](oidc.md) proposes optional browser sign-in
for participating games. The provider and game handoff still need operator agreement.
