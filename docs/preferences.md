# Profile details and command history

In the launcher, open **Options → Session** to enter a character name, choose a server
encoding or set a history file. All three are optional. Old connections default to UTF-8
and keep history in memory. Lua can read the character name, but no login command is sent.
The same tab can
[open a game when M\*st starts](../desktop/README.md#open-games-when-mst-starts).

The equivalent browser launch is

    mist-client game.example 443 --tls --web --profile Harbour \
      --character Pilot --encoding ISO-8859-1 \
      --history "$HOME/.mud-client/profiles/Harbour/history.json"

## Find a setting

In **Options → Preferences**, press **Ctrl+F** to search all pages. Try `camera roll` and
press **Enter** to go to the matching field. Accents are optional. **Escape** clears the
search and returns to the page you were editing.

On a category button, **Up** and **Down** cycle through the pages, and **Home** and
**End** jump to the first and last. Your unsaved edits stay.

## Review changes before saving

You can edit several pages before saving. **Changes** counts the fields you edited since
you opened the dialog. Select it to see and edit those groups, with an amber outline
around each edit. Escape returns to the previous page and keeps your changes.

Choose **Apply for session** to try the settings or **Save for profile** to keep them.
Protocol changes, font installation and MCP access have their own buttons and are not
included.

## Tabs or separate windows

Desktop games open as [tabs in one window](../desktop/README.md#profile-tabs). To give a
profile its own window, choose **Window → Tabs or separate windows…**, clear **Open this
profile in a tab** and choose **Save for profile**. The change applies the next time you
open the profile.

## Search selected text on the web

This is off at first. Under **Privacy and sharing → Web search**, choose DuckDuckGo,
Google or Bing and apply or save.

Then select a single line of console text (up to 512 UTF-16 units), right-click and choose
**Search with…**. Check the query and provider, then choose **Open in browser**. This
shares the text with the provider and may leave a record in browser history. Cancel keeps
it private.

Searches are unavailable during password entry and replay. The desktop client only opens
the three built-in search endpoints.

## Input line appearance

These are under **Options → Preferences → Input line**. Apply them for this session or
save them for the profile.

- **Compact input line** hides the idle search box and footer controls. Active recording
  and emergency indicators stay when there is room. **Options → Compact input line**
  (Alt+L) switches it for the current session. Switching it moves a command line that a
  script placed elsewhere back to the footer.
- **Command rows** sets a height of one to eight rows for long commands. Tick **Grow from
  one row up to the chosen number of rows** to start with one row and expand as you type.
  On older webviews M\*st measures the wrapped text and adjusts the height when you type,
  recall history or resize.
- **Use the console font family for commands** follows the font chosen under Appearance,
  including a portable font. The command size stays separate.
- **Input line colors** sets text, background, caret and both selection colors. The
  preview uses sample words and warns about low contrast. **Reset input colors** restores
  the default palette and native selection without changing console colors.

Enter still sends one command. Shift+Enter opens the multiline editor. Password prompts
and inputs placed by a package stay on one line. Script windows keep their own styles.

### Find with F3

Under **Preferences → Shortcuts**, tick **F3 and Shift+F3 find next and previous console
matches**. Either key opens Find if it is closed. Profile key bindings come first. Ctrl+F
works either way.

### Change these from Lua

Lua can read and change these live settings with `getConfig` and `setConfig`. For example,
`setConfig("compactInputLine", true)` and `setConfig("f3SearchEnabled", true)` turn on
both features. `announceIncomingText` controls incoming console announcements. A change to
compact mode or announcements raises `sysSettingChanged`. To keep the settings for the
next launch, save through Preferences.

## Command bar

Hold the eye beside a password to reveal it. Releasing the button or leaving the window
hides it again.

The search field is separate from your command. Press Ctrl+F to go there. Use the arrows
for earlier and later matches, **Aa** for case and Escape to return to your command.

The four buttons to the right toggle timestamps, record a replay, log game output and
pause automation. On narrow consoles some of them are hidden. **Toolbox**, **Log** and
**Options** have the same actions. **Log → Record** has the recording paths and log
format, and **Help → Keyboard shortcuts** lists the keys.

### The timing readout

It shows `<no GA>` until the game sends a Telnet Go Ahead or End of Record prompt marker.
Hover to see which marker arrived last.

**N** is the seconds from sending data to the next incoming read. **S** is the seconds
spent on the latest read, including decoding and synchronous triggers. Game data that
arrives unasked can affect the estimate.

## Console and map display

Choose **Options → Preferences** (Alt+P) during play. Search for a setting or select a
category. **Apply for session** updates all views of the running game. **Save for
profile** also writes `display.json` in the profile folder.

M\*st reads that file before snapshots, packages and startup scripts, so those can
override the settings. If another process changed the file, saving can fail. Close the
profile before you edit the file yourself.

### Scrollback and blank lines

In **Main display → Scrollback**, set how many lines the main console keeps. The default
is 10,000. With a lower limit, extra lines go as new output arrives. A changed limit also
sets how many lines are deleted at a time: one tenth of it. Package consoles keep their
own limits.

**Split the screen when scrolling up** keeps the newest output in a pane below the lines
you [read back through](scroll.md#read-earlier-pages). It is on until you turn it off for
the profile.

**Blank lines** can keep all empty rows, show one per run or hide them. Lines with spaces
stay. This changes only the live display. Search, script line numbers and the reader still
use the full buffer.

**Show symbols for control characters** shows surviving ASCII control codes as Unicode
symbols in the main console and scrollback. Tabs keep their spacing. Codes that the
terminal parser uses up are not affected.

### Make room for game text

If package panels crowd the main log, choose **Window → Console only**. Game output then
fills the console area and hides package widgets and docked windows. To bring them back,
choose it again or select **Console only** in the menu bar. It affects only this view
and resets on reload. Packages keep running, including triggers that redirect or hide
text. The sidebar has its own toggle.

To place one [script window](user-windows.md#set-a-precise-position-and-size) without
dragging, choose **Move…** from its docking menu. You can center it or enter an exact
position and size.

Windows up to 920 CSS pixels tall use tighter control and line spacing when a profile
reserves at least 380 pixels above and below the console combined. Your font size stays
the same.

### Settings by page

- Text size is 11 to 26 CSS pixels for the main log. The font size controls under
  **Window** change only this view. To keep the new size, open Preferences and save.
  Timestamps and the scrollbar follow the main console's Lua settings.
- **Appearance** changes the default text and background colors, including scrollback.
  Game and script colors take priority. Reset both to restore the original defaults.
- **Appearance → Chat panel** says when the [chat panel](chat-panel.md) shows, and sets its
  colors. Until you choose some it uses those of the console.
- **Appearance → Color vision** shifts [colors you mix up](color-vision.md) in the console, the chat panel and
  M\*st's own marks. It is off at first.
- **Appearance → ANSI colors** replaces the sixteen standard colors in the main console,
  for text and backgrounds. Each swatch shows text on the selected background. Exact
  matches of the original RGB color from scripts or truecolor sequences change too. Other
  colors, default text and background, package windows and Lua trigger matching stay the
  same. **Reset ANSI colors** clears only these replacements.
- **Input line** controls Tab completion, selection of recalled commands, and whether sent
  commands show in the console. The default respects each script's echo choice. Only Lua
  can turn on forced echo.
- **Editor** can hide line numbers and turn off Lua syntax highlighting in the in-game
  automation editor. Under **Lua editor colors**, set the background, text and caret, line
  numbers, keywords, strings, numbers, function calls and comments. The sample follows
  your editor options and flags visible colors below a 4.5 to 1 contrast ratio. There is a
  light palette, and a reset to the dark defaults. System forced colors take precedence.
- **Media** mutes script and game (MSP) sounds separately. The switches in the **Options**
  menu work at once. To keep them, open Preferences and save. Alt+K temporarily mutes all
  audio in this view.
- **Connection → Server compatibility** can send LF instead of CRLF, or ignore Telnet GA
  and EOR prompt markers. Leave both off unless your game needs them. Ignoring prompt
  markers can affect prompt triggers and timing.
- **Ambiguous character width** selects automatic, narrow or wide columns for
  [East Asian text](encodings.md#east-asian-character-width). It affects new line breaks
  only.
- **Mapper** settings for the top-down map are grid lines, round rooms, room borders and
  numeric IDs in place of symbols. Room size is in tenths of a cell, from 1 to 9. Width 10
  gives ordinary exits a two-pixel line and room borders a one-pixel line. The player and
  route keep their outlines.
- **3D preview** shows the perspective panel when the modern mapper is enabled. In a scene
  with several levels, **Show floors → Above** and **Below** show or hide floors relative
  to your room. Clear both to see only your floor. These choices last for the session,
  follow your movement and leave the separate
  [terrain layers](map-tools.md#terrain-layers) alone. Movement still uses the top-down
  map.

## Toolbar and menu bar

A row of buttons under the menu bar opens the things you use most: connection, triggers,
aliases, timers, scripts, keys, map, notepad, mute and preferences. Each button does the
same as the menu item with that picture. When the names do not fit, only the pictures show;
point at one to read its name. Narrow and very short windows leave the row out. The menu bar
then has its own **Map** and **Console only** buttons.

**Options → Preferences → Appearance → Menus and buttons** turns the toolbar or menu bar
off and sets the icon size. The menu bar can only be hidden while the toolbar is shown.
Press **F10** to open the menus when the bar is hidden. The bar also shows the connection
status and whether the connection is encrypted, so hiding it hides those too.

Scripts can add their own buttons in a separate row. See [extension commands](toolbar.md).

## Keep game text clear of a package map

If a transparent map covers room descriptions, open **Options → Preferences → Mapper** and
tick **Keep console text clear of the map**. Then apply it for the session or save it for
the profile. It is off at first, so packages can draw over the console.

M*st keeps the package's margins and puts the main console in the largest usable rectangle
beside, above or below the map. If that leaves too little room, the map shrinks inside the
box the package asked for. This adjusts when you resize the window or move the map.

**Window → Hide package map** restores the package's usual text area. **Console only**
hides all package panels. The built-in sidebar and mini consoles are unchanged.

## Find and use a monospace font

Open **Options → Preferences → Appearance** and scroll to **Find a monospace font**. Tick
**Show only fonts M*st can install** to narrow the list to the 39 supported families. Hack
is available offline. The other 38 download from Google Fonts on GitHub when you click
Install. Searching the list and using an installed font work offline.

1. Select a family and click **Install for profile**. This stores the original typefaces
   and license in a `mist-font-*.zip` archive in the profile folder and previews the
   result. It needs no administrator rights and leaves the operating system font list
   alone.
2. **Apply for session** to try it, or **Save for profile** to keep it after a restart.
   Installing alone does not select the font. Cancel keeps it installed.
3. To uninstall, save a different font as your default, find the old one again, choose
   **Remove from profile** and confirm.

When you move a portable profile, keep the font archives with `display.json`.

M*st checks byte counts and SHA-256 digests for each font and its license before saving or
loading them. A failed check leaves existing files alone. Move a damaged archive out of
the profile before you reinstall the font.

### Other fonts

**Programming Fonts** opens the online specimen. **Get font** opens a project, release or
font library page when there is one. Some fonts cost money. **Copy link** lets you open
the page in another browser.

On Windows, extract the download if needed, open the TTF or OTF file and choose
**Install**. **Try system font** then previews it. If the family name differs, edit
**Installed family name** to match the name in Windows Settings → Personalization → Fonts.
Restart M*st if needed.

For a family that is not in the list, choose **System font…** directly. A system font must
be installed separately on each computer.

The [Programming Fonts catalog](https://www.programmingfonts.org/fonts.json) supplied the
names and project links. M\*st includes 179 regular samples with equal advance widths for
ASCII space through tilde. The preview checks local widths again. Other versions, Unicode
glyphs, bold styles and fallback characters can still differ.

## Telnet protocols

Open **Options → Preferences → Connection** during play and expand **Telnet protocols**.
The **Current** column shows what this profile allows at the time you open the dialog. A
server can decline an option.

1. For the next graphical launch, set an option to **Allow** or **Off**. **Default**
   leaves it to the client and profile scripts.
2. Choose **Save protocols**. This is separate from **Save for profile** and leaves the
   current connection unchanged.
3. Start the client again to apply the changes.

To clear all your choices, choose **Reset selections** and then **Save protocols**.

- GMCP and MSDP carry structured game data. Turning GMCP off allows the older ATCP
  negotiation.
- **MCCP** is compression. Turn it off if the game's text arrives garbled or late. It is
  the same setting as `setConfig("specialForceCompressionOff", true)` in a script.
- MXP handles markup, MSP handles sound, and CHARSET lets the server negotiate an
  encoding. MSSP carries server status.
- NAWS, MTTS, NEW-ENVIRON and MNES can share window dimensions, terminal features or
  client information with the server.
- **Screen reader** tells the game that you use a screen reader (in the MTTS mask), so it
  can adapt its output. **TTYPE version** adds the client version to the terminal name.
  Both default to off. Local speech and captions do not enable either.

See [Telnet behavior](telnet.md) for details.

The choices are in `telnet-options.json` in the profile directory. They load before
snapshots and scripts, which can override them. Terminal launches ignore this file. If the
file is malformed, graphical startup stops; move it aside to restore defaults. If another
process changed it, saving can fail. Reopen the profile before you edit the choices again.

## Session transcripts and wrapped prose

### Save a transcript

After connecting, open **Log → Record** to start or stop a text or HTML transcript.

To capture login as well, open **Session → Log from connection start** in the launcher and
set **Log live sessions** to plain text or styled HTML. Tick **Include UTC timestamps** if
you want. **Save** keeps the choices for this connection. Automatic logging is off by
default, and the launcher skips it for offline replays.

**Keep logs private.** They can include chat, game output and data written by scripts.

With automatic logging, each launch or profile reset creates a new file in the profile's
`logs` folder before startup packages and scripts run. A failed launch can leave a partial
log. Reconnecting within the same session keeps writing to the same file. Scripts can
still change the settings and stop logging.

### Name your transcripts

In the game, open **Options → Preferences → General → New transcripts** and enter a
**Filename template**, such as `hunt-%Y%m%d-%H%M%S`. The preview uses UTC. Use `%Y` for
year, `%m` for month, `%d` for day, `%H` for hour, `%M` for minute and `%S` for second.

Templates accept up to 48 ASCII characters: letters, digits, hyphens, underscores and
these date fields. Every new transcript keeps the `session-` prefix, a unique numeric ID
and the text or HTML extension. Clear the template to restore default names. Active files
keep their name.

### Wrap lines sooner

Lines wrap at the width of the window. To wrap sooner, open **Preferences → Main display →
Word wrapping** and set **Wrap lines at (columns)** to a width from 20 to 500. A width
that does not fit the window has no effect.

Games that ask for the window size are told the width in use, so tables and rules they
draw fill the same space. Text already on screen keeps its line breaks when the window
changes size. A script can choose its own width with
[`setWindowWrap`](format.md#wrap-long-lines).

### Rejoin lines the game wraps

If the game wraps text at a fixed column, set **Rejoin lines at column** on the same page
to that width, from 20 to 500. Apply it to the current session or save it for the profile.
Clear the field to turn it off. It works in live and replay sessions, and it changes the
text that triggers and logs receive. See [console behavior](console-port.md).

An older width override in the launcher wins over this setting. Clear it in **Session**
and save the connection.

### From the command line

The equivalent for HTML logging and an 80-column game is

    mist-client game.example 443 --tls --profile Harbour \
      --log html --log-timestamps --undo-server-wrap 80

Use `--log text` for a plain transcript. Command-line replay can also use these options to
make a transcript from a recording.

### Where the launcher keeps these choices

They are in `session-settings.json` beside `connections.json`. An older launcher ignores
that file and still reads the regular connection list. The launcher applies logging and
wrapping only if the connection still matches the saved record exactly. A connection
edited in an older release therefore has automatic logging off. Saving from the current
launcher clears stale entries.

## Search and manage history

### Recall with Up and Down

You don't have to click the command line first. Type anywhere in the game window, or press
Backspace, and it goes to the command line.

Up and Down in the command line go through earlier commands. With text typed, they visit
only commands that start with it, in the same upper or lower case, and select the part
they filled in: `wh` then Up gives `who`. Up again finds an older match and Down returns
to what you typed. If nothing matches, the line stays as it is. Package command lines work
the same way.

To always go through every command, clear **Select commands recalled with ↑ and ↓** under
**Input line**.

### Search the list

In the main command line press **Ctrl+R** or choose **History**. Type part of a command to
filter the list, newest match first. Select an entry with the arrow keys and press Enter,
or click it. It replaces your draft, and you press Enter again in the command line to send
it. Escape keeps your original draft. Script shortcuts take precedence.

Hidden input closes the list and clears its filter. The list manages the main command
line.

### Remove commands

**Remove selected** and **Clear all** affect only the current window by default. Clear all
includes entries outside the filter. To edit the saved file instead, tick **Manage saved
file separately**. That needs a history file. Confirm the change when asked.

Removing an entry from the file leaves it in open windows, so remove it there too.
Transcripts and backups are not erased.

### Limit the saved file

With **Manage saved file separately** ticked, set **Saved command limit** and choose
**Apply limit**. Each file defaults to 100 commands.

- A lower limit removes older entries beyond it at once, including filtered ones.
- Zero clears the saved commands and keeps saving off across restarts. Choose 1–100 to
  save future commands again. M*st never copies your window's recall list into the file.
- The limit is stored in the main file and applies to each command line that saves
  history. Lowering it also trims named files, including paused ones.

If a change is unconfirmed, check the files. Don't assume that commands are gone or saving
has stopped.

Older clients that only accept the original file format cannot open a file with a custom
limit or saved per-line settings. Choosing 100 resets the limit only. To keep saving off
in an older client, remove the path from the launch settings.

## What gets saved

With a history file, the main command line gets back up to 100 commands on startup, and 64
KiB of text at most. Each command is saved before alias expansion. Empty lines,
consecutive duplicates, commands sent by scripts or the mapper, and hidden password input
are left out.

**History files contain plain text.** If the server does not ask for hidden input, the
client cannot tell a password from any other command. Leave the history path blank if you
might type sensitive information in ordinary mode. Only open the private console link in
views you trust. A connected view can read saved history.

Choose a separate file for each profile, character and server. The file records the
profile name, host, port, character name and SSH username. The game does not start with a
file that doesn't match, so choose another path after you change these. An existing file
must be valid history JSON. If another process updates the file during play, the client
stops saving so it doesn't overwrite those changes.

The same history file works on an interactive Unix terminal or Windows console. Leave out
`--web` in the example above. Up and Down recall visible commands. Piped input cannot use
saved history.

### Package command lines

They start with saving off. With a history path set, a script can turn it on for one field
with `setSaveCommandHistory("chat", true)`. Each such field has its own recall list and a
private file next to the main file, with the same command and byte limits. Its name is,
for example, `history.json.line-` followed by a SHA-256 digest. The field's name is not
used as a path. Mist tracks up to 256 named lines per history file. Keep the files
together when you move a profile.

```lua
local enabled, reason = getSaveCommandHistory()
echo(reason .. "\n")
if enabled then
  setSaveCommandHistory(false)
  -- Re-enable later with setSaveCommandHistory("main", true).
end
```

The Lua switch is remembered for that command line. Turning it off stops future saves and
leaves existing commands on disk and in the open tab's recall list. Scripts can only turn
saving on if a history path was given at launch and the saved limit is above zero.

## Lua profile queries

- `getCharacterName()` returns the configured name or nil and a diagnostic.
- `setProfileInformation(text)` writes up to 64 KiB of UTF-8 to `description.txt` in the
  profile directory. Read it with `getProfileInformation()` and clear it with
  `clearProfileInformation()`. Writes and clears accept only the current profile name.
  Reads can also look up sibling profiles by name.
- `setProfileIcon(path)` copies a local static PNG to `icon.png` in the active profile.
  Use a regular file up to 2 MiB and 512 × 512 pixels. A missing, malformed or oversized
  image leaves the current icon intact. `resetProfileIcon()` removes the saved copy. Both
  functions return true on success or nil and an explanation on failure. The desktop
  launcher shows the icon in the list of saved games, where the player can
  [choose one too](../desktop/README.md#picture-and-colour). Reselect the profile or
  reload the list to update it. Profiles launched with a custom `--home` path are outside
  the launcher's profile directory.
- `getProfileStats()` reports total, temporary and locally enabled items in the trigger,
  alias, timer, key and script trees, including groups. `triggers.patterns` gives total
  and active pattern counts. Worker pool and GIF statistics are unavailable.
- `getProcessID()` identifies the game process. On Linux, `getOS()` returns the OS name,
  distribution version, distribution ID and architecture. Other systems return the OS
  name, an unknown version and architecture.

## Focus, alerts and notifications

**General → Notifications → Mark background tabs on new game output** controls the unread
mark on desktop tabs and in the browser title. Return to the tab to clear the title mark.
Blank lines, prompts, local echoes and hidden input do not count as new output. If you
turn it off, script alerts still work. Lua can change this setting with
`setConfig("alertOnNewData", false)`.

Mist uses the same title mark and a card in the game to tell you that a lost game is back.
It does so when you are not looking at Mist and the connection has lasted five seconds.
There is one alert until you look again. A connection you opened yourself gives none.

### Alerts from scripts

The browser and desktop console report whether they are visible and have keyboard focus.
This goes for the whole view, including the map and command line. For example, this
trigger marks an inactive tab when a party member calls for help.

```lua
tempTrigger("[Party] Help", function()
  if not hasFocus() then alert() end
  showNotification("Party", "A teammate needs help", 8)
end)
```

- `hasFocus()` starts false until the first view reports focus. Changes arrive
  asynchronously. Use one view per session since the last report wins. Closing the browser
  abruptly can leave an outdated value.
- `alert(seconds)` marks an unfocused game in the document title until focus returns or
  the interval expires. Omit the duration or pass zero to wait for focus. A fixed desktop
  window title may hide this mark.
- `showNotification(title, message, seconds)` shows a plain-text card in the game, which
  the player can dismiss, and returns true. It needs no system notification permission.
  Omit the message for a title alone. Cards last five seconds by default, at least one
  second and at most one day. Up to four appear together. Title and body limits are 512
  and 4096 UTF-8 bytes. Dismissing a card affects only that view.
- In terminal mode `hasFocus()` returns false, `alert()` has no effect and
  `showNotification` returns nil and a diagnostic.

## Profile lifecycle

`getProfiles()` returns a fresh table keyed by profile name. Entries have a description, a
loaded flag, and a host and string port when configured. The current profile also includes
its connected flag; only the current process has connection details. A default profile
includes the launcher's saved connections. A custom home reports only the current profile.
Profiles opened through the same desktop launcher report their loaded state
asynchronously.

`getProfileTabNumber()` returns 1 for the single graphical session or nil and a diagnostic
in the terminal.

`closeProfile()` requests a clean exit for the current session. An optional name must
match the current profile. `closeMudlet()` also closes this game process. The launcher and
other game windows stay open. Neither command deletes saved files.

## Portable profile snapshots

Call `local ok, path = saveProfile()` to write two files: a Mudlet XML profile in
`current/yyyy-MM-dd#HH-mm-ss.xml` and a Mist JSON snapshot in `snapshots`. The returned
path is the XML file.

Saves in the same local second share the XML name. Mist keeps earlier timestamps. Each
file is published atomically, so a failed XML write can still leave a complete JSON
snapshot.

### Choose the name

- For a named XML export use `saveProfile(nil, "travel.xml")` or
  `saveProfile(getMudletHomeDir() .. "/exports", "travel")`. A folder without a filename
  uses a timestamp.
- For a JSON snapshot use `saveProfile(nil, "travel.json")`. The existing shorthand
  `saveProfile(nil, "travel")` also writes JSON.
- A dotted name such as `v1.2` becomes `current/v1.2.xml`, following Mudlet's suffix rule.

Keep destinations inside the profile directory. Linked folders, linked targets and
unrelated existing files are refused.

### What the XML holds

XML carries portable console and protocol settings, named automation and the supported
scalar and table values selected with `remember()`. Variables you ticked in
[Toolbox → Variables](variables.md) are included. Which ones you hid is not included. When
a variable exceeds the depth, entry or byte budget, the export skips the excess and
records a script warning.

XML cannot keep cycles or shared references. Use `saveVars()` for Lua tables with cycles.
One-shot and wall-clock schedules are disabled in XML so they don't repeat by accident.
Keep the JSON snapshot for Mist-specific automation options, timers and stopwatches.

The Host section leaves out credentials, proxy and server details, log locations, package
paths and authentication settings. Scripts and selected variables can contain sensitive
text. Review a profile before sharing it.

### What the JSON snapshot holds

It is the Rust client's versioned JSON format, with a limit of 8 MiB. It stores canonical
config keys and the same definitions and persistent stopwatches as `--automation`. It
leaves out the map, package references, credentials, history, temporary callbacks, live
variables and window layout. Script source can itself contain private information.

The **Settings** category also restores the main Lua console's font family, point size,
four borders, border colour, wrap width and both wrap indents. The launcher counts these
as one settings entry. They apply at startup before package scripts run, and scripts can
change them later. Web display preferences stay separate.

- If a font is unavailable, the destination keeps its default family.
- Indents must be between 0 and 4096 columns.
- A wrap width of 100 is the default and means the width of the window.
- Snapshots from earlier builds without this entry still load. Older clients that reject
  unknown fields cannot read snapshots with it.

### Restore a snapshot

In the launcher, open **Restore a snapshot**, choose **Recent snapshots** or browse to a
file, then review the counts. Settings, scripts, triggers, aliases, timers, keys, buttons
and stopwatches each have a checkbox. All start ticked, so clear the ones you don't want.
The list shows up to 20 recent JSON files from the first 4096 entries in this profile's
snapshots folder.

**Select changed** ticks only automation categories that differ from the profile's usual
automation file. The launcher compares the definitions locally, including Lua, patterns,
options, order and stopwatch state, so a category can differ even when both counts match.
A missing file counts as empty. If the file cannot be read or parsed, there is no
comparison. Settings and startup packages are not compared. Tick settings yourself if
needed. Review empty categories before restoring.

From the command line, load a trusted snapshot at startup with `--snapshot PATH`. This
reads the file once before packages and modules start. Saved scripts run in the usual
automation startup phase. For example, `--snapshot PATH --snapshot-parts triggers,aliases`
replaces those two categories, including their groups, for one connection. Leave out
`--snapshot-parts` to restore everything.

An empty category clears its entries for that session. Unticked categories keep their
usual definitions, including those from an explicit `--automation` file. Restored
automation does not write back to that file.

## Select a local file or folder from Lua

On Linux and Windows desktops, trusted scripts can call
`invokeFileDialog(fileOrFolder, title[, location])`. Use true to open an existing file and
false to select a directory. An existing local directory sets the starting location.
Without one, the chooser starts in the profile directory if it exists, otherwise where the
system chooses.

```lua
local path, why = invokeFileDialog(true, "Choose a map", getMudletHomeDir())
if not path then
  echo(why .. "\n")
elseif path ~= "" then
  echo("Selected " .. path .. "\n")
end
```

The chooser returns one absolute UTF-8 path. Cancel returns an empty string, as does the
Linux five-minute timeout. Errors and unsupported environments, including terminal and
standalone browser sessions, return nil and an explanation. Titles accept up to 512 UTF-8
bytes without control characters.

The call blocks the session until it returns, so long waits may interrupt a live
connection. Only select files you mean to show to the script.

Windows uses a Common Item Dialog on a dedicated thread in the game client, with no
automatic timeout. On Linux a separate GTK 3 helper exchanges the request and reply over a
private socket and terminates with the session process. No WebView command opens the
chooser. Linux must allow access to the desktop parent's executable through `/proc`.

To check file selection and cancellation with a local test server, set `MUD_CLIENT` to the
matching host binary and run
`xvfb-run -a python3 desktop/file_dialog_smoke.py desktop/target/debug/mist-desktop` from
the repository root with xdotool installed.

## Events between desktop profiles

Open the games from the same connection manager and keep it running. Its private process
pipes carry events to its other open games. Replays, games launched on their own and other
managers are isolated. No extra network port or shared event file is used.

```lua
-- In the receiving game
registerAnonymousEventHandler("PartyReady", function(_, room, sender)
  echo(sender .. " is ready in room " .. room .. "\n")
end)
-- In another game launched by the same manager
raiseGlobalEvent("PartyReady", 42)
```

`raiseGlobalEvent` adds the sender's profile name at the end and does not send to the
sender. It accepts up to 128 arguments after the name: strings (binary data is kept),
finite numbers, nil and booleans. Each encoded message must fit in 63 KiB.

Delivery is best effort with bounded queues. A true result does not mean anyone received
the event. Use distinct event names and treat arguments from other scripts as untrusted.
Do not send passwords or credentials.

`setActiveProfile(name)` asks the desktop to focus a loaded game. A window manager may
decline.

`loadProfile(name)` asks the launcher to show a request to open a saved profile. Select
**Review**, verify the settings and click **Connect**. A true result means the request was
queued. Only one outstanding request is shown at a time. Offline loads are unsupported.
Use exact profile names.

## Reset the running profile

`resetProfile()` queues a Lua restart after the current callbacks return. No new game
connection is opened. On success the new VM receives `sysLoadEvent` with the second
argument false.

- **Kept:** the existing socket, compression stream, negotiated protocols, room data,
  configuration, permanent automation and persistent stopwatches. The main console keeps
  its text and colours, but links made by the old scripts become plain text.
- **Cleared:** temporary rules, widget state, globals, the contents of other consoles and
  the input draft. Graphical clients reload the game view.

The host rereads the startup packages, modules and script from disk, so use trusted paths.
Startup code that adds permanent definitions should check for existing names first.
Reinstall session-only modules if needed. Handlers for `sysConnectionEvent` do not run
again. Initialize live integrations in the reset handler if necessary.

A queued request returns true. Startup, offline playback, shutdown and nested requests
return false. The host discards a pending reset during hidden input. A load failure
reports a diagnostic and leaves the old VM in service. File writes and other external
actions by startup scripts cannot be undone. Lua timer tests and waits are described in
[Scripts](scripts.md#delays-and-event-tests).

## Isometric terrain preview

Open **Options → Preferences → Mapper**, tick **Use terrain tiles in 3D preview** and
save. Open **Map** when the game has placed you in a mapped room, and look for **3D map**
below the local map. Clear the box to go back to the perspective view with several floors.

The preview shows one nearby floor at a time. The gold marker is your room. Use the floor
selector, rotation arrows and zoom buttons to look around. **Fit** returns to your floor
and resets rotation and zoom. **Expand** opens a larger view. Hover over a tile for its
room and environment ID.

Paths show connections, including one-way exits without direction markers. Arrows show
connections between floors. Select an arrow tile or choose **Stairs** to look at linked
rooms on other floors. The preview outlines the landing and draws nearby known tiles. Use
the previous and next arrows to browse links. **View Z** centers the map on the outlined
landing. **Cancel** leaves the view unchanged. A link can be one-way. These controls never
send movement commands.

M*st reuses locally drawn tiles for roads, water, trees, buildings and open ground. A Lua
package can assign a style by environment ID, for example
`setMapEnvironmentKit(301, "water")`. Without one, M*st can use
[live terrain](map-tools.md#live-terrain) for the player room when enabled. Failing that,
a known environment color serves as a hint, and unknown terrain gets a hatched tile. It
needs no room images or extra server messages. Package mapper widgets are unchanged.

## Interface theme

Choose **Auto**, **Light** or **Dark** with **Theme** in the connection manager, or in any
game under **Options → Preferences → Appearance → Interface mode**. It is one setting.
Applied or saved, a change shows in the connection manager, the tab bar and every open
game within a second. It starts on Auto, which follows your system, also while M\*st is
running.

Your own console, input, ANSI and Lua colors stay. Package artwork and script-defined
styles stay under the package's control.

A game started without the connection manager, and the browser version, keep a mode for
each profile. They start in Auto. Apply it for this session or save it for the profile.

The choice is in the file `theme` beside `connections.json`. Older versions kept a mode
for each game. The first start takes over the one from the game you played last, going by
the newest file in its profile folder. Games without a saved mode do not count. If no game
has one, the connection manager keeps its own. The old modes stay in the profiles, and
M\*st ignores them.

## Menu language

In the game, open **Options → Preferences → General → Menu language**. Choose English (the
default), Español or Deutsch. Apply it for this session or save it for this profile. To
switch back, look for **Opciones → Preferencias** or **Optionen → Einstellungen** and
select English in the first category.

Translated:

- the menu bar, settings navigation, section headings and profile controls
- Telnet protocol options and MCP warnings
- font search, installation, removal and local font checks
- shortcut assignments and conflicts, ANSI colour names and contrast warnings
- log filename previews and IRC validation messages

The launcher, editing tools, some dynamic content and some help text stay in English. Font
names, license titles and diagnostics from the host keep their original wording. Game
text, profile names, scripts and package content are unchanged.

## Menu shortcuts

Open **Options → Preferences → Shortcuts**. You can assign keys to 44 actions, including
individual automation tabs, Highlights, command history, fullscreen and font size. The
other 32 actions start unassigned so existing bindings keep working. To see what a
combination does, type it in **Find in settings** and press Enter to go to that action.

For each action you can choose:

- Alt or Ctrl+Alt with a letter or a digit. Letters can also include Shift. Use the number
  row for digits. The numeric keypad stays free for Alt codes and profile bindings.
- F4, F8, F9 and F13–F24, alone or with Shift. Other function keys stay free for the
  browser, screen reader, search and menus.
- **Unassigned** to remove its key.

Resolve duplicate choices before saving. **Restore default bindings** resets the draft,
including the click for **Scroll to the newest line**.
Apply changes for this session or save them for the profile.

**Find an action** keeps Ctrl+K and **Emergency stop** keeps Ctrl+Alt+S, which works even
with menu shortcuts off. F10 opens the menu even if Preferences has no binding.
**Reconnect** (Alt+R) works once the game has closed the connection.

Profile keys take priority. Menu shortcuts do nothing during password entry, text
composition and open dialogs. Some desktop environments take a shortcut before M\*st
receives it.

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
| Accessibility | Incoming announcements, [screen reader mode](screen-reader.md), output review shortcuts, script speech captions, reduced motion, blinking text, button and icon size, focus outlines and optional screen reader advertising | Server response varies |
| Chat and shortcuts | [IRC chat defaults](irc.md), separate sharing tools, 48 configurable menu shortcuts including function keys | Reserved browser and navigation keys |
