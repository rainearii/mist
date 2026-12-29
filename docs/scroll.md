# Console scrollback and timestamps

Scripts can choose the last row to display in the graphical main console,
a mini console or a user window. New lines still enter the buffer and run
triggers. A pinned view stays at the requested zero-based line number.

```lua
enableTimeStamps()
scrollUp(20)
echo("New text still arrives while you read.\n")
tempTimer(5, function() scrollTo() end)
```

- `scrollTo(12)` pins the main view through line 12. `scrollTo("chat", 12)`
  does the same for the console named chat. Call `scrollTo()` or
  `scrollTo("chat")` without a line number to resume live output.
- `scrollUp` and `scrollDown` move one line by default. Pass an optional
  window name before the count. Movement stops at the buffer boundaries.
- `getScroll()` returns the script's row or the current last line number
  when following new text. Scrolling does not move the editing cursor.
- `enableTimeStamps`, `disableTimeStamps` and `timeStampsEnabled` accept
  the same optional window name. Enabling twice or disabling twice returns
  nil and a message. Timestamps show local time with milliseconds, as
  `getTimestamp` does. Wrapped continuations show dashes. Timestamps are display
  prefixes and leave the original text, trigger matches and links intact.
- `enableScrollBar` and `disableScrollBar` control scrollbar visibility.
  `getScrollBarVisible` returns the requested setting. The browser controls
  the appearance. Wheel scrolling still works when a bar is hidden.
  `disableScrolling("chat")` resumes live output and prevents further
  script scrolling until re-enabled.

The graphical console uses one viewport per console. Its snapshot contains
up to 200 rows in the main console and 64 in each smaller console, with
additional limits on text and styling. Pinning can reach older rows in the
underlying buffer. If the buffer trims old text, the same index may later
refer to another line. Mouse scrolling within a snapshot stays local to each
browser and does not change `getScroll()`. **Latest output** returns the main
view to live output. The terminal continues to print incoming lines.

## Read earlier pages

Scroll up with the wheel or your finger, or press **Shift+Page Up** in the
command line or log. At the top of the loaded rows, older ones load and you
keep your place. Scrolling down or pressing **Shift+Page Down** works the
same way, and following resumes at the end.

**↑** in the console toolbar jumps to the first row still kept, and **↓**
to the newest one. Button tooltips show row numbers. A script shortcut on
the command line takes precedence. These controls also work in replays and
disappear during hidden input.

While you read above the end, a pane at the bottom keeps the newest output
in view and up to date. Its links work, the wheel scrolls the text above it
and the size reported to the game stays the same. Turn it off per profile
with **Options → Preferences → Main display → Scrollback → Split the screen
when scrolling up**. Consoles shorter than 12 lines and Find go without it.

Loading older rows pins the main console for every view of this session,
just like Lua `scrollTo`. The game and triggers keep running. Click **↓**
or **Latest output** to follow incoming text again. A page can contain fewer
than 200 rows for long or heavily styled lines. A single line larger than
the view limit shows its tail.

## Find text in the main console

Choose **Find** above the log or press Ctrl+F (Command+F on macOS)
from the command line or log. A game binding for that shortcut takes
precedence in the command line. Enter a phrase to find literal text
without matching case. A match can span a colour change or link within
one row. The search starts at the newest match. Use **Enter** and
**Shift+Enter** to move forward and backward, wrapping at either end.

Use **Aa** for case-sensitive matches and **Word** to match whole words.
Letters, combining marks, digits and underscores count as word characters.
For example, searching for `map` with **Word** skips `minimap` and `map_id`.

Choose **`.*`** for [simple regular expressions](highlights.md#simple-regex).
Try `(HP|SP) [0-9]{3}` to find three-digit vitals. Turn on **Word** too
to skip partial matches on longer numbers. The search shows **Unsupported
pattern** for incomplete or unsupported expressions and disables navigation
until you fix the pattern or turn off regex. These options also work on
earlier pages. Closing Find resets **Word** and simple regex.

The search stays local to this view and covers the newest 1,000 matches
in the current snapshot, up to 200 displayed rows. The view holds still
while new output and triggers continue in the background. Press **Escape**
in the search bar or click **×** to return to live output or your previous
scroll position. Hidden input clears and disables search.

Choose **Earlier** or press Ctrl+Enter (Command+Enter on macOS) to search
back through retained output in a live session or replay. The search stops
at the first earlier page with a match. Use **Earlier** again to continue,
**Stop** to cancel a scan or **Return** to restore the original page.
Counts apply to the page on screen. The search phrase stays in this view.

Earlier results show plain text without clickable links or commands.
This preview leaves other views and Lua's scroll position alone. A page
holds up to 200 rows or 65,536 UTF-16 units. An oversized row shows its
tail. Incoming output can displace older rows when the buffer fills.

## Bookmark lines in output review

Open **Log → Review output**. You can also set **Output review shortcut**
under **Options → Preferences → Accessibility**. Choose F7 or Ctrl+F7 to open
the reader from the command line. The shortcut defaults to Off. Profile key
bindings take priority, and password prompts disable the shortcut.
Use Up and Down to read lines. Escape returns to your command draft.
Home and End jump to the first and latest loaded lines. Choose **Go to line**
or press **Ctrl+G**, enter a line number in the displayed range and press
Enter. Escape cancels. The range follows the loaded page as output arrives.
An unavailable number leaves your position unchanged.

Press **Ctrl+B** with a review
button focused or click **Bookmark** to mark or unmark the current line.
Use **F2** for the next bookmark or **Shift+F2** for the previous one.
Both directions wrap. The reader announces marked lines and wrapped jumps.
Choose **Jump to bookmark** to see the marked lines in reading order.
Each entry shows a line number and a short text preview. Selecting one
reads the full line and moves focus to **Bookmark** so you can unmark it
or continue with the arrow keys. Choose **Clear bookmarks** to start over.

**Copy bookmarks** puts the full marked lines on the system clipboard in
reading order, preserving spaces and blank lines without adding line numbers
or colours. Check for private messages first. Clearing bookmarks leaves the
clipboard and any clipboard history unchanged.

Up to 32 bookmarks stay in this view when you close and reopen review.
A bookmark expires if its row leaves the loaded page or the text at that
position changes. Hidden input, disconnecting, changing profiles and
reloading the view clear the list. Bookmarks stay in memory only.
