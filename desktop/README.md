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

Run the Windows Setup, or extract the complete portable ZIP and start `mist.exe`. Keep the
other programs in the same release folder.

M\*st needs the Microsoft Edge WebView2 Runtime. If Windows says it is missing, install
the Evergreen Runtime and start M\*st again. Playing needs no browser window or terminal.

Use a regular user account, and a folder you can write to for portable data. **Browse…**
opens Windows file or folder dialogs.

For a local build from a Windows developer PowerShell, install the MSVC Rust toolchain,
Visual Studio C++ build tools, Windows SDK and CMake. From the repository root, run

```powershell
cargo build --release --locked -p mud-client
cargo build --release --locked --manifest-path desktop/Cargo.toml
$env:MUD_CLIENT = (Resolve-Path .\target\release\mist-client.exe).Path
.\desktop\target\release\mist-desktop.exe
```

For a quick check, choose a local map, cancel a second selection and confirm the field is
unchanged. Start a connection or replay. The console should open without a separate
command prompt. Run `mist-client.exe` in PowerShell to see detailed connection
diagnostics.

## Saved connections

Started without arguments, the launcher lists your saved games. **Connect** opens a game
in its own window, which stays open if you close the launcher. The same launcher won't
open a second copy of a game that is already open.

- **Starting:** a loading page shows while M\*st checks and starts the game's packages.
  Closing the window then cancels the launch. With SSH or a passkey, the page appears
  after sign-in, so it never covers a question. Profile tabs appear once the client is
  ready.
- **Disconnected:** the window keeps the last text. Press **Alt+R** or type `/reconnect`
  to connect again, or close the window.
- **Screen reader mode** (above **Safe start**): one choice for all games. A game takes it over when you open it.
  See [Playing with a screen reader](../docs/screen-reader.md).
- **Theme** (top right): Light, Dark or Auto (follows your system), for the launcher and
  all games. **Interface mode** in a game's preferences is the same setting.
- **Save** writes to `~/.mud-client/connections.json`. If another program changed the
  list, your edit is refused. Reload the list to see the changes.
- **Renaming** a game makes it use a different profile folder from the next connection.
  The old folder stays where it is, and so does the folder of a game you forget. Only the
  picture and colour follow the new name. They are deleted when you forget a game you
  never opened.

### Open games when M\*st starts

Tick **Options → Session → Open this game when M\*st starts** and select **Save**. You can
do this for several games. They open one after another each time you start M\*st without
any options, as if you had selected **Connect**.

- A game that needs a password you have not saved waits for you in the launcher.
- Games that are still open are skipped. If another launcher is already running, none
  open.
- The choice is stored in `open-at-start.json` beside `connections.json`. **Copy…** does
  not copy it.

### Open telnet:// links from web sites

Web sites can link to a game with an address such as `telnet://game.example:4000`. To open
these links with M\*st, expand **Web links** below the profile list and tick **Open
telnet:// links with M\*st**. This is off until you tick it.

A link never connects by itself. The launcher opens with the address and port filled in,
or with your saved game selected if its address and port are the same. Check them, then
select **Connect**. If a launcher is already open, the link opens another one.

A link without a port means port 23. Links that hold anything else, such as a user name or
a path, are refused.

- **Windows:** if links still open another app, choose M\*st for **TELNET** under
  **Settings → Apps → Default apps**.
- **Linux:** this needs `xdg-mime`. Without it the setting is not shown.
- **Turning it off:** clearing the box removes M\*st's own entry. On Linux the program you
  used before is chosen again.
- **Portable folder:** links start the outer `mist`. Clear the box before you move or
  delete the folder. If you have already moved it, tick the box again.

### Proxy and trusted certificate

Both are under **Advanced connection settings** of a game.

A [proxy](../docs/terminal.md#proxy) carries the game connection of that game only. Its
address is stored in `proxies.json` beside `connections.json`. A version of M\*st from
before this setting ignores that file and connects directly. The proxy password is kept
where [saved passwords](#saved-passwords) are. On macOS the launcher cannot use a proxy that
asks for a password; play in a terminal with `--proxy-user`.

If M\*st cannot confirm a game's certificate, it shows
[why and asks](../docs/terminal.md#when-the-certificate-is-not-accepted). The same section
shows the certificate you trust and can remove it.

### Profile tabs

Games open as tabs in one window. **Games → Connections…** in a game, or the **+** on the
tab strip, opens another. The strip shows while the window has two or more tabs, or while
it has something to ask. It is below the toolbar of the game, or at the top of the window
while games are side by side or a page is still loading.

To give a profile its own window, choose **Window → Tabs or separate windows…** in the
game, clear **Open this profile in a tab** and choose **Save for profile**. It applies the
next time you open the profile. The setting is also under **Options → Preferences →
General**. Replays open separately.

#### Switch, move and close tabs

Click a tab, or press Ctrl+Tab and Ctrl+Shift+Tab (also Ctrl+Page Down and Ctrl+Page Up). Drag tabs to reorder them, or into
another window's tab strip.

Right-click a tab or select its arrow for a menu with **Show beside**, **Detach to new
window**, **Move** and **Close**. **Move** changes the place of the tab or takes it to
another window. The menu leaves out what a tab cannot do. Use the menu if your desktop
blocks drag and drop between windows.

A lone tab has no strip. Choose **Window → Move to another window…** in its game, which
shows while another window with tabs is open.

To pull a profile into a new window, hold **Shift** before you press the left mouse button
on its name. Drag above or below the tab bar until the message changes to **Release to
detach**, then release the mouse while still holding Shift. To cancel, press Escape or
release Shift first.

Moving a tab keeps its game, console and unsent text.

Closing a profile ends its session. Closing a window with several profiles asks first. If
you close the launcher while tabbed profiles are running, it only hides. Closing the last
tab brings it back.

#### Several games side by side

Open a tab's menu and choose another tab under **Show beside**. Up to four games share the
window. They sit side by side while there is room for about 420 pixels each, otherwise in
rows. Click a game to type in it; its border and its tab show which one is active. A bell
or new output in any of them counts as seen.

Selecting a tab that is not on screen shows that game by itself. Selecting a shared tab
brings the others back. Choose **Show on its own** to take a game out. Which games share
the window is not saved when you close it. A script cannot resize the window while other
games share it.

Drag the gap between two games to give one of them more room, or double-click it for even
sizes. With the keyboard, press Tab in the tab bar until the gap is marked, then use the
arrow keys, Home or End. Enter gives even sizes and Escape returns to the game. M*st
remembers the sizes for each arrangement, also after a restart.

#### Other windows

Script windows and map views can move to
[desktop windows of their own](../docs/user-windows.md#move-a-window-out-of-the-game).
They stay open when you switch or move tabs, and close with their game.

**Window → Always on top** in a game keeps its window, with all its tabs, above other
programs until you choose it again or close the window. Some Linux desktops, mainly on
Wayland, ignore it.

#### What the marks on a tab mean

The dot is green while the profile is connected and grey when it is not. The number after
the name counts updates with new game text, up to 99+. **!** is a script alert. Hover over
the tab for a description.

Selecting a tab clears its number. Hidden input, local command echoes and empty lines do
not count. Game text stays inside the profile.

The number at the right end of the strip counts the other profiles in this window with
unread output. Click it to jump to the next one. Alerts alone do not count.

#### Tab keys

While the strip shows, **Ctrl+Shift+F6** in the game focuses the active tab. Press it
again, or **Escape** on a tab name, to return. It pauses while a dialog is open or a
password field has focus.

The keys below need focus on the strip, so they stay free for your game while you type.

| Key | What it does |
|---|---|
| Left, Right, Home, End | move focus without switching profiles |
| **Enter** or **Space** | switch to the focused game |
| **Ctrl+Shift** with Left, Right, Home or End | move the focused tab one place, or to the start or end |
| **Shift+F10** | open the tab's menu |
| **Ctrl+1** through **Ctrl+8** | select a tab by position |
| **Ctrl+9** | select the last tab |
| **Ctrl+period**, **Ctrl+comma** | go to the next or previous unread profile, in tab order and around the ends |
| **Ctrl+Shift+Space** | go back to the previous profile; repeat to switch between the two |

Moving an inactive tab keeps the active game visible. The curved return arrow does the
same as **Ctrl+Shift+Space**. Each window tracks its own recent tabs and forgets a tab
when you close or detach it.

#### Search profiles

Press **Ctrl+F** on the strip or click its magnifying glass. Type part of a name, or
filter by unread output, script alerts or online/offline status. Up and Down go through
the matches, Enter or a click on the result switches, and Escape cancels. Previewing
matches leaves unread marks and game input alone.

**Recent** in this search, or **Ctrl+Shift+F** on the strip, lists the profiles you
visited in this window, most recent first, without the current one. You can still type
part of a name.

### Adding a game

**Find games** lists games whose owners [asked to be listed](../games/README.md). Each has a
small M\*st flag. Choose one to fill in its address, or select its star to keep it at the top.

Games listed with M\*st show the player count that MUIndex has for them.

**More games** come from [MUIndex](https://mu-index.com) ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/))
and have a grey MUIndex flag. M\*st has not checked them. The list starts with games in the language of
your system, or in English if there are none, and has the games that state no language too. Choose another language
beside the search; M\*st remembers it. Games that did not answer MUIndex for a week are left out.
If a game says it has a TLS port, **Use TLS port** fills that in; nobody has tested that port.

M\*st contacts mu-index.com when you open the tab, change the language, choose one of its games or select **Try again**.
It keeps each list for an hour and does not ask for the same one again until then, so player counts can be up to an hour old.
It may ask for up to three games listed with M\*st by name, for their player counts.
MUIndex then sees your network address, the language of the list (at first that of your system) and which game you chose. M\*st sends no names, logins or saved games.

For any other game, enter a name, and the address and port from the game's website.
**Save** keeps it. **Connect** saves a new game and opens it.

TLS is selected at first. Plain Telnet is unencrypted. For a dedicated SSH game gateway,
see [SSH keys](#ssh-keys).

The starting ports are 443 for TLS, 23 for Telnet and 22 for SSH. Most games use others,
so check with the game. If you switch **Transport** and back while editing the same host,
the port and SSH subsystem you entered come back. Only the selected connection is saved.

### Saved passwords

Set **Sign in** to **Saved password** and enter the login name and password. M*st never
keeps them in the profile:

- **Windows:** in the Windows Credential Manager.
- **Linux:** in the system keyring, such as GNOME Keyring or KWallet. If it is locked, it
  asks you to unlock it when you connect. Without a keyring, or without the `libsecret`
  library, M*st says so and saves nothing. You then type the password in the game.

The [Android app](../mobile/android/README.md#games) has its own store.

Other programs running as you can read both while they are unlocked.

- They stay on this PC for your user account. A portable copy, backup or profile export
  does not contain them.
- They belong to that profile, host, port and transport. If you change the server, M*st
  asks for the password again.
- Telnet sends the password unencrypted, so you have to tick a warning before one is
  saved.
- **Forget password** deletes the saved login. So does removing the profile or saving it
  with another server. Renaming keeps the login.

M*st sends the name shortly after the game's first text. It sends the password once per
connection, and only when the game hides typing or shows a password prompt. Scripts,
history, transcripts and recordings do not receive the password. After a disconnect,
reconnecting logs in the same way.

If the game asks again or hangs up right after it, M*st stops logging in for you and says
so. Type the password yourself, or correct it on the connection page. If you type before
the login has finished, the rest is also left to you.

**Browser passkey** signs you in on a website instead. For [Tsunami](../docs/passkey.md)
M\*st knows the site. For another game that offers it, enter the game's **Sign-in site**,
an `https` address. It needs TLS and UTF-8 and does not work through a proxy. The site
stays with that server: another address asks for its own site. It is stored in
`passkey-sites.json` beside `connections.json`; an older M\*st ignores that file and lets
you type your login.

SSH signs in with your key.

### Around the launcher

The launcher opens on **Connect to**, with your saved profiles under **My games**. In a
narrow window, open **Games** to see them and updates. Before it confirms a save, it reads
the transport, host and port back from disk.

If a script or package breaks a game when it opens, tick **Safe start** beside
**Connect**. The game then opens once with
[none of them running](../docs/automation-editor.md#safe-start).

**Options** holds the Session settings. Scripts, Map and Replay join it once the profile
has been opened for the first time, or if it already uses them.

Ctrl+1 returns to Connect to, and Ctrl+2 through Ctrl+5 open the options. On a tab, use
the arrow keys or Home and End. Ctrl+S saves and Ctrl+Enter connects.

### Picture and colour

Under **Options → Session**, choose a picture and one of eight colours for a saved game.
They show in **My games** at once, without **Save**. PNG, JPEG, WebP, GIF and BMP files
work. M\*st keeps a small PNG copy and does not change your file.

As an **Icon**, the picture takes the place of the letter. As a **Background**, it fills
the tile behind the name, and its edges are cut off where the shape differs. **Remove
picture** brings back the letter, or the badge of a listed game, and **Auto** the usual colour.

Both move along when you rename the game. Its other files stay in the old folder.

### Settings, files and recording

In the game:

- **Options → Preferences**: encoding (**Connection**) and rejoining wrapped lines (**Main
  display**).
- **Toolbox → Script editor** (Alt+E): triggers, aliases, timers, scripts and keys. **Save
  and apply** updates the current game and saves to the automation file you set, or to the
  profile's `mist-automation.json`. See
  [the automation editor](../docs/automation-editor.md).
- **Toolbox → Package Manager**: packages.
- **Log → Record**: transcripts and replay recordings.

Only choose packages and automation files you trust. Their code can access local files.
M\*st loads automation on startup and saves changes during play.

In the launcher, open **Session** to set the character name and server encoding. A
[command history file](../docs/preferences.md) keeps the ordinary commands you type in the
main input line, as plain text, from one session to the next.

In normal mode, use absolute paths for optional files and directories. On Linux and
Windows, **Browse…** opens a file or folder chooser. On other platforms, type the path.

The chooser picks existing files for maps, automation, command history and replays. To
start a new history or automation file, type its path. In **Record this connection**,
enter a new filename in an existing folder. **Browse…** only fills in the form, and
cancelling changes nothing. **Connect** starts recording and **Open replay** starts
offline playback. Their paths are never saved in the connection list.

To test the native chooser under Xvfb with xdotool and xclip, run

    xvfb-run -a python3 desktop/picker_smoke.py desktop/target/debug/mist-desktop

## SSH keys

On **Connect to**, select **SSH** and enter the gateway host, port and SSH user. Then
choose where your key is:

- **SSH agent** for keys loaded in your local agent.
- **Private key file** to browse to an existing private key or paste its absolute path,
  such as `\\wsl.localhost\Ubuntu\home\player\.ssh\id_ed25519` on Windows. Your account on
  this computer must be able to read it.

The launcher remembers the path in `ssh-identities.json`. It does not copy the key into
portable data. The path stays local when you export a server or duplicate a profile.

For Tsunami use `tsunami.thebigwave.net` or `thebigwave.net`, port 22 or 2222 and
subsystem `telnet@thebigwave.net`. The user is your account name for the account menu, or
`character@account` to enter one character. A character-only key needs the second form. If
the gateway refuses the subsystem, M\*st uses its plain shell and says so in the game
window.

Only connect to game gateways. A general SSH shell can run what you type in the game as
system commands.

### Make a new key

Choose **Generate a key pair…** under **Private key file**. Pick a new filename in a
private local folder (NTFS on Windows). Enter and confirm a strong, unique passphrase of
at least 12 characters. You get an encrypted Ed25519 private key and a matching `.pub`
file. Existing files are never overwritten.

Copy the public key to the game's account page and save the connection. Keep the private
key and passphrase safe. The launcher cannot recover a lost passphrase.

### The game's host key

On first connection, compare the fingerprint with the one the game's operator publishes
before you choose **Trust and connect**. If the key changes later, the connection is
blocked.

All profiles share the [SSH host keys](../docs/terminal.md#ssh) you trust, in the host
configuration directory. If that file doesn't exist yet, Mist takes over the first profile
pin file it finds when connecting. If both exist, Mist warns you and uses the host file.
Lua scripts with your file permissions can still alter it.

An encrypted key asks for its passphrase before Lua starts. The passphrase is never saved
to the profile. If retries are enabled, the unlocked key stays in memory until the session
process exits.

For an end-to-end local test with Python asyncssh and xdotool installed, run

    MUD_CLIENT="$PWD/target/debug/mist-client" xvfb-run -a python3 desktop/ssh_smoke.py desktop/target/debug/mist-desktop

## Preview a map and choose a starting room

Set a profile name first, so M\*st can find that profile's saved location. Under **Map**,
choose or enter a `.dat`, `.json` or `.xml` map and press **Preview map and choose room**.
A map XML file is different from a Mudlet automation export.

The preview works offline. It reads a regular file up to 128 MiB without connecting,
running Lua or changing the map.

Search by room ID, room name or area name. The list shows the first 80 matches, with exact
IDs and matching saved locations first. To browse, clear the search and press **Search**.

- **Use room** fills in the Room ID field.
- **Use saved location** clears that field again.
- **Cancel** keeps the previous choice.

Choose **Save** in the launcher to remember the path and the room ID, if you chose one.

The preview is only for information. Each search and launch reads the map again, so map
changes can affect where you start.

Run the same read-only check in a terminal with
`mist --terminal --inspect-map /path/to/map.dat Harbour "pier"`. Use `""` for an empty
search.

## Run a trusted Lua startup script

1. Expand **Scripts → Lua startup script** and enter the path of one UTF-8 `.lua` source
   file up to 2 MiB. Use an absolute path or a path within portable data.
2. Read the file in an editor you trust.
3. Choose **Review script**, check the path, size and SHA-256 digest, then choose **Trust
   this version**.
4. Use **Save** to remember it or **Connect** to use it once.

The script runs after packages, before the connection event. Offline playback, rewind and
profile resets can also run it.

Lua code can send commands and access local files, without restriction. Only the file you
chose is checked. Review any other files it loads separately.

The launcher leaves `spawn()`, `os.execute()` and `io.popen()` disabled, also for a script
you trust. The terminal client accepts
[`--allow-spawn`](../docs/script-io.md#child-processes) for trusted code.

The path and digest are stored in `lua-compatibility.json`. The launcher checks for
changes on save and launch, and the game verifies the bytes before it runs the script. If
the script changes, review it again.

To remove the setting, clear the path and save. The file stays on disk. Duplicates and
exported server presets leave the script out.

## Packages and version checks

Some packages check the Mudlet version. M\*st reports `5.1.0-compat-mud-client` through
`getMudletVersion("string")` for connections, snapshot restores and replays. Older
profiles and imported presets do the same. The network handshake keeps the actual client
identity.

Some scripts may still need features that M\*st doesn't have. Only use packages you trust.
Give a UI package its own profile if it migrates settings from another one.

For troubleshooting, set `MUD_CLIENT_LUA_COMPAT=native` before starting the launcher to
report the native version in all its sessions. See
[Lua diagnostics](../docs/diagnostics.md#client-and-encoding).

## Restore a profile snapshot for one connection

[saveProfile](../docs/preferences.md#portable-profile-snapshots) writes snapshots as
`.json` files in the profile's `snapshots` folder. The path it returns is the XML copy,
which does not work here.

Only use snapshots you trust. Their Lua can send commands and read local files.

1. Select a connection or enter a destination.
2. Expand **Scripts → Restore a snapshot**. Choose **Recent snapshots…**, or enter the
   path of the file in **Restore a saved profile once**.
3. Choose **Review snapshot…** and check the destination, the resolved path and the counts
   of settings and automation entries. Folders count as entries.
4. Choose what to restore: settings, scripts, triggers, aliases, timers, keys, buttons,
   stopwatches. All start ticked. Clear the ones you don't want.
5. Choose **Restore and connect**, or press Escape to cancel.

Categories you leave unticked keep their usual definitions. Your normal automation file is
not changed. To keep a new snapshot, use `saveProfile()` in the game.

The form still controls the server, transport, map, packages, history and recording.
Packages load after the snapshot and can override settings. **Save**, **Connect** and
**Open replay** ignore the snapshot field.

### Compare a snapshot with your usual rules

The review compares with your usual automation file. At first it shows only counts:
additions, removals, edits and changes in order for each changed category. Expand **Review
aliases by name**, or the same section under another changed category, to load its names.

- Edited entries show which fields would change, including group, Lua source, rule data,
  options and stopwatch state. The Lua source and rule patterns themselves are not shown.
- Entries match by exact name and occurrence within their category, so a renamed one
  counts as a removal and an addition. Stopwatches match by ID.
- Positions start at 1 in each file. A dash marks an entry that is not in that file.
- **Enabled** or **disabled** is the rule's own switch in the snapshot. A disabled parent
  still blocks it.
- Edited and reordered entries can appear twice.
- The list shows up to 100 changes per category and 100 characters per name.

Two buttons tick categories for you. Both leave settings unticked.

- **Select changed** picks all automation categories that differ.
- **Additions only** picks whole categories that add entries and keep the existing entries
  and their relative order. It skips mixed categories entirely.

The summary updates as you change the selection. It flags entries that would be edited,
left out or reordered for this session.

The launcher accepts regular version 1 JSON files up to 8 MiB. The client checks the
reviewed file's SHA-256 digest before applying any settings, and validates the settings
and automation when it loads them. If the snapshot or your usual automation file changes,
open the review again. The counts can't tell you that the Lua is safe.

For a native test on Linux with xdotool, xclip and Python GTK bindings, run

    xvfb-run -a /usr/bin/python3 desktop/snapshot_smoke.py desktop/target/debug/mist-desktop

## Duplicate a saved connection

Save any edits you want to keep. Then select the connection, choose **Copy…** in the
sidebar and enter a new profile name. **Save copy** selects the new entry without connecting.

The copy uses the saved host, port, proxy (without its password), transport, retry policy,
encoding and line wrapping. To use the same map file and starting room for both profiles,
tick **Share map and starting room**. It is off at first.

Package and asset references are never copied. Character, history and automation start
empty, and logging starts off. For SSH, enter the user again and set up the host key
separately. If the server needs a subsystem, enter it after copying and save before
connecting.

The launcher leaves all profile files in place. It refuses names of existing connections
and names that still have profile data, such as a forgotten profile. If another launcher
changed the source, reload the list first.

To test cancellation and selective sharing under Xvfb, run

    xvfb-run -a python3 desktop/duplicate_smoke.py desktop/target/debug/mist-desktop

## Share a server preset

### Export

Select a saved connection and choose **More → Export…**. Check the destination in the
dialog and enter a new filename ending in `.mud.json`. An existing file stays untouched.
The address may identify a private server, so review the file before sharing it.

A version 1 preset contains exactly these four fields.

```json
{"version":1,"host":"game.example","port":443,"transport":"tls"}
```

Use an ASCII hostname, punycode name or unbracketed IP address, a port from 1 through
65535 and one of `tls`, `tcp` or `ssh`. The launcher rejects extra fields, repeated keys,
symbolic links and files larger than 4 KiB.

Choose an absolute path in normal mode. Portable mode also accepts paths relative to its
data directory. On Linux and Windows, **Browse…** opens a file picker.

### Import

Choose **More → Import…**, select the file and click **Review**. Check that you trust the
address and transport. Plain TCP is unencrypted. Enter a new profile name, and your own
user for SSH. Names of existing connections and names with profile data on disk are
refused. M\*st saves the address you reviewed, even if the file changes in the meantime.

Saving selects the new profile without connecting. Reconnect and logging start off. Preset
files leave out character details, SSH and proxy settings, packages, automation, maps,
history and other local preferences. Before you use the game, set any SSH subsystem it
needs and set up trust in the host separately.

Run the native round-trip check under Xvfb with xdotool.

    xvfb-run -a python3 desktop/preset_smoke.py desktop/target/debug/mist-desktop

## Portable connections

In a [portable installation](../docs/portable.md), start `mist` without arguments to open
the launcher, or `mist --terminal` for the command line. `mist` also accepts
`--check-update`, `--update` and `--rollback`, one at a time.

In **Portable mode**, the launcher keeps `connections.json` in the installation's `data`
directory. Hover over the mode indicator or open **Options → Scripts** to see the full
path. Icons come from `data/profiles/<name>/icon.png`.

The launcher and game have separate WebView directories under `data/webview`. The game
browses privately, but WebKitGTK and WebView2 can still write cache and security data
there.

### Paths that survive a move

A path such as `maps/coast.dat` means a file inside portable data. This works for maps,
automation, history, recordings and replays. Relative paths cannot contain `..`.

When you save a connection, absolute paths inside portable data become relative, so the
connection still works after a move. Other absolute paths stay as they are. The launcher
does not copy files, and does not store recording and replay filenames.

When you update a pinned package list in portable mode, archive paths inside `data` are
saved relative to that directory, even when the list itself is in a subdirectory. A
read-only launch does not change existing lists. Update old lists with the trusted
archives before you move the installation. Relative archive entries need portable mode.

## Portable updates

Expand **Updates** below the profile list to see the running release and any different
release selected for the next launch. Opening the panel only reads what is on your
computer.

- **Check for updates** verifies the signed feed without installing anything.
- **Apply update** checks again and installs the newest eligible release.
- **Apply update and restart now** shows after a check that found a release. It installs the
  release and restarts M*st. When a release already waits, the button is **Restart now**. If
  games are open in tabs, M*st asks before it closes them.
- **Roll back** shows when there is a previous release. Confirm with **Restore** to select
  it, even if the feed is unavailable. After a restart you can go back one more. The
  updater remembers the highest installed release and skips it after a rollback.
- **Remove old versions** deletes old versions, except this version, the three before it
  and any that a game still runs from. The panel shows how much space they use. This also
  happens after each update unless you clear **Remove old versions after each update**.

To use a newly selected release, select **Restart now** or start `mist` again yourself. Games in
their own windows stay open on their version. Reopen the panel to see changes made by another launcher.

**Check for updates** and **Apply update** need a trusted `updates.json` beside `mist`.
See [signed updates](../docs/portable.md#signed-updates) for setup.

Only the bundled launcher has update controls. It finds the bootstrap next to `versions/`
from its own path and checks the portable data directory before it runs a fixed
maintenance switch. The game WebView cannot run this command.

## Replay a recording

Choose a profile that has been opened before, then **Options → Replay**.

To record a game, enter a new filename in **Record this connection** before connecting.
The file includes private server messages.

To play it back, enter the path in **Offline replay** and choose **Open replay**. The new
window starts paused. [Replay controls and limits](../docs/replay.md) also apply to direct
launches with `--replay PATH`.

In normal mode, use absolute paths for recordings and replays.

## Direct launch

    desktop/target/debug/mist-desktop game.example 443 --tls

Use your game's host, with the same port, transport and profile arguments as the terminal
client. Plain TCP is unencrypted. For SSH prompts, launch from an interactive terminal.
The window opens after sign-in.

If the two binaries are in the same directory, the launcher finds mist-client beside
itself without the MUD_CLIENT override.

Closing the window asks the client to quit, so scripts receive `sysExitEvent` and the
profile is saved. A client that has not finished after five seconds is stopped. If the
client stops with an error, the launcher says so before it closes.

The launcher opens the child process's private loopback console inside a Tauri window. It
grants no Tauri capabilities to the web page. Navigation is limited to the local loading
page until the client is ready, then to the session's origin and root path.

## Checks

    cargo test --locked --manifest-path desktop/Cargo.toml -j 1 -- --test-threads=1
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

To check that a web page opened from a portable folder gets your own home folder, run

    xvfb-run -a -s '-screen 0 1280x960x24' python3 desktop/web_links_smoke.py /path/to/binaries

It uses a stand-in browser. It opens **Find games**, which contacts mu-index.com.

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

Use a private copy of a Mudlet profile you trust, or of an exported automation XML. A
profile may contain passwords, so keep the file private and outside shared folders.

1. Connect with a separate test profile.
2. Open **Toolbox → Package Manager**, choose **Install from file** and select the `.xml`
   copy.
3. Before you accept, read the actual XML in an editor you trust. Lua can read local files
   and send game commands.

The file must be UTF-8 `MudletPackage` XML up to 16 MiB. The package loader imports active
scripts, aliases, triggers, timers, keys and buttons. It leaves out disabled groups, host
settings, login credentials, maps and external resources.

Don't import the same rules from both an XML export and its archive. Changes in the game
never update the XML file. The original XML is never mounted as a Lua package resource,
but the imported code can still open local files, as all trusted scripts can.

## Manage startup packages

In the connected game window, choose **Toolbox → Package Manager** or press **Alt+O**.
Check the profile name at the top before making changes.

- **Explore** lets you search 242 pinned community packages.
- **Install from file** accepts a local `.mpackage`, `.zip` or Mudlet `.xml` file. See
  [size limits](#package-size-limits).
- **Installed** lists packages for this profile, including legacy startup packages.
  **Disable** stops a package loading but keeps its file. It stays in the list, marked
  Disabled. **Enable** shows the usual review and turns it on again.
- **Updates** shows available changes.
- **Game choices** lists the packages you always or never install from a game.
- **Make a package** saves your own rules and files as an `.mpackage`. See
  [packages a game offers, and making your own](../docs/game-packages.md).

Review the selected package and approve only Lua you trust to run on your computer. A
digest verifies the selected bytes but cannot tell you who wrote them.

Installing, disabling or enabling packages reloads the profile's Lua on the existing game
connection. Startup scripts can repeat commands, file writes and network requests.

### Old package paths

Older connections keep their package and asset paths when edited. If an old path is
invalid or you no longer trust a package, tick **Options → Session → Skip legacy startup
packages** before connecting. This option appears only on profiles with legacy paths.
**Connect** skips them once. **Save** unlinks both paths without deleting any files.

### Package size limits

Local ZIP and mpackage files can be up to 2 GiB (768 MiB in the browser version). Above 48 MiB, M*st streams the upload
to temporary storage and reads PNG images from the installed archive when they are needed.
Allow space for a temporary copy and a profile copy.

Such files can have 12,000 entries, 4 GiB expanded and 64 MiB of non-PNG files. Each
profile has a 4 GiB budget for these images. In the browser version both are 1 GiB. Catalogue downloads and command-line installs
keep their existing limits.

### From the command line

The client can also manage packages offline. Run `mist-client --startup-packages LIST` to
read the entries and revision, or append `--review ARCHIVE` for a candidate. To confirm,
append `--pin ARCHIVE SHA256 REV` or `--forget NAME REV` to the base command. Use the
exact digest and revision from the reviewed JSON response. Both file operations accept
Mudlet automation XML in place of an archive.

To test native review on Linux, put the client beside the launcher or set `MUD_CLIENT`,
then run `python3 desktop/packages_smoke.py /path/to/mist-desktop`.

## Browse transcripts

To create a transcript, open **Session → Log from connection start** and set **Log live
sessions** to plain text or styled HTML before connecting.

To read one, select a saved profile and choose **More → Transcripts…**. The most recently
modified file comes first. Filter by local date (`YYYY-MM-DD`), filename or extension.
Choose **Refresh** to pick up a new file or the latest lines from an active game.

The preview shows plain and HTML logs as text, without colours and links. Markup typed
into the game stays literal. The launcher never opens the HTML as a page. Transcripts may
contain private messages. Close the dialog to clear the preview and search.

Use **Older** and **Newer** to page through a long file. The range above the text shows
the bytes in the current page, up to 256 KiB. A single long line may span pages.

Search is literal, ignores case and covers the first 1,000 matches on this page. Enter and
Shift+Enter move between matches. If a phrase is split across pages, search for shorter
pieces.

The launcher reads `session-<time>-<counter>` and `session-<label>--<time>-<counter>`
files with the `.txt` or `.html` extension in the profile's `logs` directory, including in
portable mode. To set the label, choose a
[filename template](../docs/preferences.md#session-transcripts-and-wrapped-prose) in the
connected profile.

The launcher does not follow symbolic links. If the directory exceeds 4,096 entries
(including directory markers on Unix), move older logs to an archive outside that
directory before refreshing.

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
