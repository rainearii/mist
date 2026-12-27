# Edit automation

## While playing

Open **Toolbox → Script editor** (Alt+E). Use the left toolbar to switch
categories and expand folders in the tree to see their rules.
**Log → Show errors** displays up to 100 recent Lua errors in this
session. Password prompts suppress diagnostics.

For direct access choose **Toolbox → Triggers**, **Aliases**, **Timers**, **Scripts** or
**Keys**. For buttons, open the editor and choose **Buttons**. You can also switch
categories inside the editor. Select [Highlights](highlights.md) below **Keys** to configure colors
and groups. Highlights save independently and do not execute Lua.

To draft a trigger, select up to 4,096 characters on one console line
and right-click **Add trigger…**. The editor opens a **Contains**
rule. Punctuation stays literal. Review the pattern, name the trigger and
add an action. Nothing is saved or runs until you choose **Save and apply**.
This action is unavailable during password entry and replay.

### Build a trigger from a sample

In a console selection draft, expand **Capture changing text**. To use a
typed or pasted example instead, open a trigger while connected, expand
**Test trigger patterns**, enter a **Sample line** and choose **Build from
sample**.

Select a changing part of the example, optionally name it, and choose
**Add capture**. For example, in `[Bob] gives (42) coins.`, mark `Bob` as
`giver` and `42` as `qty`. The editor escapes the fixed punctuation. Digits
match numbers, single words match non-space text and phrases can include
spaces. Leave fixed text between captures. Captures are numbered in line
order, so Lua can read the amount as `matches[3]` or `matches["qty"]`.

Console drafts update their first pattern as you mark text. With a typed
sample, review the generated regex and choose **Add generated pattern**.
It fills a blank starter row or appends a new pattern, preserving existing
conditions. Test it on a second line before saving. The fixed text becomes
part of the pattern, so keep secrets out of samples.

To create your first alias, choose **Aliases → New alias**, name it
`Supplies`, and set **Regular expression** to `^supplies$`. Enter
`send("inventory")` in the Lua field. Click
**Save and apply** or press **Ctrl+S**. Close the editor and type
`supplies` in the game. The client sends `inventory`.

The first save creates `mist-automation.json` in your profile directory.
If you configured an automation file in the launcher or with
`--automation`, the editor uses that file instead. Keep the file and
profile directory private. If the file is ever damaged, the game opens without its rules
and [keeps a copy](backup.md#a-damaged-file). Enabled Lua can run on your computer when
you save and when you reconnect. Only use code you trust.

The editor shows permanent named rules, including ones created by Lua.
Package internals, temporary callbacks and external startup files stay
separate. Editing requires a live connection with ordinary input.
Replay and snapshot sessions cannot save live edits.

Saving validates patterns and compiles Lua before changing the file or
running code. New and changed enabled scripts run immediately. If one
raises a runtime error, the editor shows a warning and the source stays
saved for correction. Deleting or disabling a script leaves previous
effects such as globals and temporary callbacks in the running session.
Restart to clear those effects. Changes to a category give its named
rules new numeric IDs. Editing timers restarts enabled named timers.

## Emergency stop

Click the stop sign beside the timing display or choose **Toolbox →
Emergency stop** (Ctrl+Alt+S). This cancels the active walk and suspends
triggers, aliases, timers, key bindings, event handlers and automation
buttons. **Typed commands go directly to the game while paused.**
Click again to resume. Overdue timers fire once and pending enabled
scripts run. The pause leaves existing Lua state intact.

It also ends a script that is running, for example one stuck in an endless
loop, and names the place in **Show errors**. Text that was waiting still
appears, but triggers do not run on it. If scripts keep M\*st busy for more
than three seconds, a bar above the command line offers the stop. M\*st never
ends a script by itself, because a large package can take a while to load.

It cannot take back commands that were already sent. While paused, Lua that you
run yourself and widget callbacks still work. In the
[browser version](browser.md) the stop cannot reach a stuck script; reload the page.

### If a script does not stop

Some scripts cannot be interrupted, for example while one slow text pattern runs or
while they wait for another program. If a script still runs two seconds after a stop,
the bar says so. **Emergency stop** then ends M\*st for this game. You lose what was
not saved since the last autosave. Other games you have open go on. Pressing the stop
several times before the bar says this does no harm.

**Disconnect** and closing the game also end M\*st after a few seconds when a script
does not stop. In a terminal without the page, end the program from another window.

### Stop one script

If one script is the cause, the bar names it: a trigger, alias, timer, key,
button, script or event handler, and its package. **Stop this script** ends only
that one and switches it off, with everything inside it. The rest of your
automation goes on. **Show errors** says where the script was.

The bar then says what is off. Choose **Turn on again** when you want it back.
**Dismiss** only hides the bar. Switching off is not saved: the item is on again
after you restart M\*st, install or remove a package, or save a change to
items of its kind in the editor. Until then the editor still shows it as on. Your
scripts can also turn it on, for example with `enableTrigger`.

- A one-shot timer and an event handler that belongs to no script item are
  stopped but not switched off. The bar says that they can start again.
- A script stopped while it loads is not run again by **Turn on again**. Only its
  event handlers come back. Restart M\*st to load it again.
- For Lua outside any item, such as a script file, the bar shows the file and line
  and offers only the emergency stop.
- If many short scripts add up, the bar names none of them.

## Safe start

If a script or package breaks the game or freezes it as soon as it opens, open the game in
safe start. Tick **Safe start** beside **Connect** in the launcher, or add `--safe-start`
on the command line. It is for one connection only and is not saved.

In safe start none of your scripts, triggers, aliases, timers, keys, buttons, packages,
modules or startup scripts run. A line above the game text says so. The game cannot offer you
packages or maps. What you type goes directly to the game.

You can still open the editor and the Package Manager. Every item is there, with its own
switch as you left it. Correct or switch off the one that causes the problem and save. Then
open the game again without safe start. Safe start itself changes none of your items.

Safe start cannot be used with a replay or a snapshot.

## While disconnected

Use the desktop launcher to edit named rules while the game is closed.
Choose a profile and open **Options → Scripts**. A new game shows that tab
after you have opened it once. Enter
an existing or new `.json` path under **Automation file to load and save**
and choose **Edit automation…**. Use an absolute path, or a path relative
to `data/` in portable mode.

Use only files and Lua code you trust. The editor checks Lua syntax and
regular expressions without executing the rules. Starting a game with
that file can run scripts, access files and send commands to the server.

### Add a rule offline

Choose **Aliases** under **Rule type** and select **New rule**. Change the
name to `Supplies`, set **Regular expression** to `^supplies$` and enter
the following Lua source.

```lua
send("inventory")
```

Choose **Save changes**. Close the editor. Save the
connection in the launcher to remember the path. On the next connection
with this file, typing `supplies` matches the alias.

## Types and groups

- **Aliases** use regular expressions. An empty expression can match every command.
- **Triggers** accept contains, starts with, exact, regex and prompt
  patterns, ANSI colors, line spacers and Lua conditions. Use **Add pattern** for additional conditions. The optional
  **Command** goes to the game before the Lua body runs.
  An empty text pattern matches nothing, and the editor says so beside it.
  To match blank lines, use the regex `^$`.
- **Timers** repeat at an interval of 0 through 86,399,999 milliseconds.
  A timer under another timer waits for its parent to fire. A zero
  interval can run very frequently.
  For a repeating timer at the top level or in a folder, **First-fire
  offset in milliseconds** subtracts time from the first wait only.
  For example, a 60,000 ms interval and a 15,000 ms offset first fire
  after 45 seconds and repeat every minute. Re-enabling the timer or
  group restarts that countdown. Missed intervals produce a single
  firing and the next deadline stays on schedule. Clear the offset
  before moving the timer under a firing parent or selecting **Run once**.
  Profiles using nonzero offsets need build 99 or later.

  Choose **Schedule → Local clock time** for a specific time each day.
  Enter a 24-hour time such as `08:30` or `21:15:30.250`. Select **Run once**
  for the next occurrence only. Clock timers need build 100 or later.
  Put them at the top level or in a folder. They cannot use interval offsets.

  M*st uses the computer’s time zone when it schedules a deadline. If you
  change time zones, disable and re-enable the timer to recalculate it.
  A skipped hour in spring skips that occurrence. A repeated time in autumn
  fires only at its first occurrence. Resuming a running session after
  a missed deadline fires once. Restarting the client schedules the next
  occurrence without replaying missed days.

  For intervals, choose **Run once** for a single firing after at least 1 ms. The timer
  disables itself before the action runs, even if the script fails.
  If it fires while you edit another category, saving keeps it disabled.
  Concurrent timer edits still require reopening the editor.
  Re-enable it in the editor or call `enableTimer("Reminder")` to start
  another countdown. A one-shot can belong to a group or run after its
  parent timer, but cannot have children. Profiles containing a one-shot
  require a client that understands this setting.
- **Buttons** are bars, menus and buttons beside the game text. See
  [Buttons](#buttons).
- **Keys** use a numeric Qt key code and optional Shift, Control, Alt,
  Meta and Keypad modifiers. See [Keyboard shortcuts](keys.md).
- **Scripts** with enabled ancestors run at startup when enabled. An empty
  source makes a script group. See [Named scripts](scripts.md).

New rules and groups are enabled and run once they are saved. Clear **Enabled**
to keep one off. Imported rules are on too, unless they are off in the file. In a MUSHclient file
a rule without `enabled="y"` is off.
Copies start off, so you can change them first.
**New group** creates a folder in the current type. Select a group before
creating a rule to place it there. Change **Parent** to move an item
under any earlier entry of the same type or back to the top level.
Numbers distinguish duplicate names and indicate creation order.
A disabled ancestor prevents its descendants from running.

**Delete** removes one entry after confirmation. Its direct children
move to its parent. Deleting a button bar or menu deletes what is in it.
Review enabled states after moving or removing a group, especially if it
was disabled.

## Check all Lua

Choose **Statistics → Check all Lua** in the connected or offline editor.
This compiles nonempty Lua bodies and trigger conditions in the current
draft, including disabled rules. Nothing runs or gets saved. Choose an
error to open its category, rule and field with the offending line selected.
The editor uses the rule position in this draft, so duplicate names are fine.

**Back** or Escape stops after the current check. The report shows the
first 100 errors and counts any fields over 256 KiB that it skipped.
Saving still checks every field. Runtime errors and regular expressions
are outside the scope of this syntax check.

## Check disabled parents

Choose **Statistics** in the connected or offline editor to see rule
counts for the current draft, including unsaved changes. The table counts
groups separately. **Ready** means the rule and every parent are enabled.
**Off** means the rule itself is disabled. **Blocked** means the rule is
enabled but a parent is disabled. These counts describe configuration.
They do not measure runtime activity or validate Lua.

Choose a count in the table to inspect that category and status. **Inspect
rules** starts with all off or blocked rules. Filter by name, category or
status and choose **Show more** for the next 50 matches. Choose a rule or
its first disabled ancestor to open it in the editor. **Back** or Escape
returns without changing the draft.

## Advanced trigger options

Choose a match type for each row. **ANSI color** tests original text colors
before highlighting. Pick an index from 0 to 255, the profile default, or
**Any** for one channel. **Lua condition** takes a Lua body such as
`return line == "Start"`. A truthy return matches. Saving checks syntax
without running the condition. Keep it free of side effects because a
multiline trigger can evaluate it on every line.

For a match on the very next nonempty line, add **Line spacer** with a
wait of 1 after the first condition and before the next. Choose **All in
order (multiline)** and set **Additional lines to match** to 1. The total
wait must fit in that window. Without a spacer, conditions can match on
the same line.

Expand **Advanced options** below the patterns. Existing top-level rules
require all conditions on one line. Nested rules accept the first matching
pattern. Pick an explicit mode to keep the same behavior when moving a rule.

- **Any pattern (OR)** uses the first pattern that matches.
- **All in order (multiline)** allows conditions to span lines. For example,
  set **Additional lines to match** to 1 to match “Thunder” followed by
  “Rain” on the same or next nonempty line. Zero keeps the window on one line.
- **Fire length** starts after a match. A trigger without children repeats
  its command and Lua on the extra lines. A parent keeps checking its children.
- **Only pass matches to children** lets child triggers evaluate captured
  text instead of the complete game line. Literal filters forward the first
  match. To forward each occurrence, use a regex capture group such as
  `(rain)` with **Match all occurrences**.
- **Match all occurrences** collects repeated substring or regex matches.
  The trigger body still runs once for the match set.
- **Deactivate after first match** turns the trigger off before its command
  and Lua run. Activate it again to reuse it. This resets fire length to
  zero and requires a trigger without children. With a multiline pattern,
  the first completed sequence counts as a match.
- **Hide line in console** removes the completed line from the main display.
  **Omit line from transcript** excludes it from both text and HTML logs.
  Choose either option or both. Other triggers still see the original line.
  If any matching rule requests either option, it applies to that line.
  For multiline patterns the choice affects the completing line. Lua output
  and nested feeds have their own visibility.
  These are display and logging preferences. Partial text can appear before
  a match completes, scripts can copy it and replay recordings are unaffected.
  Do not use these options to protect secrets.
- **Highlight matches** colors text using the two swatches. These colors
  belong to this trigger. Use the separate **Highlights** tab for grouped
  styling without automation.
- **Play sound** uses a file under the profile’s `media` directory. For
  example, put a WAV file in `media/alerts/rain.wav` and enter
  `alerts/rain.wav`. The editor saves the path and does not copy the audio.

Older M*st versions cannot read rules saved with advanced options.
Keep a copy of your automation file before downgrading.

## Lua syntax feedback

After a short pause in typing, the connected and offline editors compile the
edited Lua body or trigger condition locally. A syntax error appears in the
footer with the rule name and line number. Press **F8** or click the error
to select that line. Editing again clears the previous result. Checks never
run the code, save the rule or send a command. Runtime errors and missing
functions can still occur when a script runs. Drafts larger than 256 KiB
skip live checks. Saving validates every rule regardless of size.

When you know the line number, open the rule and press **Ctrl+G** in
its Lua source or choose **Go to line…**. Enter `7` to select line seven
or `7:3` to put the caret at its third character. Both numbers start at
one. Soft wrapping does not add lines. Press Escape to cancel.

The Lua source heading shows the caret line and column and how many
characters are selected. A tab or a supplementary character counts as
one column. For relative jumps, enter `+3` to select the line three below
the caret or `-2:4` to move to column four two lines above it. A backward
selection uses the caret at its start.

## Opening a failing callback

In a connected game, choose **Log → Show errors**. Use **Open trigger**,
**Open alias**, **Open timer**, **Open key** or **Open script** to inspect
the saved callback that reported an error. The editor opens its Lua body.
If a trigger fails while checking a pattern, **Open condition** takes you
directly to the Lua condition that failed. Check any functions called by
the callback or condition too.

M*st checks the callback identity against the loaded rules, even when names
repeat. A replacement or deletion can invalidate a link. Temporary and
package callbacks, untracked errors and redacted messages stay plain text.
Password prompts hide the list and discard new diagnostics.

## Lua completion

In the connected editor, type part of a name in **Lua source** and press
**Ctrl+Space**. Use ↑ and ↓ to browse matching names. Enter inserts the
selected name in the draft. Escape dismisses the suggestion. Tab retains
normal focus navigation. Undo removes an insertion in one step.

Open **Options → Preferences → Editor → Lua completion** to enable suggestions
while typing and choose a threshold from two to eight characters. Automatic
suggestions require an arrow key before Enter accepts them, so ordinary Enter
still inserts a new line. Click the displayed name to accept it directly.
The list contains Lua keywords and common globals, plus an optional set
of client functions. It also suggests names from the current source field,
including local variables, loop variables, simple assignments, named functions
and parameters. Only declarations before the caret are considered.
Closing a function or loop drops its parameters or loop variables from the
list. Changing branches hides locals from the previous branch. Outer locals
remain available. Comments and strings are skipped.

These are lexical hints. Incomplete blocks, multiline `until` conditions and
variables in their own initializer can produce imprecise suggestions.
Very large drafts without syntax highlighting use only the built-in list.
Completion never runs code or reads other scripts.

## Editing Lua lines

In a Lua body or trigger condition select several lines or place the
caret on one line. Press **Ctrl+]** to indent two spaces, **Ctrl+[** to
remove up to two spaces or one tab, or **Ctrl+/** to toggle line
comments. If every nonblank line already has a comment prefix, the
shortcut removes it. A selection that ends at the start of the next line
leaves that line alone. Each operation takes one undo step. Tab still
moves focus to the next control. In a Lua body, **Edit lines…** also
offers these actions without shortcuts.

Use **Alt+↑** or **Alt+↓** to move the current line or selected lines
one row. Hold **Shift** as well to duplicate them above or below.
The caret or selection follows the moved lines or the new copy.

**Ctrl+Enter** inserts a blank line below the current line or selection.
Use **Ctrl+Shift+Enter** to insert one above. The new line inherits the
indentation of the adjacent line. **Ctrl+Shift+K** deletes the current
line or selected lines. Undo restores them together.

In **Lua source**, place the caret beside a parenthesis, square bracket
or brace and press `Ctrl+Shift+\` to select its partner. Repeat to jump
back. If there are brackets on both sides, the one on the right wins.
The editor skips strings and comments. This command uses the same size
limits as syntax highlighting and is also in **Edit lines…**.

In a Lua body use **Ctrl+F** to find literal text and **Ctrl+H** to
replace it. **Match case** and **Whole word** affect both search and
replacement. Whole words have no adjacent letters, combining marks,
numbers or underscores. For example, searching for `room` with both
options on skips `Room`, `room_id` and `room2`.

Choose **Code only** to skip quoted strings, long strings and comments.
A match that crosses into one of those regions is also excluded from
search, preview and replacement. Combine it with **Whole word** to rename
an identifier without rewriting player messages. For drafts beyond the
syntax highlighting limits, turn off **Code only** to search all text.

**Preview all…** shows 50 substitutions per page. Use **Previous page**
and **Next page** to review the entire draft. Choose a line and column
to close the preview and select that exact match without editing it.
**Back** cancels the preview. **Replace all in draft** applies every
match across all pages in the open body as one undo step.

## Finding and organizing rules

Press **Ctrl+Shift+F** to search names, commands, Lua source and patterns across all
six rule types. Matching ignores case. Click a result or press Enter to
open the first match. If the rule’s Lua body matches, the result shows
its first matching line and opens the source with the text selected.
Press **F3** to advance within that body. Escape clears a nonempty search. Results stop at
100 entries.

**Duplicate** appends a disabled copy of the selected entry with the same
parent. A copied group starts empty. **Move up** and **Move down** change
the order within one rule type. Each command moves only the selected
entry and keeps parent references intact. Moves that would put a child
before its parent are unavailable. Order can change which rule runs
first when two rules match.

**Undo** (Ctrl+Z) and **Redo** (Ctrl+Shift+Z or Ctrl+Y) include entries
from all rule types. Typing in a field counts as one edit until focus
moves. The editor keeps up to 60 edits within a memory budget. Large
rule lists can leave fewer edits available. Saving successfully clears
the edit history. **Ctrl+S** saves changes. Command works in place of
Ctrl on macOS where the operating system passes the shortcut through.

## Trying a pattern or recording a shortcut

In the connected editor, expand **Test trigger patterns** or **Test alias
pattern**. Enter a sample line and choose **Test pattern**. The client uses
its Rust matcher on the selected text pattern, including PCRE2 expressions.
It never sends the sample to the game, runs Lua or fires actions. A test
ignores other conditions and parent rules. If a trigger has several text
patterns, choose one from the list or click **Test next** to try the next
one against the same sample. This wraps back to the first text pattern and
skips prompts, colors, Lua conditions and line spacers. To try those and
multiline behavior, [test the trigger on a recording](#test-a-trigger-on-a-recording).

Triggers offer **First match** and **All matches** independently of the
saved setting. Aliases test all occurrences. Each result shows the full
match and numbered groups, including names when available, alongside their
Lua `matches` indices. Click a range to select that text. Ranges use zero-based
UTF-16 offsets and exclude the end. Each input can contain up to 4096 UTF-8
bytes. Results show up to 64 matches or 256 captures. Closing the panel or
receiving a password prompt clears the sample.

In the offline launcher, **Try literal patterns** compares a sample line
with each contains, starts with or exact trigger pattern. Saving checks
regular expressions.

In a key rule, choose **Record shortcut**, then press the key combination.
The editor fills in the Qt key code and modifier boxes using the graphical
console's mapping. Press Escape to cancel capture. Enter reserved codes
manually, including 16777216 for Escape. Keyboard layout and system
shortcuts can affect the keys that reach the editor.

## Test a trigger on a recording

You can see what a trigger would match before you save it. Make a recording
with **Log → Record replay** first. Then open the trigger in the connected
editor, expand **Test on a recording**, choose a recording and select **Test
on recording**.

Mist plays the recording past your draft, with all its patterns and options.
It uses the same matcher as the game, so prompts, colors, line spacers and
triggers over several lines work too. The result shows the number of matches,
and the time, line and captures of the first 100. Long lines and captures are
cut short.

Nothing is sent to the game, and neither Lua nor the trigger's command runs.
You can keep playing during the test. A long recording can take some minutes.
**Cancel test** stops it, and so does closing the editor. Changing the trigger
or a password prompt clears the result.

Some things differ from the live game, and the result says so for the first
two:

- Lua conditions do not run. When all patterns must match, they count as
  true. Otherwise they are left out. A trigger with only Lua conditions or
  line spacers cannot be tested.
- A folder or trigger around the draft is not tested.
- Your other triggers do not run, so they cannot change or remove a line
  first.

The list shows the recordings Mist named itself in the profile folder. A
recording you gave another name or place is not in it. The test is not
available in a replay, or in the launcher's editor.

## Saving and conflicts

**Save changes** writes every edited type to the selected file. It
preserves saved stopwatch data. Package definitions, temporary rules
and live Lua state are outside this editor. Close or press Escape and
confirm **Discard changes** to drop changes since your last save.

If another session changes the file on disk, reconnect to load that copy before editing live again. Copy any unsaved work first.

If validation fails, your edits stay in the dialog for correction. If
the file changed on disk, copy any drafts you want to keep before
closing and reopening the file. The editor cannot merge concurrent
changes. Saved files are limited to 8 MiB and 64 parent levels.

## Variables

Open **Variables** in the connected editor. Enter a name such as
`tripLimit`, choose Text, Number or Boolean, set the initial value and
select **Add to draft**. Review the generated Lua under **Scripts**.
Save to set the value. Use `MistVars["tripLimit"]` in your other scripts
and move the initializer above any startup scripts that depend on it.

To check a saved variable, select it and choose **Refresh live value**.
This reads that one key in `MistVars` without running Lua. It shows a
snapshot, so refresh again after a script changes the value. Only text,
numbers and booleans are displayed. Long text may be truncated. **Clear**,
switching variables, closing the dialog or receiving a password prompt
clears the snapshot. The live value never replaces the initial value.

The tool offers a dropdown to update existing generated scripts. Custom
Lua stays editable under **Scripts**. Leave `MistVars` available for this
helper. Keep secrets out of scripts because their contents are saved as
plain text. Reload the profile to clear old variable values.

This form writes a script, so its value is set again each time the profile starts.
To see or change every variable your scripts hold, or to keep a value between
sessions, use [Toolbox → Variables](variables.md). It lists the values made
here under `MistVars`.

## Buttons

Choose **Buttons** to make button bars, menus and buttons without a script.

1. Choose **New button**. The first button gets a bar around it. With a bar
   selected, the button goes inside that bar.
2. Enter the name, which is the text on the button, and the **Command** to send.
   Your aliases also see the command, as if you had typed it.
3. Choose **Save and apply**. The bar appears at once.

**New group** makes a bar at the top level. Inside a bar it makes a menu, and a
menu can hold more menus. Use **Parent** to move an entry to another bar or menu,
and the up and down buttons to change the order.

| Field | On | What it does |
|---|---|---|
| Position | Bar | Top, Left, Right or Floating (over the top right of the text) |
| Orientation | Bar | Buttons side by side, or below each other |
| Rows or Columns | Bar | 1 to 99 |
| Empty places before the first button | Bar | Fewer than the rows or columns |
| Push-down button | Button | Stays on until the next click, with a command for each |
| Text direction | Button, menu | Normal, reads downwards or upwards |
| Icon | Button, menu | Up to three text symbols, never a picture file |
| Style sheet | All | Colors and text styles, with the limits in [buttons](buttons.md) |
| Lua | Button, menu | Runs after the command. A menu runs it when it opens |

In Lua, `getButtonState()` is 2 when the button was just pressed down and 1
otherwise. A push-down button starts released each time you open the profile.
Turning off a bar or menu hides everything in it. Deleting one deletes its
contents. Undo brings them back.

**Import XML** reads the buttons of a Mudlet package or profile XML file. The
bars work once you save, so read their commands and Lua first. Bars and buttons
that are off in the file stay off. Mudlet
picture icons are left out, and so are commands of several lines. The editor
names the buttons whose command was left out. To install a whole package, use
the Package Manager.

A profile can have 512 buttons, bars and menus. Clicks do nothing during a
password prompt, while disconnected or after an emergency stop. Commands and Lua
are saved as plain text, so keep passwords out of them.

Profiles from older versions may have a script named after a button that uses
`MistButtons`. It still works. Edit or delete it under **Scripts**.
An older M\*st cannot open an automation file that has buttons in it and says so.
It opens again after you delete the buttons in this version.

## Import MUSHclient XML

Choose **Import XML** in the script editor. Select a trusted MUSHclient
`.MCL` world file or paste a copied XML block and choose **Preview**.
The importer accepts UTF-16 files with a byte order mark. Otherwise it
tries UTF-8 first, even for exports labelled ISO-8859-1. If UTF-8 decoding
fails, the XML declaration can specify any of these encodings.

- Windows-1250 through Windows-1258 and Windows-874, including CP aliases
- ISO-8859-1, read as Windows-1252 for compatibility with Windows exports
- Shift_JIS, Shift-JIS, Windows-31J, GBK, GB18030, Big5 or EUC-KR
- KOI8-R or KOI8-U

The preview labels non-UTF-8 decoders. Check accented names, patterns and
commands before importing. If you see incorrect characters, convert a
copy to UTF-8 using the original code page. Files and their decoded UTF-8 text must fit within 2 MiB.
A preview accepts up to 2,000 entries across the supported sections.

Use the [launcher](mushclient-world.md) to import the connection separately.
The editor reports skipped script and plugin blocks. Check whether your
rules depend on them. It never imports script bodies. For script destinations
(`send_to="12"`) it can rebuild a single literal call such as `Send("look")`
or `world.Note "Ready"`, plus the repeat alias described below. With **Split
commands** enabled, aliases, triggers and timers also accept up to 16
literal Send or Note calls, one per line. The preview labels each action.
A blank line inside the block, a variable, a login command, or an
unsupported call skips the entire block. Numbered arguments are available
only for single calls. Escapes, concatenation, multiple statements on one
line and arbitrary callbacks need manual review. Each rebuilt Send uses
one game command even when splitting is enabled.
Review rules for private data before adding them.

**Variables** imports plain string values as initializers in
**Scripts**. Select each one individually after checking the original file.
Values are hidden in the preview and saved in plain text. M*st skips common
credential names, login commands, unsupported identifiers and duplicate names
ignoring case. These checks cannot identify every secret. Select only the
initializers you need and use `MistVars["sample"]` in Lua. References like
`@sample` in commands still need manual conversion.

1. Select a section. Use **Only skipped rules and warnings** to see what
   needs manual attention. Filter by text or uncheck individual rules.
   **Clear visible** and **Select visible** affect only the rows in view.
   Hidden selections still import and are counted in the summary.
2. For a world with many highlights, **Put colour-only triggers together in
   one group** puts rules with no commands in a **MUSHclient colours** group,
   so you can turn them all on or off at once. Command rules and rules with
   omitted commands stay outside it.
3. Choose **Add rules** to append the section. One **Undo** removes
   the batch. Repeat for other sections as needed. Existing rules stay in place.
4. Review, turn off what you do not want, then save. Rules that are on work
   from then on. The connected pattern tester can check a pattern before you save.

For colours without executable actions, use [Highlights → Import XML](highlights.md#mushclient-colours).
It can retain groups and first-match settings without importing commands.

For triggers, aliases and timers, **Keep original groups** creates a new
folder for each selected group name. The folders are on. Rules that are off in
the file stay off. The preview filter also searches group names. This option and
**Put colour-only triggers together in one group** are mutually exclusive. Ungrouped rules stay at the top level.

The default is file order. When [triggers](https://www.gammon.com.au/mushclient/functions/SetTriggerOption.html)
or [aliases](https://www.gammon.com.au/mushclient/functions/SetAliasOption.html)
have sequence numbers, choose **Use MUSHclient sequence order** to preview
and append them lowest first. Missing numbers count as 100 and ties keep
file order. Invalid numbers outside 0–10,000 or non-integers are skipped.
Switching order keeps your selections and filter. The option orders the
incoming section once. Existing rules stay in place, and imported rules
do not retain a separate priority field or their original active state.

The importer recognizes regular expressions, simple
`*` wildcards, case folding and repeated matches.

Import the complete world to resolve custom colours 1–16 from its palette.
[MUSHclient colour 17](https://www.gammon.com.au/mushclient/relnotes/3.41.html)
uses explicit text and background colours. An omitted explicit background
defaults to black. Review the preview swatches before importing. Missing or
ambiguous palette references are skipped. Each imported trigger keeps its
own colours in **Triggers** without changing the console palette.
To import the colours separately, open [Highlights](highlights.md) before
choosing **Import XML**. That route skips commands and adds matching rules
to a group without creating automation triggers.

Aliases, Send now function-key macros (F1–F12 with optional Shift) and
keypad bindings (digits and arithmetic keys with optional Ctrl) generate
quoted Lua `send` calls. A single trigger command uses the Command
field. Replace macros put text in the command line without sending it.
Insert macros place literal text at the current cursor or replace just
the selection. They leave the rest of the draft intact and do not send
anything. Insert and Replace both require a single literal line.

In a M*st key script, use `return mistInsertText("example")` for the same
insertion. The browser keeps the draft and cursor position local. An edit
is discarded if the draft or selection has changed while the key script
runs, if the line is hidden for a password, or if the result would exceed
8,192 UTF-8 bytes. Returning a plain Lua string has no editing effect.

For a trigger or alias such as `trade * for *` with the command
`give %1 to %2`, choose **Convert %1–%9 arguments**. This resets the preview.
Use up to nine simple wildcards or numbered regular expression captures.
Arguments may repeat. Review the generated Lua before enabling the rule.
Even a simple command can act on text chosen by another player.

Each value must start with an ASCII letter or digit. The rest may also
contain spaces, underscores and hyphens, up to 256 characters total.
Every command with substitutions must begin with a fixed verb. The
importer allows up to 4,096 characters per command assuming every capture
uses its full allowance. If you also enable splitting, all captures are
checked before the first send. A missing or invalid value cancels the
whole list. Both conversion options are off by default.

The preview marks MUSHclient [output notes](https://www.gammon.com.au/mushclient/doc/general/note.html)
(`send_to="2"`) as **Local output**. Triggers, aliases and timers print the
note in the console with a trailing newline. Semicolons and line breaks
stay in the note even with command splitting enabled. A trigger or alias
can use the same **Convert %1–%9 arguments** option and value limits as
game commands. Timers accept literal notes only.

By default, the importer expects a single literal game command for sends to the server. Choose **Split
commands at semicolons and line breaks** only if those characters separate
commands in your world. Changing this option resets the preview, including
shortcut choices. Review each line before importing. Triggers, aliases,
timers, Send now macros and keypad bindings can send up to 16 commands in order.
A final delimiter is allowed. An empty command within the list, a detected
login command or an unsupported substitution skips the whole list. A
colour trigger can still import its colours with a warning.

For named macros and conflicting bindings, use **Record shortcut** in
the preview. Choose a combination unused in the draft and the incoming
section. Unassigned macros are skipped. The preview counts empty key slots
as **unbound** and leaves them out of the skipped-rules filter.

### Interval and clock timers

Select **Timers** to review each interval in milliseconds and the command
it will send. M*st accepts repeating and one-shot intervals from 1 ms to just under
24 hours with up to three decimal places in the seconds field. Imported
timers run once you save, unless they are off in the file. Check the interval
first. A short interval can send many commands very quickly.

The preview shows the first delay and repeat interval for timers with
[MUSHclient offsets](https://www.gammon.com.au/mushclient/functions/SetTimerOption.html).
For a one-shot it subtracts the offset and imports the resulting delay as
**Once after**. One-shots stay in the editor after firing. The preview
skips offsets outside the interval, zero intervals, clock times with nonzero offsets,
timers that run while disconnected, and unsupported script actions.
For [fixed-time timers](https://www.gammon.com.au/mushclient/functions/GetTimerOption.html)
the preview shows **Daily at** or **Once at** in local time. Midnight is
valid. Check that the local time is right before enabling the timer.
Timer commands must be literal. The capture option applies to triggers
and aliases only.

### Repeat game command

The importer recognizes the numbered alias that wraps a command in
[MUSHclient’s EvaluateSpeedwalk](https://www.gammon.com.au/mushclient/functions/EvaluateSpeedwalk.html)
and calls Execute. It creates a **Repeat game command** alias.
After enabling and saving, type `#3 north` to send `north` three times.
Each send goes directly to the game. Repetition is immediate, so check
your game’s rate limits before using a large count.

Use 1 to 99 repetitions of one plain command. The replacement rejects
empty commands, common login verbs, control characters, semicolons,
parentheses and slashes. It does not expand other aliases, reverse paths
or interpret scripts. Review any custom command separators in your profile.
