# Console scrollback and timestamps

Scripts can choose the last row to display in the graphical main console, a mini console
or a user window. New lines still enter the buffer and run triggers. A pinned view stays
at the requested zero-based line number.

```lua
enableTimeStamps()
scrollUp(20)
echo("New text still arrives while you read.\n")
tempTimer(5, function() scrollTo() end)
```

- `scrollTo(12)` pins the main view through line 12. `scrollTo("chat", 12)` does the same
  for the console named chat. Call `scrollTo()` or `scrollTo("chat")` without a line
  number to resume live output.
- `scrollUp` and `scrollDown` move one line by default. Pass an optional window name
  before the count. Movement stops at the buffer boundaries.
- `getScroll()` returns the script's row or the current last line number when following
  new text. Scrolling does not move the editing cursor.
- `enableTimeStamps`, `disableTimeStamps` and `timeStampsEnabled` accept the same optional
  window name. Enabling twice or disabling twice returns nil and a message. Timestamps
  show local time with milliseconds, as `getTimestamp` does. Wrapped continuations show
  dashes. Timestamps are display prefixes and leave the original text, trigger matches and
  links intact.
- `enableScrollBar` and `disableScrollBar` control scrollbar visibility.
  `getScrollBarVisible` returns the requested setting. The browser controls the
  appearance. Wheel scrolling still works when a bar is hidden. `disableScrolling("chat")`
  resumes live output and prevents further script scrolling until re-enabled.

The graphical console uses one viewport per console. Its snapshot contains up to 200 rows
in the main console and 64 in each smaller console, with additional limits on text and
styling. Pinning can reach older rows in the underlying buffer. If the buffer trims old
text, the same index may later refer to another line. Mouse scrolling within a snapshot
stays local to each browser and does not change `getScroll()`. **Latest output** returns
the main view to live output. The terminal continues to print incoming lines.

## Read earlier pages

Scroll up with the wheel or your finger, or press **Shift+Page Up** in the command line or
log. At the top, older rows load and you keep your place. Scrolling down or **Shift+Page
Down** works the same way, and at the end the console follows new text again.

**↑** in the console toolbar jumps to the first row still kept, and **↓** to the newest
one. Their tooltips show row numbers. If a script uses the same shortcut on the command
line, the script's wins. These controls also work in replays and disappear during hidden
input.

While you read above the end, a pane at the bottom shows the newest output. Its links
work, the wheel scrolls the text above it and the size reported to the game stays the
same. Turn it off per profile with **Options → Preferences → Main display → Scrollback →
Split the screen when scrolling up**. Consoles shorter than 12 lines and Find go without
it.

Loading older rows holds the main console in place in every view of this session, like Lua
`scrollTo`. The game and triggers keep running. Click **↓** or **Latest output** to follow
new text again. A page can have fewer than 200 rows when lines are long or heavily styled.
A single line larger than the view limit shows its tail.

## Find text in the main console

Choose **Find** in the menu bar or press Ctrl+F (Command+F on macOS) from the command line
or log. **Window → Find in console** does the same. In the command line, a game binding for that shortcut wins. Enter a phrase to find
it literally, in upper or lower case. A match can span a colour change or link within one
row. The search starts at the newest match. **Enter** and **Shift+Enter** move forward and
backward, and wrap at either end.

- **Aa** makes upper and lower case matter.
- **Word** matches whole words. Letters, combining marks, digits and underscores count as
  word characters, so `map` skips `minimap` and `map_id`.
- **`.*`** turns on [simple regular expressions](highlights.md#simple-regex).
  `(HP|SP) [0-9]{3}` finds three-digit vitals. Turn on **Word** too to skip partial
  matches on longer numbers. If it shows **Unsupported pattern**, the expression is
  incomplete or unsupported. Fix it or turn off regex to move between matches.

These options also work on earlier pages. Closing Find resets **Word** and simple regex.

The search covers the newest 1,000 matches in the current snapshot, up to 200 displayed
rows, in this view only. The text holds still while output and triggers continue in the
background. Press **Escape** in the search bar or click **×** to return to live output or
your previous scroll position. Hidden input clears and disables search.

### Search older text

Choose **Earlier** or press Ctrl+Enter (Command+Enter on macOS) to search back through the
text still kept, in a live session or replay. The search stops at the first earlier page
with a match. Use **Earlier** again to continue, **Stop** to cancel or **Return** to go
back to the original page. Counts apply to the page on screen. The search phrase stays in
this view.

Earlier results are plain text without clickable links or commands. Other views and Lua's
scroll position don't move. A page holds up to 200 rows or 65,536 UTF-16 units. An
oversized row shows its tail. When the buffer fills, new output can push out older rows.

## Jump to the newest line

Click the middle mouse button on the main console, a mini console or any other panel that
scrolls to go to its end. To use Ctrl, Shift or Alt with it, or to turn it off, change
**Scroll to the newest line** under **Options → Preferences → Shortcuts**. Maps, text fields and
script labels that use the middle button keep it.

## Bookmark lines in output review

Open **Log → Review output**. To open it with a key from the command line, set **Output
review shortcut** under **Options → Preferences → Accessibility** to F7 or Ctrl+F7. It is
Off by default. Profile key bindings take priority, and password prompts disable the
shortcut. [Screen reader mode](screen-reader.md) sets it to F7, and the key then opens the last 1,000
lines as a text field instead.

Each button shows its key, and the line has the colors it has in the console. A small window
shows only the buttons for lines. **More** shows the others, and their keys always work.

Use Up and Down to read lines, and Home and End for the first and latest loaded lines. For
a certain line, choose **Go to line** or press **Ctrl+G**, enter a number in the displayed
range and press Enter. Escape cancels. The range follows the loaded page as output
arrives. A number outside it leaves you where you are. Escape in the reader returns to
your command draft.

### Bookmarks

Press **Ctrl+B** with a review button focused or click **Add** or **Remove** in the
**Bookmarks** row to mark or unmark the current line. **F2** goes to the next bookmark and **Shift+F2** to the previous one. Both
wrap around. The reader announces marked lines and when it wraps.

**Jump to bookmark** lists the marked lines in reading order, each with its line number
and a short text preview. Selecting one reads the full line and moves focus to
**Remove**, so you can unmark it or continue with the arrow keys. **Clear**
removes all.

**Copy bookmarks** puts the full marked lines on the system clipboard in reading order.
Spaces and blank lines are kept, and line numbers and colours aren't added. Check for
private messages first. Clearing bookmarks doesn't change the clipboard or any clipboard
history.

Up to 32 bookmarks stay in this view when you close and reopen review, in memory only. A
bookmark expires if its row leaves the loaded page or the text at that position changes.
Hidden input, disconnecting, changing profiles and reloading the view clear the list.
