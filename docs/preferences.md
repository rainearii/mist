# Profile details and command history

In the desktop connection manager, open **Options → Session**
to choose a server encoding, enter a character name or select a history
file. These fields are optional. Old connections default to UTF-8 and keep
history in memory. The character name is available to Lua without sending
a login command. The same tab can
[open a game when M\*st starts](../desktop/README.md#open-games-when-mst-starts).

The equivalent browser launch is

    mist-client game.example 443 --tls --web --profile Harbour \
      --character Pilot --encoding ISO-8859-1 \
      --history "$HOME/.mud-client/profiles/Harbour/history.json"

## Find a setting

In **Options → Preferences**, press **Ctrl+F** to search all pages.
Accents are optional. Try `camera roll` and press **Enter** to focus
the matching field. **Escape** clears the search and restores the page
you were editing. With a category button focused, **Up** and **Down**
cycle through available pages. **Home** and **End** jump to the first
and last page. Your unsaved edits stay in place while you navigate.

## Review changes before saving

Open **Options → Preferences** and edit settings on any number of pages.
**Changes** counts edited fields since you opened the dialog. Select it
to review the groups containing those fields. An amber outline marks each
edit. You can keep editing in this view. Press Escape to return to the
previous page without losing your changes.

Choose **Apply for session** to try the settings or **Save for profile**
to keep them. Protocol changes, font installation and MCP access use
separate controls and are outside this review.

## Tabs or separate windows

Desktop games open as [tabs in one window](../desktop/README.md#profile-tabs).
Choose **Window → Tabs or separate windows…**, clear **Open this profile in a
tab** and choose **Save for profile** to give a profile its own window. The
change applies the next time you open the profile.

## Search selected text on the web

**Privacy and sharing → Web search** starts off. Choose DuckDuckGo, Google or Bing
and apply or save. Select a single line of console text (up to 512 UTF-16
units), right-click and choose **Search with…**. Review the query and
provider before choosing **Open in browser**. This shares the selected
text with the provider and may leave a record in browser history. Cancel
to keep it private. Searches are unavailable during password entry and
replay. The desktop client only opens the three built-in search endpoints.

## Input line appearance

Open **Options → Preferences → Input line**. Choose **Compact input line**
to hide the idle search box and footer controls. Active recording and
emergency indicators stay available when space permits. **Options → Compact
input line** (Alt+L) toggles it for the current session. Switching compact
mode returns a script-positioned command line to the footer.

**Command rows** sets a height of one to eight rows for long commands.
Choose automatic growth to start with one row and expand as you type,
up to that limit. On older webviews the client measures the wrapped text and
adjusts the height when you type, recall history or resize. Enter still sends one command. Shift+Enter opens the multiline
editor. Password prompts and package-positioned inputs stay single-line.

Choose **Use the console font family for commands**
to follow the family chosen under Appearance, including a portable font.
The command size remains independent. Set text, background, caret and both
selection colors here. The preview uses sample words and warns about low
contrast. **Reset input colors** restores the default palette and native
selection without changing console colors. Apply for this session or save
for the profile. Script windows keep their own styles.

Under **Preferences → Shortcuts**, enable **F3 and Shift+F3** to move to
the next or previous console match. Either opens Find if it is closed.
Profile key bindings take precedence. Ctrl+F works in either mode.

Lua can read and change these live settings with `getConfig` and
`setConfig`. For example, `setConfig("compactInputLine", true)` and
`setConfig("f3SearchEnabled", true)` turn on both features.
`announceIncomingText` controls incoming console announcements.
A change to compact mode or announcements raises `sysSettingChanged`.
Save through Preferences to retain the settings across launches.

## Command bar

Hold the eye beside a password to reveal it briefly. Releasing the button
or leaving the window hides the text again. The search field is separate
from your command. Ctrl+F focuses it. Use the arrows for earlier and later
matches, **Aa** for case and Escape to return to your command.

The four buttons to the right toggle timestamps, record a replay,
log game output and pause automation. Use **Log → Record** for
recording paths and log formatting. On narrow consoles some controls
move out of view. The same actions are available from **Toolbox**,
**Log** and **Options**. Open **Help → Keyboard shortcuts** to see the bindings.

The timing readout shows `<no GA>` until the game sends a Telnet Go Ahead
or End of Record prompt marker. Hover to see which marker arrived last.
**N** measures seconds from outbound data to the next incoming read.
**S** measures seconds spent processing the latest read, including decoding
and synchronous triggers. Unsolicited game data can affect the estimate.

## Console and map display

In **Main display → Scrollback**, choose how many lines to keep in the
main console. The default is 10,000. Lowering the limit discards excess
lines as new output arrives. A changed limit sets the deletion batch
to one tenth of that limit. Package consoles keep their own limits.
**Split the screen when scrolling up** keeps the newest output in a pane
below the lines you [read back through](scroll.md#read-earlier-pages).
It is on until you turn it off for the profile.

**Blank lines** can keep all empty rows, show one per run or hide them.
This changes live display only. Search, script line numbers and the
reader still use the full buffer. Lines with spaces are preserved.
**Show symbols for control characters** displays surviving ASCII control
codes as Unicode symbols in the main console and scrollback. Tabs retain
their spacing. Codes consumed by the terminal parser are unaffected.

When package panels crowd the main log, select **Console only** in
the menu bar. This expands game output across the console workspace
and hides package widgets and docked windows. Select **Console only** again
to restore them. The toggle is local to this view and resets on reload.
Packages keep running, including any triggers that redirect or hide text.
The sidebar has its own toggle.

For a single [script window](user-windows.md#set-a-precise-position-and-size),
choose **Move…** from its docking menu to center it or enter an exact
position and size without dragging.

Windows up to 920 CSS pixels tall automatically use tighter control spacing
and line spacing when a profile reserves at least 380 pixels above and
below the console combined. This preserves the chosen font size.

Choose **Options → Preferences** (Alt+P) during play. Search by setting or select a category. **Apply for session**
updates all views of the running game. **Save for profile** also writes
`display.json` under the profile folder. The graphical client reads it
before loading snapshots, packages or startup scripts. Those can override
the settings. A conflicting edit from another process can prevent saving.
Close the profile before editing the file outside the client.

- Text size is 11 to 26 CSS pixels for the main log. The font size controls under **Window**
  adjust this view locally. Open Preferences and save to keep the new size.
  Timestamps and scrollbar visibility use the main console's Lua settings.
- **Appearance** changes the default text and background colors, including
  scrollback. Game and script colors take priority. Reset both colors to
  restore the original defaults.
- **Appearance → ANSI colors** lets you replace the sixteen standard
  colors in the main console. Each swatch previews text against the selected
  background. Changes apply to both text and backgrounds that match the
  original RGB color, including exact matches sent by scripts or truecolor
  sequences. Other colors, default text and background, package windows,
  and Lua trigger matching stay unchanged. **Reset ANSI colors** clears
  these replacements independently of the defaults. Choose **Apply for
  session** to try them or **Save for profile** to keep them.
- **Input line** controls Tab completion, selection of recalled commands,
  and whether sent commands appear in the console. The default respects
  each script’s echo choice. Only Lua can turn on forced echo.
- **Editor** lets you hide line numbers and disable Lua syntax highlighting
  independently in the in-game automation editor. Under **Lua editor colors**,
  customize the background, text and caret, line numbers, keywords, strings,
  numbers, function calls and comments. The sample follows your editor options
  and flags visible colors below a 4.5 to 1 contrast ratio. Use the light
  palette or reset to the dark defaults. Apply temporarily or save to the
  profile. System forced colors take precedence.
- **Media** controls script and game (MSP) sounds separately. The **Options**
  menu switches take effect immediately. Open Preferences and save to keep
  those choices. Alt+K temporarily mutes all audio in this view.
- **Connection → Server compatibility** lets you send LF instead of CRLF or ignore Telnet GA and EOR
  prompt markers. Leave both off unless your game needs them. Ignoring
  prompt markers can affect prompt triggers and timing.
- **Ambiguous character width** selects automatic, narrow or wide columns
  for [East Asian text](encodings.md#east-asian-character-width). It affects
  future line breaks. Existing text keeps its breaks.
- In the top-down map you can toggle grid lines, round rooms, room borders
  and numeric IDs in place of symbols. Room size is measured in tenths of
  a cell, from 1 to 9. Width 10 gives ordinary exits a two-pixel line and
  room borders a one-pixel line. The player and route keep their outlines.
- **3D preview** enables the perspective panel when the modern mapper is
  enabled. For a multi-level scene, use **Show floors → Above** and **Below**
  to show or hide floors relative to your room. Clear both to isolate your
  floor. These session choices follow your movement and leave the separate
  [terrain layers](map-tools.md#terrain-layers) unchanged. Movement still
  uses the top-down map.

## Toolbar and menu bar

A row of buttons under the menu bar opens the things you use most:
connection, triggers, aliases, timers, scripts, keys, map, notepad,
packages, errors, recording, mute, commands and preferences. Each button
does the same as its menu item and has the same picture. When the names do not fit, only the
pictures show; point at one to read its name. Narrow and very short
windows leave the row out.

Choose **Options → Preferences → Appearance → Menus and buttons** to turn
the toolbar or the menu bar off, or to change the icon size. The menu bar
can only be hidden while the toolbar is shown. Press **F10** to open the
menus when the bar is hidden. The bar also shows the connection status
and whether the connection is encrypted, so hiding it hides those too.

Scripts can add their own buttons in a separate row. See
[extension commands](toolbar.md).

## Keep game text clear of a package map

If a transparent map covers room descriptions, open **Options → Preferences →
Mapper** and check **Keep console text clear of the map**. Choose **Apply for
session** to try it or **Save for profile** to keep it. The option starts
off so packages can still draw over the console by default.

M*st keeps the package’s margins and places the main console in the largest
usable rectangle beside, above or below the map. If an overlay leaves too
little room, the map shrinks inside the box the package requested. Resizing
the window or moving the map recalculates the space. **Window → Hide package
map** restores the package’s usual text area. **Console only** hides all
package panels. The built-in sidebar and mini consoles are unchanged.

## Find and use a monospace font

Open **Options → Preferences → Appearance** and scroll to **Find a
monospace font**. Check **Show only fonts M*st can install** to narrow
the list to the 39 supported families. Hack is available offline. The
other 38 download from Google Fonts on GitHub when you click Install.
Searching the catalog and using a previously installed font work offline.

1. Select a family and click **Install for profile**. This stores the
   original typefaces and license in a `mist-font-*.zip` archive in the
   profile folder and previews the result. No administrator rights are
   needed. M*st leaves the operating system font list alone.
2. Choose **Apply for session** to try it or **Save for profile** to keep
   using it after a restart. Installation is separate from selection.
   Cancel keeps the font installed.
3. To uninstall, save a different font as your default, find the old one
   again, choose **Remove from profile** and confirm. When moving a
   portable profile, keep the font archives with `display.json`.

M*st checks byte counts and SHA-256 digests for each font and its license
before saving or loading them. A failed check leaves existing files alone.
Move a damaged archive out of the profile before reinstalling the font.

### Other fonts

**Programming Fonts** opens the online specimen. **Get font** opens a
project, release or font library page when available. Some fonts require
a purchase. Use **Copy link** to open the page in another browser.

On Windows, extract the download if necessary, then open the TTF or OTF
file and choose **Install**. Choose **Try system font** to preview it.
If the family name differs, edit **Installed family name** to match the
name in Windows Settings → Personalization → Fonts. Restart M*st if needed.
You can also choose **System font…** directly for a family outside the
catalog. A system font must be installed separately on each computer.

The [Programming Fonts catalog](https://www.programmingfonts.org/fonts.json)
supplied the names and project links. The bundled selection includes 179
regular samples with equal advance widths for ASCII space through tilde.
The preview checks local widths again. Other versions, Unicode glyphs,
bold styles and fallback characters can still differ.

## Telnet protocols

Open **Options → Preferences → Connection** during play and expand
**Telnet protocols**. The **Current** column
shows what this profile allows at the time you open the dialog. A server
can decline an option. Select **Allow** or **Off** to set a preference
for the next graphical launch. Choose **Default** to leave an option
to the client and profile scripts.

Use **Save protocols** to write these choices to `telnet-options.json`
in the profile directory. This button works independently of **Save for
profile**. It leaves the current connection unchanged. To clear all overrides,
choose **Reset selections** and then **Save protocols**. Relaunch the client
to apply changes. Settings load before snapshots and scripts, which can
override them. Terminal launches ignore this file.

GMCP and MSDP carry structured game data. Turning GMCP off allows the
older ATCP negotiation. **MCCP** is compression. Turn it
off if the game's text arrives garbled or late. It is the same setting as
`setConfig("specialForceCompressionOff", true)` in a script. MXP handles markup,
MSP handles sound, and CHARSET allows the server to negotiate an encoding.
MSSP carries server status. NAWS, MTTS, NEW-ENVIRON and MNES can share
window dimensions, terminal features or client information with the server.
**Screen reader** lets the game adapt its output by reporting screen reader
use in the MTTS mask. **TTYPE version** adds the client version to the terminal
name. Both default to off. Local speech and captions do not enable either.
See [Telnet behavior](telnet.md) for details.

If the file is malformed, graphical startup stops. Move it aside to
restore defaults. Changes made in another process can prevent a save.
Reopen the profile before editing those choices again.

## Session transcripts and wrapped prose

After connecting, open **Log → Record** to start or stop a text or HTML transcript.
To capture login as well, open **Session → Log from connection start** in the launcher and set **Log live sessions** to
plain text or styled HTML. Select **Include UTC timestamps** if desired.
Automatic logging defaults to off. **Save** remembers the choices for
this connection. The launcher skips automatic logging for offline replays.

In the graphical client, open **Options → Preferences → General → New
transcripts** to add a **Filename template**. Try `hunt-%Y%m%d-%H%M%S`.
The preview uses UTC. Use `%Y` for year, `%m` for month, `%d` for day,
`%H` for hour, `%M` for minute and `%S` for second. Templates accept up to
48 ASCII characters including letters, digits, hyphens, underscores and
these date fields. Every new transcript keeps the `session-` prefix, a
unique numeric ID and the appropriate text or HTML extension. Clear the
template to restore default names. Changes leave active files alone.

Lines wrap at the width of the window. To wrap sooner, open **Preferences →
Main display → Word wrapping** and set **Wrap lines at (columns)** to a width
from 20 to 500. A width that does not fit the window has no effect. Games that
ask for the window size are told the width in use, so tables and rules they
draw fill the same space. Text already on screen keeps its line breaks when
the window changes size. A script can choose its own width with
[`setWindowWrap`](format.md#wrap-long-lines).

To rejoin prose the game wraps at a fixed column, open **Preferences → Main
display → Word wrapping** and set **Rejoin lines at column** to a width from 20 to 500. Apply it to
the current session or save it for the profile. Clear the field to disable
rejoining. If the launcher has an older width override, clear it in
**Session** and save the connection to let the display setting take effect.
This applies to both live and replay sessions. It changes the text that
triggers and logs receive. See [console behavior](console-port.md).

The command-line equivalent for HTML logging and an 80-column game is

    mist-client game.example 443 --tls --profile Harbour \
      --log html --log-timestamps --undo-server-wrap 80

Use `--log text` for a plain transcript. Command-line replay can also
use these options to make a transcript from a recording.

Each launch or profile reset with automatic logging creates a fresh file
in the profile’s `logs` folder before startup packages and scripts run.
A failed launch can leave a partial log. Reconnecting within the same
session keeps writing to the same file. Scripts can still change the
settings and stop logging. **Keep logs private.** They can include chat,
game output and data written by scripts.

These choices live in `session-settings.json` alongside `connections.json`.
An older launcher still reads the regular connection list and ignores the
extra file. A changed connection must match the saved record exactly
before the launcher applies its logging and wrapping preferences. An edit
in an older release therefore leaves automatic logging off for that
changed connection. Saving from the current launcher clears stale entries.

## Search and manage history

Up and Down in the command line walk through earlier commands. With text
typed, they visit only commands that start with it, in the same upper or
lower case, and select the part they filled in: `wh` then Up gives `who`.
Up again finds an older match and Down returns to what you typed. If nothing
matches, the line stays as it is. Package command lines work the same way.
Clear **Select commands recalled with ↑ and ↓** under **Input line** to walk
through every command instead, whatever is typed.

In the main command line press **Ctrl+R** or choose **History**. Type part
of a command to filter the list. The newest match appears first. Use the
arrow keys to select an entry. Press Enter or click a command to replace
your draft for editing. Submission takes a separate Enter in the command
line. Escape keeps your original draft. Script shortcuts take precedence.

**Remove selected** and **Clear all** affect the current window by default.
Check **Manage saved file separately** to edit the persistent list instead.
Confirm the change when asked. Clear all includes entries outside the
filter. Removing an entry from disk leaves recall in existing windows
intact. Remove it from those windows separately. This does not erase
transcripts or backups. Hidden input closes the picker and clears its
filter. File controls require a configured history path. The list manages
the main command line. The saved limit applies to each opted-in line.

With **Manage saved file separately** checked, set **Saved command limit**
and choose **Apply limit**. Each file defaults to 100 commands. Lowering
the limit immediately removes older entries beyond it, including filtered
ones. Setting zero clears the saved commands and keeps saving off across
restarts. Choose 1–100 to resume saving future commands. M*st never copies
your window's recall list into the file. The main file records the limit
and retained main commands together. Reducing the limit also trims named
files, including those paused. If the change is unconfirmed, check the files before
assuming commands have been removed or saving has stopped.

Older clients that only accept the original file format cannot open a file
with a custom limit or saved per-line settings. Choosing 100 resets
the limit only. To keep persistence off in an older client,
remove the path from the launch settings.

## What gets saved

With a history file, the main command line restores up to 100 commands on
startup. The combined text limit is 64 KiB. The client ignores empty lines
and consecutive duplicates. Each accepted entry updates the file before
alias expansion. Commands sent by scripts or the mapper and hidden password
input are excluded.

Package command lines start with saving off. With a history path configured,
a script can opt in a specific field with `setSaveCommandHistory("chat", true)`.
Each opted-in field has its own recall list and its own private file next
to the main file. For example, `history.json.line-` followed by a SHA-256
digest identifies one field without using its name as a path. Mist tracks
up to 256 named lines per history file. Each uses the same command and
byte limits as the main line. Keep the files together when moving profiles.

**History files contain plain text.** If the server does not request hidden
input, the client cannot tell a password from any other command. Leave the
history path blank if you might type sensitive information in ordinary mode.
Only open the private console link in trusted views. A connected view can
read saved history. The same history file works on an interactive Unix
terminal or Windows console. Omit `--web` in the example above. Up and Down
recall visible commands. Piped input cannot use saved history.

Choose a separate file for each profile, character and server. The file
records the profile name, host, port, character name and SSH username. A
mismatch prevents startup with that file. Choose another path after changing
these details. Existing files must be valid history JSON. If another process
updates the file during play, the client stops saving to avoid overwriting
the other process's changes.

```lua
local enabled, reason = getSaveCommandHistory()
echo(reason .. "\n")
if enabled then
  setSaveCommandHistory(false)
  -- Re-enable later with setSaveCommandHistory("main", true).
end
```

The Lua switch persists for that command line. Turning it off stops future
saves and leaves existing commands on disk and in the open tab's recall list. Scripts cannot enable
persistence unless a history path was supplied at launch and the saved limit is positive.

## Lua profile queries

- `getCharacterName()` returns the configured name or nil and a diagnostic.
- `setProfileInformation(text)` writes up to 64 KiB of UTF-8 to
  `description.txt` in the profile directory. Read it with
  `getProfileInformation()` and clear it with `clearProfileInformation()`.
  Writes and clears accept only the current profile name. Reads can also
  look up sibling profiles by name.
- `setProfileIcon(path)` copies a local static PNG to `icon.png` in the
  active profile. Use a regular file up to 2 MiB and 512 × 512 pixels.
  A missing, malformed or oversized image leaves the current icon intact.
  `resetProfileIcon()` removes the saved copy. Both functions return true
  on success or nil and an explanation on failure. The desktop launcher
  shows the icon in the list of saved games, where the player can
  [choose one too](../desktop/README.md#picture-and-colour). Reselect
  the profile or reload the list to pick up changes. Profiles launched
  with a custom `--home` path are outside the launcher's profile directory.
- `getProfileStats()` reports total, temporary and locally enabled items
  in the trigger, alias, timer, key and script trees, including groups.
  `triggers.patterns` gives total and active pattern counts. Worker pool and
  GIF statistics are unavailable.
- `getProcessID()` identifies the game process. On Linux, `getOS()` returns
  the OS name, distribution version, distribution ID and architecture.
  Other systems return the OS name, an unknown version and architecture.

## Focus, alerts and notifications

**General → Notifications → Mark background tabs on new game output**
controls the unread indicator on desktop tabs and the browser title. Return
to the tab to clear the title marker. Blank lines, prompts, local echoes
and hidden input do not count as new output. Turn it off for a quiet
background session while keeping script alerts available. Lua can change
this setting with `setConfig("alertOnNewData", false)`.

The browser and desktop console report whether their document is visible
and has keyboard focus. This applies to the whole view, including the map
and command line. For example, use this trigger to mark an inactive tab
when a party member calls for help.

```lua
tempTrigger("[Party] Help", function()
  if not hasFocus() then alert() end
  showNotification("Party", "A teammate needs help", 8)
end)
```

- `hasFocus()` starts false until the first view reports focus. Changes
  arrive asynchronously. Use one view per session since the last report
  wins. Closing the browser abruptly can leave an outdated value.
- `alert(seconds)` marks an unfocused game in the document title until
  focus returns or the interval expires. Omit the duration or pass zero
  to wait for focus. A fixed desktop window title may hide this indicator.
- `showNotification(title, message, seconds)` displays a dismissible
  plain-text card in the game and returns true. No system notification
  permission is needed. Omit the message for a title alone. Cards last
  five seconds by default, at least one second and at most one day.
  Up to four appear together. Title and body limits are 512 and 4096
  UTF-8 bytes. Dismissal is local to the view.
- In terminal mode `hasFocus()` returns false, `alert()` has no effect
  and `showNotification` returns nil and a diagnostic.

Mist uses the same title mark and card to tell you that a lost game is back. It does
so when you are not looking at Mist and the connection has lasted five seconds.
There is one alert until you look again. A connection you opened yourself gives none.

## Profile lifecycle

`getProfiles()` returns a fresh table keyed by profile name. Entries have
a description, a loaded flag, and a host and string port when configured.
The current profile also includes its connected flag. A default profile
includes the launcher's saved connections. A custom home reports only the
current profile. Profiles opened through the same desktop launcher report their loaded
state asynchronously. Only the current process has connection details.

`getProfileTabNumber()` returns 1 for the single graphical session or nil
and a diagnostic in the terminal. `closeProfile()` requests a clean exit
for the current session. An optional name must match the current profile.
`closeMudlet()` also closes this game process. The launcher and other game
windows remain open. Neither command deletes saved files.

## Portable profile snapshots

Call `local ok, path = saveProfile()` to write a Mudlet XML profile in
`current/yyyy-MM-dd#HH-mm-ss.xml` and a Mist JSON snapshot in `snapshots`.
The returned path points to the XML file. Saves in the same local second
share the XML name. Mist retains earlier timestamps. Each file is published
atomically, so a failed XML write can still leave a complete JSON snapshot.

For a named XML export use `saveProfile(nil, "travel.xml")` or
`saveProfile(getMudletHomeDir() .. "/exports", "travel")`. A folder
without a filename uses a timestamp. For a JSON snapshot use
`saveProfile(nil, "travel.json")`. The existing shorthand
`saveProfile(nil, "travel")` also writes JSON. A dotted name such as `v1.2` becomes `current/v1.2.xml`,
following Mudlet's suffix rule. Keep destinations inside
the profile directory. Linked folders, linked targets and unrelated
existing files are refused.

XML carries portable console and protocol settings, named automation and
the supported scalar and table values selected with `remember()`. When a variable exceeds the depth, entry or byte budget, the export skips
the excess and records a script warning. The XML
tree cannot preserve cycles or shared references. Variables you ticked in
[Toolbox → Variables](variables.md) are included. Which ones you hid is not. One-shot and wall-clock schedules
are disabled in XML to prevent accidental repetition. Keep the JSON snapshot
for Mist-specific automation options, timers and stopwatches. Use
`saveVars()` for Lua tables that need cycles preserved.

The Host section omits credentials, proxy and server details, log locations,
package paths and authentication settings. Scripts and selected variables
can contain sensitive text. Review a profile before sharing it.

The **Settings** category also restores the main Lua console's font family,
point size, four borders, border colour, wrap width and both wrap indents.
The launcher counts these as one settings entry. If a font is unavailable,
the destination keeps its default family. Indents must be between 0 and
4096 columns. These values apply at startup before package scripts run.
A wrap width of 100 is the default and means the width of the window.
Scripts can subsequently change them. Web display preferences stay separate.
Snapshots from earlier builds without this entry still load. Older clients
that reject unknown fields cannot read snapshots with the console entry.

Load a trusted snapshot at startup with `--snapshot PATH`. This reads
the file once before packages and modules start. Saved scripts run in
the usual automation startup phase. In the launcher, open **Restore a
snapshot**, choose **Recent snapshots** or browse to a file, then review
the counts. Settings, scripts, triggers, aliases, timers, keys,
buttons and stopwatches can be selected independently. The list shows up to 20
recent JSON files from the first 4096 entries in this profile’s snapshots folder.

**Select changed** checks only automation categories that differ from
the profile’s usual automation file. The launcher compares the definitions
locally, including Lua, patterns, options, order and stopwatch state, so
a category can differ even when both counts match. A missing file counts
as empty. If the file cannot be read or parsed, comparison is unavailable.
Settings and startup packages are outside this comparison. Select settings
separately if needed. Review empty categories before restoring.

For example, `--snapshot PATH --snapshot-parts triggers,aliases` replaces
those two categories, including their groups, for one connection. An
empty category clears its entries for that session. Unchecked categories
keep their usual definitions, including those from an explicit
`--automation` file. Restored automation does not write back to that file.
Omit `--snapshot-parts` to restore everything.

This is the Rust client's versioned JSON format. It stores canonical
config keys and the same definitions and persistent stopwatches as
`--automation`. It excludes the map, package references, credentials,
history, temporary callbacks, live variables and window layout. Script
source can itself contain private information. The limit is 8 MiB.

## Select a local file or folder from Lua

On Linux and Windows desktops, trusted scripts can call
`invokeFileDialog(fileOrFolder, title[, location])`. Use true to open an
existing file and false to select a directory. An existing local directory
sets the starting location. If omitted or unavailable, the chooser starts
in the profile directory when present, otherwise the system chooses the location.

```lua
local path, why = invokeFileDialog(true, "Choose a map", getMudletHomeDir())
if not path then
  echo(why .. "\n")
elseif path ~= "" then
  echo("Selected " .. path .. "\n")
end
```

The chooser returns one absolute UTF-8 path. Cancel returns an empty
string, as does the Linux five-minute timeout. Errors and unsupported environments,
including terminal and standalone browser sessions, return nil and an
explanation. Titles accept up to 512 UTF-8 bytes without control characters.
The call blocks the session until it returns, so long waits may interrupt
a live connection. Only select files you intend to expose to the script.

Windows uses a Common Item Dialog on a dedicated thread in the game
client, with no automatic timeout. On Linux a separate GTK 3 helper exchanges the request and reply over a private
socket and terminates with the session process. No WebView command opens
the chooser. Linux must allow access to the desktop parent's executable
through `/proc`.

To check file selection and cancellation with a local test server, set
`MUD_CLIENT` to the matching host binary and run
`xvfb-run -a python3 desktop/file_dialog_smoke.py desktop/target/debug/mist-desktop`
from the repository root with xdotool installed.

## Events between desktop profiles

Open the games from the same connection manager and keep the manager
running. Its private process pipes route events to other live game
processes. Replays, independently launched games and other managers
are isolated. No extra network port or shared event file is used.

```lua
-- In the receiving game
registerAnonymousEventHandler("PartyReady", function(_, room, sender)
  echo(sender .. " is ready in room " .. room .. "\n")
end)
-- In another game launched by the same manager
raiseGlobalEvent("PartyReady", 42)
```

`raiseGlobalEvent` appends the sender's profile name, excludes the sender
and accepts up to 128 arguments after the name. Strings preserve binary
data. Finite numbers, nil and booleans are also supported. Each encoded
message must fit in 63 KiB. This is best-effort delivery with bounded
queues. A true result does not mean anyone received the event. Use
distinct event names and treat arguments from other scripts as untrusted.
Do not send passwords or credentials.

`setActiveProfile(name)` asks the desktop to focus a loaded game. A window
manager may decline. `loadProfile(name)` asks the launcher to show a
request to open a saved profile. Select **Review**, verify the settings
and click **Connect**. A true result means the request was queued. Only
one outstanding request is shown at a time. Offline loads are unsupported.
Use exact profile names.

## Reset the running profile

`resetProfile()` queues a Lua restart after the current callbacks return.
On success the new VM receives `sysLoadEvent` with the second argument
false. No new game connection is opened. The existing socket, compression
stream, negotiated protocols, room data, configuration, permanent
automation and persistent stopwatches carry over. The main console keeps
its text and colours. Links made by the old scripts become plain text.
Reset clears temporary rules, widget state, globals, the contents of other
consoles and the input draft.
Graphical clients reload the game view.

The host rereads the startup packages, modules and script from disk.
Use trusted paths. Make startup code that adds permanent definitions
check for existing names first. Reinstall session-only modules if needed.
Handlers for `sysConnectionEvent` do not run again. Initialize live
integrations in the reset handler if necessary.

A queued request returns true. Startup, offline playback, shutdown and
nested requests return false. The host discards a pending reset during
hidden input. A load failure reports a diagnostic and leaves the old VM
in service. File writes and other external actions performed by startup
scripts cannot be undone. Lua timer tests and waits are described in
[Scripts](scripts.md#delays-and-event-tests).

## Isometric terrain preview

Open **Options → Preferences → Mapper**, select **Use terrain tiles in 3D
preview** and save. Open **Map** with a mapped room selected by the game.
Look for **3D map** below the local map. Uncheck terrain tiles to restore
the multi-floor perspective view.

The preview shows one nearby floor at a time. The gold marker identifies
your room. Use the floor selector, rotation arrows and zoom buttons to look
around. **Fit** returns to your floor and resets rotation and zoom.
**Expand** opens a larger view. Hover over a tile for its room and
environment ID. Paths show connections, including one-way exits without
direction markers. Arrows indicate connections between floors.

Select an arrow tile or choose **Stairs** to inspect linked rooms on
other floors. The preview outlines the landing and draws nearby known
tiles. Use the previous and next arrows to browse links. **View Z** centers
the map on the outlined landing. **Cancel** leaves the view unchanged.
A link can be one-way. These controls never send movement commands.

M*st reuses locally drawn tiles for roads, water, trees, buildings and
open ground. A Lua package can assign a style by environment ID, for
example `setMapEnvironmentKit(301, "water")`. Otherwise M*st can use
[live terrain](map-tools.md#live-terrain) for the player room when
enabled. The fallback uses a known environment color as a hint or
a hatched tile for unknown terrain. No room images
or additional server messages are required. The preview leaves package
mapper widgets unchanged.

## Interface theme

Choose **Auto**, **Light** or **Dark** with **Theme** in the connection manager,
or in any game under **Options → Preferences → Appearance → Interface mode**.
It is one setting. A change shows in the connection manager, the tab bar and
every open game within a second, whether you apply it or save it. Auto is the
initial choice and follows system changes while the client is running.

The choice is in the file `theme` beside `connections.json`. Older versions kept a
mode for each game. The first start takes over the one from the game you played
last, going by the newest file in its profile folder. Games without a saved mode
do not count. If no game has one, the connection manager keeps its own. The old
modes stay in the profiles, and M\*st ignores them.

A game started without the connection manager, and the browser version, keep a
mode for each profile. They start in Auto. Apply it for this session or save it
for the profile.

Changing modes preserves custom console, input, ANSI and Lua colors.
Package artwork and script-defined styles stay under the package's control.

## Menu language

In the connected client, open **Options → Preferences → General → Menu language**.
Choose English (the default), Español or Deutsch. Apply changes for this session
or save them for this profile. To switch back, look for **Opciones → Preferencias**
or **Optionen → Einstellungen** and select English in the first category.

The translation covers the menu bar, settings navigation, section headings,
profile controls, Telnet protocol options and MCP warnings. Font search, installation, removal and
local font checks follow the menu language. This also applies to shortcut
assignments and conflicts, ANSI colour names, contrast warnings, log
filename previews and IRC validation messages. Font names, license titles and
diagnostics from the host retain their original wording. The launcher, editing tools, some dynamic
content and some help text remain in English. Game text, profile names, scripts and package content are
unchanged.

## Menu shortcuts

Open **Options → Preferences → Shortcuts**. You can assign keys to 44
actions, including individual automation tabs, Highlights, command history,
fullscreen and font size. The other 32 actions start unassigned so
existing bindings keep working. To find an assigned combination, type it
in **Find in settings** and press Enter to focus that action.

Choose Alt or Ctrl+Alt with
a letter or a digit for each action. Letter bindings can also include
Shift. Use the number row for digits. The numeric keypad stays available
for Alt codes and profile bindings. Function keys F4, F8, F9 and F13–F24
can be assigned alone or with Shift. Other function keys stay available
to the browser, screen reader, search and menus. Choose **Unassigned**
to remove its binding. **Reconnect** (Alt+R) works once the game has closed
the connection. Resolve duplicate choices before saving. **Restore
default bindings** resets the draft. Apply changes for this session or
save them for the profile. F10 opens the menu even if Preferences has
no binding.

**Find an action** keeps Ctrl+K and **Emergency stop** keeps Ctrl+Alt+S.
Disabling menu shortcuts leaves emergency stop available. Profile keys
take priority. The client skips menu shortcuts during password entry,
text composition and open dialogs. Some desktop environments reserve
shortcuts before the client receives them.

## Settings compatibility review

Compared the connected settings with the Mudlet profile preferences
screens and the configuration keys in Mudlet's `TLuaInterpreter::getConfig`.
A similar control does not imply the Lua key is implemented.

| Area | Available in M*st | Remaining differences |
| --- | --- | --- |
| General and logging | Notifications, HTML or text, timestamps, UTC filename templates, web search and menu language | Sample scripts and host diagnostics retain original wording |
| Appearance and display | Font selection, ANSI palette, wrapping, widths, scrollbars, buffer limits, blank lines and control symbols | Terminal parser consumes recognized control sequences |
| Input line | Compact mode, colors, completion, history selection and saved limit, echo, clearing and automatic command rows | Password fields stay single-line |
| Editor | Text size, wrapping, indentation, line numbers, editable syntax colors and [Lua completion](automation-editor.md#lua-completion) | Draft completion tracks active blocks but approximates incomplete code and multiline `until` conditions |
| Mapper | Grid, IDs, borders, zoom, terrain outlines and saved perspective floor switches and camera angles with magnification | Terrain tiles use separate controls |
| Connection and privacy | Protocol switches, encoding, password reveal control and [Discord status](discord.md) | Blanket TLS error bypass and permanent unmasking are deliberately excluded |
| Accessibility | Incoming announcements, output review shortcuts, script speech captions, reduced motion, blinking text, button and icon size, focus outlines and optional screen reader advertising | Server response varies |
| Chat and shortcuts | [IRC chat defaults](irc.md), separate sharing tools, 40 configurable menu shortcuts including function keys | Reserved browser and navigation keys |
