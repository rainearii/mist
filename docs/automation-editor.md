# Edit automation

## While playing

Open **Toolbox → Script editor** (Alt+E). The left toolbar switches categories. Expand
folders in the tree to see their rules.

**Toolbox → Triggers**, **Aliases**, **Timers**, **Scripts** and **Keys** go straight to a
category. For buttons, open the editor and choose **Buttons**.
[Highlights](highlights.md), below **Keys**, sets colors and groups. Highlights save
separately and never run Lua.

**Log → Show errors** lists up to 100 recent Lua errors from this session. Errors aren't
recorded during a password prompt.

To make a trigger from game text, select up to 4,096 characters on one console line and
right-click **Add trigger…**. The editor opens with a **Contains** rule that matches the
text literally, punctuation included. Check the pattern, name the trigger and add an
action. Nothing is saved or runs until you choose **Save and apply**. This isn't available
during password entry or a replay.

### Build a trigger from a sample

Use this when part of a line changes, such as a name.

1. In a trigger you made from selected console text, expand **Capture changing text**. To
   type or paste an example instead, open a trigger while connected, expand **Test trigger
   patterns**, enter a **Sample line** and choose **Build from sample**.
2. Select a part that changes, name it if you like, and choose **Add capture**. In
   `[Bob] gives (42) coins.`, mark `Bob` as `giver` and `42` as `qty`.
3. Console text updates the first pattern as you mark it. With a typed sample, review the
   regex and choose **Add generated pattern**. It fills a blank starter row or adds a new
   pattern, and your existing conditions stay.
4. Test it on a second line before saving.

Digits match numbers, a single word matches text without spaces, and a phrase can include
spaces. Captures are numbered in line order, so Lua can read the amount as `matches[3]` or
`matches["qty"]`. Leave fixed text between captures. It becomes part of the pattern, with
its punctuation escaped, so keep secrets out of samples.

### Your first alias

1. Choose **Aliases → New alias** and name it `Supplies`.
2. Set **Regular expression** to `^supplies$`.
3. Enter `send("inventory")` in the Lua field.
4. Click **Save and apply** or press **Ctrl+S**, then close the editor.

Type `supplies` in the game and M\*st sends `inventory`.

### What happens when you save

The first save creates `mist-automation.json` in your profile directory. An automation
file set in the launcher or with `--automation` is used instead. Keep the file and profile
directory private. If the file is ever damaged, the game opens without its rules and
[keeps a copy](backup.md#a-damaged-file).

Enabled Lua can run on your computer when you save and when you reconnect. Only use code
you trust.

M\*st checks patterns and compiles Lua before it changes the file or runs anything. New
and changed scripts that are enabled run at once. If one fails, the editor shows a warning
and the source stays saved for you to correct.

Deleting or disabling a script leaves what it already set up, such as globals and
temporary callbacks. Restart to clear those. Changing a category gives its named rules new
numeric IDs, and editing timers restarts the enabled named timers.

The editor shows permanent named rules, including ones made by Lua, but not package
internals, temporary callbacks or external startup files. You need a live connection with
ordinary input, not a replay or snapshot.

## Emergency stop

Click the stop sign beside the timing display or choose **Toolbox → Emergency stop**
(Ctrl+Alt+S). This cancels your walk and pauses triggers, aliases, timers, key bindings,
event handlers and automation buttons. **Typed commands go directly to the game while
paused.**

Click again to resume. Overdue timers fire once and pending enabled scripts run. Your Lua
keeps what it has stored.

The stop also ends a running script, such as one stuck in an endless loop, and **Show
errors** says where it was. Text that was waiting still appears, but triggers don't run on
it. If scripts keep M\*st busy for more than three seconds, a bar above the command line
offers the stop. M\*st never ends a script by itself, because a large package can take a
while to load.

The stop can't take back commands that were already sent. While paused, Lua that you run
yourself and widget callbacks still work. In the [browser version](browser.md) the stop
can't reach a stuck script, so reload the page.

### If a script does not stop

Some scripts can't be interrupted, for example during one slow text pattern or while
waiting for another program. If a script still runs two seconds after a stop, the bar says
so. **Emergency stop** then ends M\*st for this game, and you lose what wasn't saved since
the last autosave. Your other games go on. Pressing the stop several times before the bar
says this does no harm.

**Disconnect** and closing the game also end M\*st after a few seconds when a script
doesn't stop. In a terminal without the page, end the program from another window.

### Stop one script

If one trigger, alias, timer, key, button, script or event handler is the cause, the bar
names it and its package. **Stop this script** ends only that one and switches it off,
with everything inside it. The rest of your automation goes on. **Show errors** says where
the script was.

The bar then says what is off. **Turn on again** brings it back. **Dismiss** only hides
the bar.

Switching off isn't saved. The item is on again after you restart M\*st, install or remove
a package, or save a change to items of its kind in the editor. Until then the editor
still shows it as on. Scripts can also turn it on, for example with `enableTrigger`.

- A one-shot timer, or an event handler that belongs to no script item, is stopped but not
  switched off. The bar says that it can start again.
- **Turn on again** doesn't rerun a script that was stopped while loading. Only its event
  handlers come back. Restart M\*st to load it again.
- For Lua outside any item, such as a script file, the bar shows the file and line and
  offers only the emergency stop.
- If many short scripts add up, the bar names none of them.

## Safe start

Use this if a script or package breaks or freezes the game as soon as it opens. Tick
**Safe start** beside **Connect** in the launcher, or add `--safe-start` on the command
line. It applies to one connection and isn't saved.

None of your scripts, triggers, aliases, timers, keys, buttons, packages, modules or
startup scripts run, and a line above the game text says so. The game can't offer you
packages or maps. What you type goes directly to the game.

The editor and the Package Manager still open, with every item switched as you left it.
Correct or switch off the one that causes the problem, save, and open the game again
without safe start. Safe start itself changes none of your items.

Safe start can't be used with a replay or a snapshot.

## While disconnected

To edit named rules while the game is closed, choose a profile in the desktop launcher and
open **Options → Scripts**. A new game shows that tab after you have opened the game once.
Enter an existing or new `.json` path under **Automation file to load and save** and
choose **Edit automation…**. Use an absolute path, or in portable mode a path relative to
`data/`.

This editor checks Lua syntax and regular expressions without running the rules. Starting
a game with the file can run scripts, access files and send commands to the server, so use
only files and Lua code you trust.

### Add a rule offline

1. Choose **Aliases** under **Rule type** and select **New rule**.
2. Change the name to `Supplies` and set **Regular expression** to `^supplies$`.
3. Enter this Lua source:

```lua
send("inventory")
```

4. Choose **Save changes** and close the editor.
5. Save the connection in the launcher so it remembers the path.

The next time you connect with this file, typing `supplies` runs the alias.

## Types and groups

- **Aliases** use regular expressions. An empty expression can match every command.
- **Triggers** accept contains, starts with, exact, regex and prompt patterns, ANSI
  colors, line spacers and Lua conditions. **Add pattern** adds another condition. The
  optional **Command** goes to the game before the Lua body runs. An empty text pattern
  matches nothing, and the editor says so beside it. To match blank lines, use the regex
  `^$`.
- **Timers** repeat, run once, or fire at a time of day. See [Timers](#timers).
- **Buttons** are bars, menus and buttons beside the game text. See [Buttons](#buttons).
- **Keys** use a numeric Qt key code and optional Shift, Control, Alt, Meta and Keypad
  modifiers. See [Keyboard shortcuts](keys.md).
- **Scripts** run at startup when they and every parent are enabled. An empty source makes
  a script group. See [Named scripts](scripts.md).

### On and off

New rules and groups are on, and work once you save them. Clear **Enabled** to keep one
off. Imported rules are on too, unless they are off in the file. In a MUSHclient file, a
rule without `enabled="y"` is off. Copies start off, so you can change them first.

### Groups

**New group** creates a folder in the current type. Select a group before creating a rule
to put the rule inside it. Change **Parent** to move an item under any earlier entry of
the same type, or back to the top level. Nothing inside a disabled group or parent runs.
Numbers tell apart items with the same name and show the order they were created.

**Delete** removes one entry after you confirm. Its direct children move to its parent.
Deleting a button bar or menu deletes what is in it. After moving or removing a group,
check which rules are on, especially if the group was off.

### Timers

A timer repeats at an interval of 0 through 86,399,999 milliseconds. A zero interval can
run very often. A timer under another timer waits for its parent to fire.

**Run once** makes an interval timer fire a single time, after at least 1 ms. It turns
itself off before its action runs, even if the script fails. If it fires while you edit
another category, saving keeps it off. If you were editing timers, you still have to
reopen the editor. To start another countdown, enable it in the editor or call
`enableTimer("Reminder")`. It can be in a group or run after its parent timer, but can't
have children. Profiles with a one-shot need a client that understands this setting.

**First-fire offset in milliseconds** shortens only the first wait of a repeating timer.
With a 60,000 ms interval and a 15,000 ms offset, it first fires after 45 seconds and then
every minute. Turning the timer or its group on again restarts that countdown. Missed
intervals make it fire once, and the next one stays on schedule. Offsets need a timer at
the top level or in a folder. Clear the offset before you move the timer under another
timer or select **Run once**. Profiles with nonzero offsets need build 99 or later.

For a time of day, choose **Schedule → Local clock time** and enter a 24-hour time such as
`08:30` or `21:15:30.250`. It fires every day, or only at the next occurrence with **Run
once**. Clock timers need build 100 or later, must be at the top level or in a folder, and
can't use interval offsets.

- M*st uses your computer's time zone when it schedules the timer. If you change time
  zones, turn the timer off and on again.
- A time skipped when the clocks change in spring doesn't fire that day. A time that
  occurs twice in autumn fires only the first time.
- If a running session resumes after a missed time, the timer fires once. After a restart
  it waits for the next occurrence and doesn't make up for missed days.

## Check all Lua

In the connected or offline editor, **Statistics → Check all Lua** checks the syntax of
all nonempty Lua bodies and trigger conditions in your draft, including disabled rules.
Nothing runs or gets saved.

Choose an error to open its rule with the bad line selected, even if names repeat.
**Back** or Escape stops after the current check. The report shows the first 100 errors
and counts any fields over 256 KiB that it skipped. Saving still checks every field.

Runtime errors and regular expressions aren't checked.

## Check disabled parents

**Statistics** in the connected or offline editor counts the rules in your draft,
including unsaved changes. Groups are counted separately.

- **Ready**: the rule and every parent are enabled.
- **Off**: the rule itself is disabled.
- **Blocked**: the rule is enabled but a parent is disabled.

The counts don't show whether a rule has run or whether its Lua is valid.

Choose a count to see those rules. **Inspect rules** starts with all off or blocked rules.
Filter by name, category or status, and choose **Show more** for the next 50 matches.
Choose a rule or its first disabled ancestor to open it in the editor. **Back** or Escape
returns without changing the draft.

## Advanced trigger options

Each pattern row has a match type.

- **ANSI color** tests the original text colors, before highlighting. For each channel
  pick an index from 0 to 255, the profile default, or **Any**.
- **Lua condition** takes a Lua body such as `return line == "Start"` and matches when the
  result is truthy. Saving checks its syntax without running it. It should only test,
  never change anything, because a multiline trigger can run it on every line.
- **Line spacer** makes the next condition wait for a later line. To match on the very
  next nonempty line, add a spacer with a wait of 1 between the two conditions. Choose
  **All in order (multiline)** and set **Additional lines to match** to 1. The total wait
  must fit in that window. Without a spacer, conditions can match on the same line.

Expand **Advanced options** below the patterns for the rest. If you pick no mode,
top-level rules need all conditions on one line, and nested rules accept the first pattern
that matches. Pick a mode to keep a rule working the same after you move it.

- **Any pattern (OR)** uses the first pattern that matches.
- **All in order (multiline)** lets conditions span lines. For example, set **Additional
  lines to match** to 1 to match “Thunder” followed by “Rain” on the same or next nonempty
  line. Zero keeps it to one line.
- **Fire length** repeats the command and Lua on that many extra lines after a match. A
  trigger with children keeps checking its children instead.
- **Only pass matches to children** gives child triggers the captured text instead of the
  whole line. Literal patterns pass on only the first match. To pass on each one, use a
  regex capture group such as `(rain)` with **Match all occurrences**.
- **Match all occurrences** collects every substring or regex match on the line. The
  trigger still runs once for all of them.
- **Deactivate after first match** turns the trigger off before its command and Lua run.
  Turn it on again to reuse it. This sets fire length to zero and needs a trigger without
  children. A completed multiline sequence counts as the match.
- **Hide line in console** removes the completed line from the main display. **Omit line
  from transcript** leaves it out of both text and HTML logs. You can use both. Neither is
  safe for secrets, see [hidden lines](#hidden-lines).
- **Highlight matches** colors the text with the two swatches. The colors belong to this
  trigger. For colors without automation, use the **Highlights** tab.
- **Play sound** plays a file from the profile's `media` directory. For example, put a WAV
  file in `media/alerts/rain.wav` and enter `alerts/rain.wav`. The editor saves the path
  and doesn't copy the audio.

Older M\*st versions can't read rules with advanced options. Copy your automation file
before downgrading.

### Hidden lines

Don't use the hide and omit options to protect secrets. Part of the text can appear before
a match completes, scripts can copy it, and replay recordings still contain it.

Other triggers still see the original line. One matching rule is enough to hide or omit a
line. For multiline patterns that is the line that completes the match. Lua output and
nested feeds have their own visibility.

## Lua syntax feedback

Shortly after you stop typing, both editors check the syntax of the Lua body or trigger
condition you're editing. An error appears in the footer with the rule name and line
number. Press **F8** or click it to select that line. Editing again clears it.

Checks happen on your computer and never run the code, save the rule or send a command.
They can't find runtime errors or missing functions. Drafts larger than 256 KiB skip live
checks. Saving checks every rule regardless of size.

To go to a line, press **Ctrl+G** in the Lua source or choose **Go to line…**. Enter `7`
for line seven or `7:3` for its third character. Both numbers start at one, and soft
wrapping doesn't add lines. Enter `+3` to go three lines below the caret or `-2:4` for
column four two lines above it. If you selected text backward, the caret is at the start
of the selection. Press Escape to cancel.

The Lua source heading shows the caret's line and column and how many characters are
selected. A tab or a supplementary character counts as one column.

## Opening a failing callback

In a connected game, choose **Log → Show errors**. **Open trigger**, **Open alias**,
**Open timer**, **Open key** or **Open script** opens the Lua body of the saved item that
reported the error. If a trigger failed while checking a pattern, **Open condition** opens
that Lua condition. The fault may also be in a function it calls.

M\*st finds the exact item even when names repeat. If the item was replaced or deleted,
the link may no longer work. Temporary and package callbacks, untracked errors and
redacted messages have no link. Password prompts hide the list and discard new errors.

## Lua completion

In the connected editor, type part of a name in **Lua source** and press **Ctrl+Space**.
A list opens beside the cursor. Tab or Enter inserts the marked name, and ↑ and ↓ mark another
one. Escape closes the list. While no list is open, Tab moves to the next control. Undo removes
an insertion in one step.

To get suggestions while typing, open **Options → Preferences → Editor → Lua completion**.
Choose after how many characters, from two to eight. To accept one, press Tab or click it, or
press an arrow key and then Enter. Enter alone still starts a new line.

The list has Lua keywords and functions, and all functions of the client unless you turn those
off. First come names from the source field you're in: local and loop variables, simple
assignments, named functions and parameters. They must be declared before the caret,
outside comments and strings. Parameters and loop variables leave the list when their
function or loop closes. Locals from a previous branch are hidden, and outer locals stay.

The suggestions are based only on the text. They can be off in incomplete blocks,
multiline `until` conditions, and variables used in their own initializer. Very large
drafts without syntax highlighting show only the built-in list, and only with Ctrl+Space.
Completion never runs code or reads other scripts.

## Editing Lua lines

A new line starts with the same indentation as the one before, and one level deeper after
`then`, `do`, `else`, `repeat`, `function` or an open bracket. `end`, `else`, `until` or a closing
bracket on a line of its own moves back to the line that it closes. Lines inside a long string
are left alone, and so are very large drafts and trigger conditions, which only keep the
indentation.

These work in a Lua body or trigger condition, on the current line or the selected lines.

| Press | To |
|---|---|
| **Ctrl+]** | Indent two spaces |
| **Ctrl+[** | Remove up to two spaces or one tab |
| **Ctrl+/** | Turn line comments on, or off if every nonblank line has one |
| **Alt+↑** or **Alt+↓** | Move one row |
| **Shift+Alt+↑** or **Shift+Alt+↓** | Duplicate above or below |
| **Ctrl+Enter** | Insert a blank line below, with the same indentation |
| **Ctrl+Shift+Enter** | Insert a blank line above, with the same indentation |
| **Ctrl+Shift+K** | Delete |

A selection that ends at the start of the next line leaves that line alone. The caret or
selection follows moved lines or the new copy. Each indent or comment change takes one
undo step, and undo restores deleted lines together.
In a Lua body, **Edit lines…** offers all of these without shortcuts.

In **Lua source**, put the caret beside a parenthesis, square bracket or brace and press
`Ctrl+Shift+\` to select its partner. Press it again to jump back. If there are brackets
on both sides, the one on the right wins. Strings and comments are skipped. This has the
same size limits as syntax highlighting and is also in **Edit lines…**.

### Find and replace

In a Lua body, **Ctrl+F** finds literal text and **Ctrl+H** replaces it. These options
affect both:

- **Match case** treats `Room` and `room` as different.
- **Whole word** skips matches with a letter, combining mark, number or underscore beside
  them. A search for `room` with both options on skips `Room`, `room_id` and `room2`.
- **Code only** skips quoted strings, long strings and comments, and any match that
  crosses into one. Use it with **Whole word** to rename an identifier without changing
  your messages. Turn it off for drafts too large for syntax highlighting.

**Preview all…** shows 50 replacements per page. **Previous page** and **Next page** go
through the whole draft. Choose a line and column to close the preview and select that
match unchanged. **Back** cancels. **Replace all in draft** replaces every match on all
pages in the open body as one undo step.

## Finding and organizing rules

Press **Ctrl+Shift+F** to search names, commands, Lua source and patterns in all six rule
types. Upper and lower case don't matter. Click a result, or press Enter to open the first
one. If the match is in the Lua body, the result shows the first matching line and opens
the source with the text selected. Press **F3** for the next match in that body. Escape
clears the search. Results stop at 100 entries.

**Duplicate** adds a disabled copy with the same parent. A copied group starts empty.

**Move up** and **Move down** change the order within one rule type. Order can decide
which rule runs first when two match. Only the selected entry moves, never before its
parent, and parents stay the same.

**Undo** (Ctrl+Z) and **Redo** (Ctrl+Shift+Z or Ctrl+Y) cover all rule types. Typing in a
field counts as one edit until you leave it. The editor keeps up to 60 edits, or fewer
with large rule lists because memory is limited. Saving successfully clears the history.

**Ctrl+S** saves. On macOS, Command works in place of Ctrl where the system passes the
shortcut through.

## Trying a pattern or recording a shortcut

In the connected editor, expand **Test trigger patterns** or **Test alias pattern**, enter
a sample line and choose **Test pattern**. M\*st uses its Rust matcher on the selected
text pattern, including PCRE2 expressions. It never sends the sample to the game, runs Lua
or fires actions.

A test ignores other conditions and parent rules. If a trigger has several text patterns,
choose one from the list, or click **Test next** to go through them with the same sample.
It wraps around, and skips prompts, colors, Lua conditions and line spacers. To try those,
or patterns over several lines, [test the trigger on a
recording](#test-a-trigger-on-a-recording).

For triggers you can choose **First match** or **All matches**, whatever the saved setting
is. Aliases test all occurrences. Each result shows the full match and the numbered
groups, with names if they have them, and their Lua `matches` indices. Click a range to
select that text. Ranges are zero-based UTF-16 offsets and exclude the end.

Each input can have up to 4096 UTF-8 bytes. Results show up to 64 matches or 256 captures.
Closing the panel or getting a password prompt clears the sample.

In the offline launcher, **Try literal patterns** compares a sample line with each
contains, starts with or exact trigger pattern. Regular expressions are checked when you
save.

### Record a shortcut

In a key rule, choose **Record shortcut** and press the key combination. The editor fills
in the Qt key code and modifier boxes, using the graphical console's mapping. Escape
cancels, so enter reserved codes by hand, including 16777216 for Escape itself. Your
keyboard layout and system shortcuts can affect which keys reach the editor.

## Test a trigger on a recording

See what a trigger would match before you save it.

1. Make a recording with **Log → Record replay**.
2. Open the trigger in the connected editor and expand **Test on a recording**.
3. Choose a recording and select **Test on recording**.

Mist plays the recording past your draft, with all its patterns and options and the same
matcher as the game. Prompts, colors, line spacers and triggers over several lines work
too. The result shows how many matches there were, and the time, line and captures of the
first 100. Long lines and captures are cut short.

Nothing is sent to the game, and neither Lua nor the trigger's command runs. A long
recording can take some minutes, and you can keep playing. **Cancel test** or closing the
editor stops it. Changing the trigger or a password prompt clears the result.

Some things differ from the live game. The result mentions the first two:

- Lua conditions don't run. When all patterns must match, they count as true. Otherwise
  they are left out. You can't test a trigger that has only Lua conditions or line
  spacers.
- A folder or trigger around the draft isn't tested.
- Your other triggers don't run, so they can't change or remove a line first.

The list shows only recordings Mist named itself in the profile folder, not ones you gave
another name or place. You can't use the test in a replay or in the launcher's editor.

## Saving and conflicts

**Save changes** writes every rule type you edited to the selected file and keeps saved
stopwatch data. Package definitions, temporary rules and live Lua state aren't part of
this editor. To drop changes since your last save, close or press Escape and confirm
**Discard changes**.

If a check fails, your edits stay in the dialog for you to correct.

The editor can't merge changes. If another session changed the file on disk, first copy
any unsaved work you want to keep. Then close and reopen the file. For live editing,
reconnect to load the new copy.

Saved files are limited to 8 MiB and 64 parent levels.

## Variables

This form writes a script that sets a variable each time the profile starts. To see or
change every variable your scripts hold, or to keep a value between sessions, use [Toolbox
→ Variables](variables.md). It lists the values made here under `MistVars`.

1. Open **Variables** in the connected editor.
2. Enter a name such as `tripLimit`, choose Text, Number or Boolean, set the initial value
   and select **Add to draft**.
3. Review the generated Lua under **Scripts**, then save to set the value.

Use `MistVars["tripLimit"]` in your other scripts, and move the initializer above any
startup scripts that need it. Don't use the name `MistVars` for something else.

The dropdown updates scripts you generated earlier. Custom Lua stays editable under
**Scripts**. Scripts are saved as plain text, so keep secrets out of them. Reload the
profile to clear old variable values.

To check a saved variable, select it and choose **Refresh live value**. This reads that
one key in `MistVars` without running Lua. Refresh again after a script changes it. Only
text, numbers and booleans are shown, and long text may be cut short. **Clear**, switching
variables, closing the dialog or a password prompt clears the value shown. It never
replaces the initial value.

## Buttons

Choose **Buttons** to make button bars, menus and buttons without a script.

1. Choose **New button**. The first button gets a bar around it. With a bar selected, the
   button goes inside that bar.
2. Enter the name, which is the text on the button, and the **Command** to send. Your
   aliases also see the command, as if you had typed it.
3. Choose **Save and apply**. The bar appears at once.

**New group** makes a bar at the top level. Inside a bar it makes a menu, and a menu can
hold more menus. Use **Parent** to move an entry to another bar or menu, and the up and
down buttons to change the order.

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

In Lua, `getButtonState()` is 2 when the button was just pressed down and 1 otherwise. A
push-down button starts released each time you open the profile. Turning off a bar or menu
hides everything in it. Deleting one deletes its contents. Undo brings them back.

A profile can have 512 buttons, bars and menus. Clicks do nothing during a password
prompt, while disconnected or after an emergency stop. Commands and Lua are saved as plain
text, so keep passwords out of them.

**Import XML** reads the buttons of a Mudlet package or profile XML file. The bars work
once you save, so read their commands and Lua first. Bars and buttons that are off in the
file stay off. Mudlet picture icons and commands of several lines are left out, and the
editor names the buttons whose command was left out. To install a whole package, use the
Package Manager.

Profiles from older versions may have a script named after a button that uses
`MistButtons`. It still works. Edit or delete it under **Scripts**. An older M\*st can't
open an automation file that has buttons in it and says so. It opens again after you
delete the buttons in this version.

## Import MUSHclient XML

Choose **Import XML** in the script editor. Select a MUSHclient `.MCL` world file you
trust, or paste a copied XML block, and choose **Preview**. To import the connection, use
the [launcher](mushclient-world.md).

1. Select a section. **Only skipped rules and warnings** shows what you need to look at
   yourself. Filter by text or uncheck individual rules. **Clear visible** and **Select
   visible** affect only the rows in view. Selected rows that are hidden are still
   imported and counted in the summary.
2. For a world with many highlights, **Put colour-only triggers together in one group**
   puts rules with no commands in a **MUSHclient colours** group, so you can switch them
   all at once. Rules with commands, or whose commands were left out, stay outside it.
3. Choose **Add rules** to add the section after your existing rules, which stay in place.
   One **Undo** removes the batch. Repeat for other sections.
4. Review the rules for private data and turn off what you don't want, then save. Rules
   that are on work from then on. The connected pattern tester can check a pattern before
   you save.

Files and their decoded UTF-8 text must fit within 2 MiB. A preview accepts up to 2,000
entries across the supported sections. The importer recognizes regular expressions, simple
`*` wildcards, case folding and repeated matches.

### Text encoding

UTF-16 files need a byte order mark. For other files the importer tries UTF-8 first, even
for exports labelled ISO-8859-1. If that fails, the XML declaration can name one of these:

- Windows-1250 through Windows-1258 and Windows-874, including CP aliases
- ISO-8859-1, read as Windows-1252 for compatibility with Windows exports
- Shift_JIS, Shift-JIS, Windows-31J, GBK, GB18030, Big5 or EUC-KR
- KOI8-R or KOI8-U

The preview says when it used one of these. Check accented names, patterns and commands
before importing. If you see wrong characters, convert a copy to UTF-8 using the original
code page.

### Groups and order

For triggers, aliases and timers, **Keep original groups** makes a new folder for each
selected group name. The folders are on. Rules that are off in the file stay off, and
rules without a group stay at the top level. The preview filter also searches group names.
You can't combine this with **Put colour-only triggers together in one group**.

Rules come in file order. If
[triggers](https://www.gammon.com.au/mushclient/functions/SetTriggerOption.html) or
[aliases](https://www.gammon.com.au/mushclient/functions/SetAliasOption.html) have
sequence numbers, choose **Use MUSHclient sequence order** to preview and add them lowest
first. Missing numbers count as 100 and ties keep file order. Rules with numbers outside
0–10,000 or non-integers are skipped. Switching order keeps your selections and filter.
This sorts the incoming section once. Imported rules don't keep a separate priority field
or their original active state.

### Colours

Import the complete world, so custom colours 1–16 can be read from its palette. Missing or
ambiguous palette references are skipped. [MUSHclient colour
17](https://www.gammon.com.au/mushclient/relnotes/3.41.html) uses explicit text and
background colours, and a missing background becomes black. Check the preview swatches
before importing. Each imported trigger keeps its own colours in **Triggers** and doesn't
change the console palette.

To import only the colours, open [Highlights](highlights.md) and choose [Import
XML](highlights.md#mushclient-colours) there. That skips commands and creates no triggers.
It adds the matching rules to a group, and can keep groups and first-match settings.

### Commands

By default the importer expects a single literal game command for sends to the server.
Choose **Split commands at semicolons and line breaks** only if those characters separate
commands in your world. Triggers, aliases, timers, Send now macros and keypad bindings can
then send up to 16 commands in order. Changing this resets the preview, including shortcut
choices. Check each line before importing.

A final delimiter is allowed. An empty command within the list, a detected login command
or an unsupported substitution skips the whole list. A colour trigger can still import its
colours, with a warning.

A single trigger command goes in the Command field. These become quoted Lua `send` calls:

- aliases
- Send now function-key macros (F1–F12 with optional Shift)
- keypad bindings (digits and arithmetic keys with optional Ctrl)

Replace macros put text in the command line without sending it. Insert macros put literal
text at the cursor or in place of the selection, and leave the rest of your draft alone.
They don't send anything either. Both need a single literal line.

For named macros and conflicting bindings, use **Record shortcut** in the preview and
choose a combination that neither your draft nor the incoming section uses. Macros
without one are left out and counted as **need a shortcut**. MUSHclient puts 17 of them
(up, look, say, quit and so on) in every world, even if you never made any. Empty key
slots are counted as **unbound** and don't show in the skipped-rules filter.

In a M\*st key script, `return mistInsertText("example")` inserts text the same way. In
the browser, the draft and cursor position stay local. The insertion is dropped if the
draft or selection changed while the key script ran, if the line is hidden for a password,
or if the result would exceed 8,192 UTF-8 bytes. Returning a plain Lua string doesn't edit
anything.

### Commands with captured text

For a trigger or alias such as `trade * for *` with the command `give %1 to %2`, choose
**Convert %1–%9 arguments**. This resets the preview. You can use up to nine simple
wildcards or numbered regular expression captures, and repeat them. Review the generated
Lua before enabling the rule. Even a simple command can act on text chosen by another
player.

Each value must start with an ASCII letter or digit. The rest may also contain spaces,
underscores and hyphens, up to 256 characters total. Every command with substitutions must
begin with a fixed verb. A command can have up to 4,096 characters, counting every capture
at its full length.

If you also split commands, all captures are checked before the first send. A missing or
invalid value cancels the whole list. Both conversion options are off by default.

### Output notes

MUSHclient [output notes](https://www.gammon.com.au/mushclient/doc/general/note.html)
(`send_to="2"`) show as **Local output** in the preview. Triggers, aliases and timers
print the note in the console with a trailing newline. Semicolons and line breaks stay in
the note even with command splitting on. A trigger or alias can use **Convert %1–%9
arguments** with the same value limits as game commands. Timers accept literal notes only.

### Scripts and plugins

Script bodies are never imported. The editor lists the script and plugin blocks it
skipped, so check whether your rules depend on them.

For script destinations (`send_to="12"`) it can rebuild a single literal call such as
`Send("look")` or `world.Note "Ready"`, plus the [repeat alias](#repeat-game-command).
With **Split commands** enabled, aliases, triggers and timers also accept up to 16 literal
Send or Note calls, one per line. The preview labels each action. Each rebuilt Send uses
one game command even when splitting is enabled. Numbered arguments work only for single
calls.

A blank line inside the block, a variable, a login command or an unsupported call skips
the entire block. Look at escapes, concatenation, multiple statements on one line and
arbitrary callbacks yourself.

### Imported variables

**Variables** imports plain string values as initializers in **Scripts**. The preview
hides the values, and they are saved in plain text. Check the original file, then select
each one you need and use it in Lua as `MistVars["sample"]`. Convert references like
`@sample` in commands by hand.

M\*st skips common credential names, login commands, unsupported identifiers and duplicate
names ignoring case. These checks can't recognize every secret.

### Interval and clock timers

Select **Timers** to review each interval in milliseconds and its command. Imported timers
run once you save, unless they are off in the file. Check first: a short interval can send
many commands very quickly.

M\*st accepts repeating and one-shot intervals from 1 ms to just under 24 hours, with up
to three decimal places in the seconds field. Timer commands must be literal. The capture
option is only for triggers and aliases.

For timers with [MUSHclient
offsets](https://www.gammon.com.au/mushclient/functions/SetTimerOption.html) the preview
shows the first delay and the repeat interval. For a one-shot it subtracts the offset and
imports the remaining delay as **Once after**. One-shots stay in the editor after firing.

For [fixed-time
timers](https://www.gammon.com.au/mushclient/functions/GetTimerOption.html) the preview
shows **Daily at** or **Once at** in local time. Midnight is valid. Check that the local
time is right before enabling the timer.

The preview skips offsets outside the interval, zero intervals, clock times with nonzero
offsets, timers that run while disconnected, and unsupported script actions.

### Repeat game command

The importer recognizes the numbered alias that wraps a command in [MUSHclient’s
EvaluateSpeedwalk](https://www.gammon.com.au/mushclient/functions/EvaluateSpeedwalk.html)
and calls Execute. It creates a **Repeat game command** alias. After you enable and save
it, type `#3 north` to send `north` three times.

You can repeat one plain command 1 to 99 times. Each send goes directly to the game with
no pause, so check your game's rate limits before using a large count.

It rejects empty commands, common login verbs, control characters, semicolons, parentheses
and slashes. It doesn't expand other aliases, reverse paths or interpret scripts. Check
whether your profile uses custom command separators.
