# M\*st desktop window

Build from the repository root. The desktop crate has a separate Cargo
workspace so the terminal build does not require graphical libraries.
On Linux the window needs the GTK 3 and WebKitGTK 4.1 development packages.
The examples build one crate at a time to reduce peak memory use.

    export PATH="$HOME/.cargo/bin:$PATH"
    cargo build --locked -p mud-client
    cargo build --locked --manifest-path desktop/Cargo.toml -j 1
    export MUD_CLIENT="$PWD/target/debug/mist-client"
    desktop/target/debug/mist-desktop

## Windows desktop

Run the Windows Setup, or extract the complete portable ZIP before launching
`mist.exe`. Keep the companion binaries in the same release folder.
The launcher and console require the Microsoft Edge WebView2 Runtime.
If Windows reports that it is missing, install the Evergreen Runtime and
relaunch. No browser windows or terminal are needed for graphical play.

For a local build from a Windows developer PowerShell, install the
MSVC Rust toolchain, Visual Studio C++ build tools, Windows SDK and CMake.
From the repository root, run

```powershell
cargo build --release --locked -p mud-client
cargo build --release --locked --manifest-path desktop/Cargo.toml
$env:MUD_CLIENT = (Resolve-Path .\target\release\mist-client.exe).Path
.\desktop\target\release\mist-desktop.exe
```

Use a regular user account. Choose a writable directory for portable
data. The **Browse…** controls open Windows file or folder dialogs.
For a quick check, choose a local map, cancel a second selection
and confirm the field is unchanged. Start a connection or replay.
The console should open without a separate command prompt. Run
`mist-client.exe` in PowerShell to see detailed connection diagnostics.

## Saved connections

With no arguments, the launcher opens a connection manager. **Connect**
starts a separate game window, so closing the manager leaves the game running.
The window opens at once and shows a loading page while the client checks and
starts the profile's packages. Closing it then cancels the launch. SSH and
passkey sessions show it as soon as sign-in is complete, so it never covers
a question. Profile tabs appear once the client is ready.
When the game ends the session, the window stays open with the last text.
Type `/reconnect` or press **Alt+R** to connect again, or close the window.
**Theme** at the top right sets the manager and all your games to Light or Dark. Auto follows
your system. It is the same setting as **Interface mode** in a game's preferences.
The manager prevents a second launch of an open profile from that instance.
**Save** stores the form in `~/.mud-client/connections.json`. Changing the
name changes the client profile directory used on the next connection.
Neither renaming nor forgetting an entry moves or deletes old profile data.
Only its picture and colour follow a new name, and go with a game you never opened.
A stale edit is rejected. Reload the list to see changes from another process.

### Open games when M\*st starts

Tick **Options → Session → Open this game when M\*st starts** and select **Save**. You can
do this for several games. They open one after another each time you start M\*st without
any options, as if you had selected **Connect**. A game that needs a password you have not
saved waits for you in the launcher. Games that are still open are skipped, and so is
everything when another launcher is already running. The choice is stored in
`open-at-start.json` beside `connections.json`; **Copy…** does not copy it.

### Open telnet:// links from web sites

Web sites can link to a game with an address such as `telnet://game.example:4000`. To
open these links with M\*st, expand **Web links** below the profile list and tick
**Open telnet:// links with M\*st**. This is off until you tick it.

A link never connects by itself. The launcher opens with the address and port filled in,
or with your saved game selected if its address and port are the same. Check them, then
select **Connect**. Without a port, the link means port 23. Links that hold anything else,
such as a user name or a path, are refused. If a launcher is already open, the link opens
another one.

On Windows, if links still open another app, choose M\*st for **TELNET** under
**Settings → Apps → Default apps**. On Linux this needs `xdg-mime`; without it the setting
is not shown. Clearing the box removes M\*st's own entry, and on Linux the program you used
before is chosen again. In a portable folder, links start the outer `mist`. Clear the box
before you move or delete the folder. If you have already moved it, tick the box again.

### Proxy and trusted certificate

Both are under **Advanced connection settings** of a game. A
[proxy](../docs/terminal.md#proxy) carries the game connection of that game only.
Its address is stored in `proxies.json` beside `connections.json`. A version of M\*st from
before this setting ignores that file and connects directly. On Windows the
proxy password is kept in the Credential Manager. On other systems the launcher
cannot use a proxy that asks for a password; play in a terminal with `--proxy-user`.

If M\*st cannot confirm a game's certificate, it shows
[why and asks](../docs/terminal.md#when-the-certificate-is-not-accepted). The same
section shows the certificate you trust and can remove it.

### Profile tabs

Games open as tabs in one window. Choose **Games → Connections…** in a game to open
another profile. The tab strip shows while the window has two or more tabs, or while it
has something to ask. Its **+** also opens another profile. To give a profile a window of its own, choose **Window → Tabs or
separate windows…** in the game, clear **Open this profile in a tab** and choose
**Save for profile**. It applies the next time you open the profile. The setting
is also under **Options → Preferences → General**. Replays open separately. The tabs are
below the toolbar of the game, or at the top of the window while games are
side by side or a page is still loading.

From the game, press **Ctrl+Shift+F6** to focus the active tab while the strip shows. This shortcut
pauses while a dialog is open or a password field has focus. Press
**Shift+F10** on a tab to open its menu. Press **Ctrl+Shift+F6** again from
the strip or **Escape** on a tab name to return to the active game.

Click a tab or use Ctrl+Page Up and Ctrl+Page Down to switch. Drag tabs to
reorder them. Right-click a tab or select its arrow for a menu with **Show
beside**, **Detach to new window**, **Move** and **Close**. **Move** changes
the place of the tab or takes it to another window. The menu leaves out what a
tab cannot do. A lone tab has no strip: choose **Window → Move to another window…** in its
game, which shows while another window with tabs is open. Moving a tab keeps
its game process, console and unsent input intact. Use the menu if your
desktop blocks drag and drop between windows.

To see several games at once, open a tab's menu and choose another tab under
**Show beside**. Up to four games share the window. They sit next to each
other while there is room for about 420 pixels each, otherwise in rows. Click
a game to type in it; its border and its tab show which one is active. A bell
or new output in any of them counts as seen. Selecting a tab that is not on
screen shows that game by itself, and going back to one of the shared tabs
brings the others back. Choose **Show on its own** to take a game out. Which
games share the window is not saved when you close it. A script cannot resize the
window while other games share it.

Drag the gap between two games to give one of them more room; double-click it
for even sizes. With the keyboard, press Tab in the tab bar until the gap is marked, use
the arrow keys, Home or End, or Enter for even sizes, and Escape to return to the game.
M*st remembers the sizes for each arrangement, also after a restart.

Script windows and map views can move to
[desktop windows of their own](../docs/user-windows.md#move-a-window-out-of-the-game).
They stay open while you switch tabs or move the tab, and close with its game.

**Window → Always on top** in a game keeps its window above other programs
until you choose it again or close the window. It covers all tabs of that window.
Some Linux desktops, mainly on Wayland, ignore it.

To pull a profile into a new window, hold **Shift** before pressing the left
mouse button on its name. Drag above or below the tab bar until the message
changes to **Release to detach**, then release the mouse while holding Shift.
Press Escape or release Shift first to cancel. Use an ordinary drag to move
a profile into another window’s tab strip.

The dot on a tab is green while the profile is connected and grey when it
is not. The number after the name counts updates with new game text, up to
99+, and **!** is a script alert. Hover over the tab for a description.
Selecting a tab clears its number. Game text stays inside the profile.
Hidden input, local command echoes and empty lines do not count. With a
tab button focused, use Left, Right, Home and End to move focus without
switching profiles. Press
**Enter** or **Space** to switch to the focused game. Hold **Ctrl+Shift**
with the navigation keys to
move the focused tab one place or to the start or end. Moving an inactive
tab keeps the active game visible.

With focus on the tab strip, **Ctrl+1** through **Ctrl+8** select a tab
by position and **Ctrl+9** selects the last tab. These shortcuts leave
your game key bindings available when typing commands.

The number at the right end of the tab strip counts other profiles in this
window with unread output.
Click it or press **Ctrl+period** with the tab bar focused to jump to the
next unread profile. **Ctrl+comma** jumps to the previous one. Both follow
tab order, wrapping around at the ends. Alerts alone do not count.

To jump back to the previous profile, click the curved return arrow or
press **Ctrl+Shift+Space** with the tab strip focused. Repeat to switch
between the two profiles. Each window tracks its own recent tabs and
forgets a tab when you close or detach it.

Press **Ctrl+Shift+F** on the tab strip or choose **Recent** in profile
search to browse previously visited profiles, most recent first. This
excludes the current profile and tabs you haven’t visited in this window.
You can still type part of a name to narrow the results.

Use the magnifying glass on the tab strip or press **Ctrl+F** while
the strip has focus to search profiles in this window. Type part of a
name, or filter by unread output, script alerts or online/offline status.

Use Up and Down in the search box to cycle through matches. Press Enter
or click the result to switch. Escape cancels. Previewing matches leaves
unread indicators and game input alone.

Closing the manager hides it while tabbed profiles are running. Closing a
profile ends its session. Closing a window with multiple profiles asks for
confirmation first. Closing the last tab brings the manager back.

### Adding a game

M\*st comes without a list of games. Enter a name, and the address and port from
the game's website. Select **Save** to keep it or **Connect** to play.
**Connect** saves a new game before opening it.

TLS is selected initially. Plain Telnet is unencrypted. For a dedicated SSH
game gateway, see [SSH keys](#ssh-keys).

The starting ports are 443 for TLS, 23 for Telnet and 22 for SSH. Most games use
others, so check with the game. Switching **Transport** back restores the port
and SSH subsystem that you entered for it while editing the same host. Saving
stores just the selected connection.

### Saved passwords

On Windows, set **Sign in** to **Saved password** and enter the login name
and password. M*st keeps them in the Windows Credential Manager, not in the
profile. They belong to that profile, host, port and transport, so changing
the server asks for the password again. They stay on this PC for your
Windows user. A portable copy, backup or profile export does not contain them.
Other programs running as you can read the Credential Manager.

M*st sends the name shortly after the game's first text. It sends the
password once per connection, and only when the game hides typing or shows a
password prompt. Scripts, history, transcripts and recordings do not receive
the password. After a disconnect, reconnecting logs in the same way. If the
game asks for the password again or hangs up right after it, M*st stops
logging in for you and says so. Type the password yourself, or correct it on
the connection page. Typing before the login has finished also leaves the
rest of that login to you.

Telnet sends the password unencrypted, so you have to tick a warning before
one is saved. **Forget password** deletes the saved login. So does
removing the profile or saving it with another server. Renaming keeps the login.
**Browser passkey** signs you in on a website instead. For
[Tsunami](../docs/passkey.md) M\*st knows the site. For another game that
offers it, enter the game's **Sign-in site**, an `https` address. It needs TLS and
UTF-8, does not work through a proxy, and stays with that server: another
address asks for its own site. It is stored in `passkey-sites.json` beside
`connections.json`; an older M\*st ignores that file and lets you type your login.
SSH signs in with your key.

The launcher reads the profile files back from disk before confirming
the saved transport, host and port.

The launcher opens on **Connect to**, with your saved profiles under **My games**.
In a narrow window, open **Games** to see them and updates.
If a script or package breaks a game when it opens, tick **Safe start** beside **Connect**. The
game then opens once with [none of them running](../docs/automation-editor.md#safe-start).
Use **Options** for Session settings. Scripts, Map and Replay join it once
the profile has been opened for the first time, or if it already uses them. Ctrl+1
returns to Connect to and Ctrl+2 through Ctrl+5 open those options. With a tab
focused, use the arrow keys or Home and End. Ctrl+S saves and Ctrl+Enter
connects.

### Picture and colour

Under **Options → Session**, choose a picture and one of eight colours for a saved game.
They show in **My games** at once, without **Save**. PNG, JPEG, WebP, GIF and BMP files
work. M\*st keeps a small PNG copy and does not change your file. As an **Icon**, the
picture takes the place of the letter. As a **Background**, it fills the tile behind the
name, and its edges are cut off where the shape differs. **Remove picture** brings the
letter back, and **Auto** the usual colour.

They move along when you rename the game. Its other files stay in the folder of the old
name.

After connecting, use **Options → Preferences** to change encoding (**Connection**)
and rejoin wrapped lines (**Main display**).
Use **Toolbox → Script editor** (Alt+E) to edit triggers, aliases, timers, scripts and keys.
See [the automation editor](../docs/automation-editor.md).
**Save and apply** updates the current game and saves to your configured
automation file or the profile’s `mist-automation.json`.
Use **Log → Record** to start or stop a transcript or replay recording.

Open **Session** to set the character name and
server encoding. A [command history file](../docs/preferences.md) enables
plain-text storage of ordinary main-line commands across sessions.

In normal mode, use absolute paths for optional files and directories.
Use **Toolbox → Package Manager** after connecting to manage packages.
Only choose trusted packages and automation files. Their code can
access local files. The client loads automation on startup and saves changes during play.

On Linux and Windows, **Browse…** opens a native chooser for each file or folder
field. Select existing files for maps, automation, command
history and offline replays. To start a new history or automation file,
type the desired path. For **Record this connection**, choose a new filename
in an existing folder. The chooser only fills the form. **Connect** starts
recording and **Open replay** starts offline playback. Cancelling leaves
the field unchanged. Recording and replay paths are never saved in the
connection list. On other platforms, enter paths manually.

To test the native chooser under Xvfb with xdotool and xclip, run

    xvfb-run -a python3 desktop/picker_smoke.py desktop/target/debug/mist-desktop

## SSH keys

On **Connect to**, select **SSH** and enter the gateway host, port and SSH
user. Choose **SSH agent** for keys loaded in your local agent. Choose
**Private key file** to browse or paste an absolute path to an existing
private key, including a Windows path such as
`\\wsl.localhost\Ubuntu\home\player\.ssh\id_ed25519`. The file must be accessible
to your account on this computer. The launcher remembers the path in
`ssh-identities.json`. It does not copy the key into portable data. The
path stays local when you export a server or duplicate a profile.

For Tsunami use `tsunami.thebigwave.net` or `thebigwave.net`, port 22 or 2222 and subsystem
`telnet@thebigwave.net`. Use the account name for the account menu or
`character@account` to enter one character. A character-only key requires
the latter. If the gateway refuses the subsystem, M\*st uses its
plain shell and says so in the game window. Only
connect to game gateways, since a general SSH shell can run game input as
system commands.

To make a new key, choose **Generate a key pair…** under **Private key
file**. Pick a new filename in a private local folder (NTFS on Windows).
Enter and confirm a strong, unique passphrase of at least 12 characters.
The launcher creates an encrypted Ed25519 private key and a matching
`.pub` file. Existing files are never overwritten. Copy the public key to
the game's account page and save the connection. Keep your private key
and passphrase safe. The launcher cannot recover a lost passphrase.

[SSH host keys](../docs/terminal.md#ssh) are shared across profiles in the host
configuration directory. Mist migrates the first profile pin file it finds
when connecting if no host file exists. If both exist, Mist warns and uses
the host file. Lua scripts with your file permissions can still alter it.

On first connection, verify the fingerprint against the game operator's
published value before choosing **Trust and connect**. A changed key
blocks the connection. Encrypted keys prompt for their passphrase before
Lua starts. If retries are enabled, the unlocked key stays in memory until
the session process exits. The passphrase is never saved to the profile.

For an end-to-end local test with Python asyncssh and xdotool installed, run

    MUD_CLIENT="$PWD/target/debug/mist-client" xvfb-run -a python3 desktop/ssh_smoke.py desktop/target/debug/mist-desktop

## Preview a map and choose a starting room

Set a profile name first so the map reader can find that profile's saved
location. Under **Map**, choose or enter a
`.dat`, `.json` or `.xml` map and press **Preview map and choose room**.
The offline preview reads a regular file up to 128 MiB without connecting,
running Lua or changing the map. The room list shows the first 80 matches.
Search by room ID, room name or area name. Exact IDs and matching saved
locations appear first. Clear the search and press **Search** to browse.

**Use room** fills the Room ID field. **Use saved location** clears that
override. **Cancel** keeps the previous choice. Choose **Save** to remember
the path and optional room ID. This preview is informational. Each search
and launch reads the map again, so changes can affect your starting location.
A map XML file is different from a Mudlet automation export.

Run the same read-only check in a terminal with
`mist --terminal --inspect-map /path/to/map.dat Harbour "pier"`.
Use `""` for an empty search.

## Run a trusted Lua startup script

In **Scripts → Lua startup script**, choose one
UTF-8 `.lua` source file up to 2 MiB. Use an absolute path or a path within
portable data. Read the file in a trusted editor. Choose **Review script**,
check the path, size and SHA-256 digest, then choose **Trust this version**.
Use **Save** to remember it or **Connect** to use it once.

The script runs after packages, before the connection event. Offline
playback, rewind and profile resets can also run it. Lua code can send
commands and access local files. Only the selected entry point is checked.
Review any other files it loads separately.

The launcher leaves `spawn()`, `os.execute()` and `io.popen()` disabled.
Trusting a startup script does not enable them. The terminal client
accepts [`--allow-spawn`](../docs/script-io.md#child-processes) for trusted code.
Lua file access remains unrestricted.

The launcher stores the path and digest in `lua-compatibility.json`.
The launcher checks for changes on save and launch, and the game verifies
the bytes before execution. If the script changes, review it again. To
remove the setting, clear the path and save. The file stays on disk.
Duplicates and exported server presets omit the script.

## Packages and version checks

M\*st automatically reports `5.1.0-compat-mud-client` through
`getMudletVersion("string")` for connections, snapshot restores and replays.
Older profiles and imported presets use the same default. The network
handshake keeps the actual client identity.

This lets packages that check the Mudlet version start.
Some scripts may depend on unimplemented features. Only use trusted packages.
Give a UI package its own profile if it migrates settings from another one.

For troubleshooting, set `MUD_CLIENT_LUA_COMPAT=native` before starting the
launcher to report the native version in all its sessions. See
[Lua diagnostics](../docs/diagnostics.md#client-and-encoding).

## Restore a profile snapshot for one connection

Select a connection or enter a destination. Under **Scripts → Restore a snapshot**, choose
**Recent snapshots…** or enter the path of a `.json` file from the profile's `snapshots` folder
in **Restore a saved profile once**. [saveProfile](../docs/preferences.md#portable-profile-snapshots) writes them.
The path it returns is the XML copy, which this field does not accept. Choose **Review snapshot…** to check
the destination, resolved path and counts of settings and automation entries.
Folders count as entries. Changed categories show additions, removals, edits
and changes in order compared with the usual automation file. Matching uses
the exact rule name and occurrence within each category, so a rename counts
as a removal and an addition. Stopwatches match by ID. The comparison
initially shows counts only. Expand **Review aliases by name** or the
corresponding section under another changed category to request its names.
Positions start at 1 in each file. A dash marks an entry absent from that file.
Edited entries show which fields would change, including group, Lua source,
rule data, options and stopwatch state. **Enabled** or **disabled** describes
the rule’s own switch in the snapshot. A disabled parent still blocks it.
Edited and reordered entries can appear twice. The list shows up to 100
changes per category and 100 characters per name. Reopen the review if
either file changes. Lua source and rule patterns stay out of the comparison UI.
**Select changed** picks all differing automation categories. **Additions only**
picks whole categories that add entries while preserving existing entries and
their relative order. It skips mixed categories entirely. Both shortcuts
leave settings unchecked. The summary updates as you change the selection
and flags entries that would be edited, omitted or reordered for this session.
Cancel with Escape or choose **Restore and connect**.
Only use trusted snapshots. Their Lua can send commands and read local files.

The launcher accepts regular version 1 JSON files up to 8 MiB. The client
checks the reviewed file's SHA-256 digest before applying any settings and
validates the settings and automation when it loads them. A changed file
requires a fresh review. Review counts alone cannot establish that Lua is safe.

Choose settings, scripts, triggers, aliases, timers, keys, buttons and stopwatches
independently. Unchecked categories retain the usual definitions. Restoring
automation leaves the normal automation file untouched. Use `saveProfile()`
in the game to keep a new snapshot. The form
still controls the server, transport, map, packages, history and recording.
Packages load after the snapshot and can override settings. **Save**,
**Connect** and **Open replay** ignore the snapshot field.

For a native test on Linux with xdotool, xclip and Python GTK bindings, run

    xvfb-run -a /usr/bin/python3 desktop/snapshot_smoke.py desktop/target/debug/mist-desktop

## Duplicate a saved connection

Select a saved connection, choose **Copy…** in the sidebar
and enter a new profile name. The copy uses the saved host, port, proxy (without its password),
transport, retry policy, encoding and line wrapping. Save any edits you
want to keep before duplicating. **Save copy** selects the new entry for
review without connecting. The launcher rejects an existing connection
name or a name that already has profile data, including a forgotten
profile. If another launcher changed the source, reload the list first.

Select the map option to share the source map and starting room. This
uses the same file for both profiles. The option starts unchecked.
Copies always start without package and asset references.

Character, history and automation fields start empty and logging starts
off. The launcher leaves all profile files in place. SSH requires a
freshly entered user and separate host key setup. Enter any required
subsystem after copying and save the change before connecting.

To test cancellation and selective sharing under Xvfb, run

    xvfb-run -a python3 desktop/duplicate_smoke.py desktop/target/debug/mist-desktop

## Share a server preset

Select a saved connection and choose **More → Export…**. Check the
destination shown in the dialog and enter a new filename ending in
`.mud.json`. An existing file stays untouched. The exported address
may identify a private server. Review the file before sharing it.

A version 1 preset contains exactly these four fields.

```json
{"version":1,"host":"game.example","port":443,"transport":"tls"}
```

Use an ASCII hostname, punycode name or unbracketed IP address, a port
from 1 through 65535 and one of `tls`, `tcp` or `ssh`. The launcher rejects
extra fields, repeated keys, symbolic links and files larger than 4 KiB.
Choose an absolute path in normal mode. Portable mode also accepts paths
relative to its data directory. On Linux and Windows, **Browse…** opens a file picker.

Choose **More → Import…**, select the file and click **Review**. Check
that you trust the address and transport. Plain TCP is unencrypted.
Choose a fresh profile name and supply your own user for SSH. The save
uses the endpoint you reviewed even if the file changes. It rejects
existing connections and names with profile data on disk.

Saving selects the new profile without connecting. Reconnect and logging
start off. Character details, SSH and proxy settings, packages, automation, maps,
history and other local preferences stay out of preset files. Set any
required SSH subsystem and establish host trust separately before use.

Run the native round-trip check under Xvfb with xdotool.

    xvfb-run -a python3 desktop/preset_smoke.py desktop/target/debug/mist-desktop

## Portable connections

Start `mist` without arguments to open the launcher from a
[portable installation](../docs/portable.md). Use `mist --terminal`
for the CLI. The bootstrap also accepts `--check-update`, `--update` and
`--rollback` individually.

In **Portable mode**, the launcher reads and saves `connections.json` in
the installation's `data` directory. Hover over the mode indicator or open
**Options → Scripts** to see the full path. Icons come from
`data/profiles/<name>/icon.png`. The launcher and game have separate
WebView directories under `data/webview`. The game uses a private browsing
context. WebKitGTK and WebView2 can still write cache and security data there.

Enter a path such as `maps/coast.dat` to use a file relative to portable
data. This works for maps, automation, history, recordings and replays. Relative paths cannot
contain `..`. Saving a connection converts absolute paths inside portable
data to relative paths so the connection still works after moving the
directory. External absolute paths stay tied to their original locations.
The launcher does not copy files or store recording and replay filenames
in the connection.

When you update a pinned package list in portable mode, archive paths
inside `data` are saved relative to that directory, even when the list
itself is in a subdirectory. Existing lists are unchanged by a read-only
launch. Update old lists with the trusted archives before moving the
installation. Relative archive entries require portable mode.

## Portable updates

Expand **Updates** below the profile list to see the running release and
any different release selected for next launch. Opening the panel reads local
status. **Check for updates** verifies the signed feed without installing
anything. **Apply update** checks again and installs the newest eligible
release. Both actions require a trusted `updates.json` beside `mist`.
See [signed updates](../docs/portable.md#signed-updates) for setup.

**Roll back** appears when there is a previous release. Confirm with
**Restore** to select that release, even if the feed is unavailable. After a
restart you can go back one more. The updater remembers the highest installed
release and skips it after a rollback. Reopen the panel to refresh status after another launcher changes
the selection.

The panel also shows how much space old versions use. **Remove old versions** deletes
them, except this version, the three before it and any that a game still runs from.
This also happens after each update unless you clear **Remove old versions after each
update**.

Restart the launcher through `mist` to use a newly selected release.
Existing game windows remain open on their running versions. The bundled
launcher alone has update controls. It locates the bootstrap next to
`versions/` using its own executable path and checks the portable data
directory before invoking a fixed maintenance switch. The game WebView has
no access to this command.

## Replay a recording

Choose a profile that has been opened before, then **Options → Replay**.
To record a game, enter a new filename in **Record this connection**
before connecting. The file includes private server messages. Use absolute
paths for recordings and replays in normal mode.

Provide a replay path and choose **Open replay**. The new
window starts paused. [Replay controls and limits](../docs/replay.md)
also apply to direct launches with `--replay PATH`.

## Direct launch

    desktop/target/debug/mist-desktop game.example 443 --tls

Use the same host, port, transport and profile arguments as the terminal
client. Replace the example host with your game. Plain TCP is unencrypted.
For SSH prompts, launch from an interactive terminal. The window opens
after sign-in. If the two binaries are in the same directory,
the launcher finds mist-client beside itself without the MUD_CLIENT override.

The launcher opens the child process's private loopback console inside a
Tauri window. It grants no Tauri capabilities to the web page. Navigation
is limited to the local loading page until the client is ready, then to the
session's origin and root path. Closing the window asks the client to quit,
so scripts receive `sysExitEvent` and the profile is saved. A client that
has not finished after five seconds is stopped. If the client stops with an
error, the launcher says so before it closes.

## Checks

    cargo test --locked --manifest-path desktop/Cargo.toml -j 1
    xvfb-run -a python3 desktop/smoke.py desktop/target/debug/mist-desktop
    xvfb-run -a python3 desktop/launcher_smoke.py desktop/target/debug/mist-desktop

To test manual updates, run `cargo build --locked -p mud-portable` and put all three binaries in
one directory. Run the following with OpenSSL, xdotool and Python GObject
bindings for GDK 3 installed. The test uses a disposable local signing key
and feed. It installs a release and exercises both Cancel and Restore.

    xvfb-run -a python3 desktop/update_smoke.py /path/to/binaries

To check automatic updates, pass two directories containing trusted builds
of all three programs. You can use the same directory twice to test a
single build. The test creates a temporary installation, signs a local
update, connects to a loopback server and verifies that profiles, logs
and package references survive relocation and rollback.

    xvfb-run -a python3 desktop/upgrade_smoke.py /path/to/previous /path/to/candidate

To check that the window opens before the client is ready and that closing
it lets the client save, run

    xvfb-run -a python3 desktop/loading_smoke.py desktop/target/debug/mist-desktop

It uses a stand-in client, so it needs no `MUD_CLIENT`.

To check separate script windows, run

    xvfb-run -a -s '-screen 0 1280x960x24' python3 desktop/own_windows_smoke.py desktop/target/debug/mist-desktop

It uses the MUD_CLIENT setting above.

The launcher smoke test uses xdotool on a disposable X display with default
scaling. It saves a temporary connection and opens a second game window.

The smoke test uses the MUD_CLIENT setting above. It starts a local game
server, waits for a Lua callback triggered by the actual WebView resize,
then checks that the window stays open after the connection ends and exits
cleanly when closed. On a graphical workstation run the Python command
directly without xvfb-run.
With `TSUNAMI_UI_PACKAGE` unset, the smoke test requests
`setMainWindowSize(720, 510)` on startup and checks the resulting
`handleWindowResizeEvent` callback and window geometry.

Set `TSUNAMI_UI_PACKAGE` to the absolute path of a trusted copy of the game's UI
package to require it and its bundled mapper to report loaded.
The package runs Lua with your account's permissions.

## Migrate automation from Mudlet

Use a private copy of a trusted Mudlet profile or exported automation XML.
A profile may contain passwords. Keep the file private and outside shared
folders. Connect with a separate test profile, open **Toolbox → Package
Manager** and choose **Install from file**. Select the `.xml` copy.
Read the actual XML in a trusted editor before accepting. Lua can read
local files and send game commands.

Imports support active scripts, aliases, triggers, timers, keys and
buttons using the package loader. Disabled groups, host settings, login
credentials, maps and external resources are excluded. The original
XML is never mounted as a Lua package resource. As with all trusted
scripts, the imported code can still open local files. Use UTF-8
`MudletPackage` XML up to 16 MiB. Avoid importing the same rules from
both an XML export and the archive they came from. Changes in the game
never update the XML file.

## Manage startup packages

In the connected game window, choose **Toolbox → Package Manager** or
press **Alt+O**. Check the profile name at the top before making changes.

- **Explore** lets you search 242 pinned community packages.
- **Install from file** accepts a local `.mpackage`, `.zip` or Mudlet `.xml` file.
  Local ZIP and mpackage files can be up to 768 MiB. Above 48 MiB,
  M*st streams the upload to temporary storage and reads PNG images
  from the installed archive on demand. Allow space for a temporary
  copy and a profile copy. The larger format supports 12,000 entries,
  1 GiB expanded and 64 MiB of non-PNG files. Each profile has a
  1 GiB budget for these on-demand images. Catalogue downloads and
  command-line installs keep their existing limits.
- **Installed** lists packages for this profile, including legacy startup
  packages. **Updates** shows available changes. **Disable** stops a package
  loading but keeps its file. It stays in the list, marked Disabled. **Enable**
  shows the usual review and turns it on again.
- **Game choices** lists the packages you always or never install from a game.
- **Make a package** saves your own rules and files as an `.mpackage`.
  See [packages a game offers, and making your own](../docs/game-packages.md).

Review the selected package and approve only Lua you trust to run on your
computer. A digest verifies the selected bytes but cannot establish who
wrote them. Installing, disabling or enabling packages reloads the
profile’s Lua on the existing game connection. Startup scripts can repeat commands, file
writes and network requests.

Older connections keep their package and asset paths when edited. If an
old path is invalid or you no longer trust a package, choose **Options →
Session → Skip legacy startup packages** before connecting. This option
appears only on profiles with legacy paths. **Connect** skips them once.
**Save** unlinks both paths without deleting any files.

The client also supports offline CLI maintenance. Run
`mist-client --startup-packages LIST` to read the entries and revision,
or append `--review ARCHIVE` for a candidate. Both file operations accept
Mudlet automation XML in place of an archive. To confirm, append
`--pin ARCHIVE SHA256 REV` or `--forget NAME REV` to the base command.
Use the exact digest and revision from the reviewed JSON response.

To test native review on Linux, put the client beside the launcher or set
`MUD_CLIENT`, then run `python3 desktop/packages_smoke.py /path/to/mist-desktop`.

## Browse transcripts

Select a saved profile and choose **More → Transcripts…**. The list shows
the most recently modified file first. Filter by local date
(`YYYY-MM-DD`), filename or extension. Choose **Refresh** to pick up a
new file or read the latest lines from an active game. To create a
transcript, enable **Log live sessions** under **Session → Log from connection start** before connecting.

The preview shows text from both plain and HTML session logs. Colours and
links are omitted. Markup typed into the game remains literal text.
The launcher never opens the HTML as a page. Transcripts may contain
private messages. Close the dialog to clear the preview and search.

Use **Older** and **Newer** to page through a long file. The range above
the text shows the bytes in the current page, up to 256 KiB. A single
long line may span pages. Search is literal, ignores case and covers the
first 1,000 matches on this page. Use Enter and Shift+Enter to move between
matches. A phrase split across pages must be searched in shorter pieces.

The launcher reads `session-<time>-<counter>` and
`session-<label>--<time>-<counter>` files with the `.txt` or `.html`
extension in the selected profile’s `logs` directory, including in portable
mode. Choose a [filename template](../docs/preferences.md#session-transcripts-and-wrapped-prose)
in the connected profile to set the label. The launcher
does not follow symbolic links. If the directory exceeds 4,096 entries
(including directory markers on Unix), move older logs to an archive
outside that directory before refreshing.

## Validate a native distribution

With all three native programs in a single build directory, run the
portable session check. It creates a temporary installation and connects
only to a local test server. A saved trigger receives formatted text,
reads server status and runs a saved alias. The check also verifies HTML
logging and replays the recording after moving the installation.

    python3 tools/check_distribution.py --bin /path/to/binaries

For the [offline automation editor](../docs/automation-editor.md) on
Linux, run the GTK test with xdotool and GDK 3 Python bindings installed.
The test creates, saves and reopens an alias in a fresh profile, checks
invalid input and verifies the resulting command match.

    xvfb-run -a /usr/bin/python3 desktop/automation_smoke.py /path/to/binaries/mist-desktop
