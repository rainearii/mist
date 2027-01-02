# Files

The Files window edits texts that are not yours alone: files of a game that lets you, and texts that a script
opens. They are never mixed with your [notes](notepad.md). Nothing is sent or stored until you press **Save**
or Ctrl+S.

**Toolbox → Files** is there when the game offers its files, or when a text is open.

## Files of a game

- The list on the left shows a folder of the game. Click a file to open it in a tab.
- The field above the list takes a folder or a file, and a line too: type `/hall/door.lua:12` and press Enter.
  If the file does not exist and the game lets you make it, M\*st asks first. The file is made when you save it.
- File names in the text of the game are links, such as `door.lua` or `/hall/door.lua:12`. Click one to open
  it at that line. Some games also mark files whose name looks like any other word. If the game
  does not open it, the reason shows by the list.
- The game says whether a save worked. If not, the reason shows below the text, which stays unsaved. If it names a line, the line is marked, and a button
  leads there.
- If somebody else has changed the file, M\*st asks before it saves yours over it.
- Some games add buttons beside **Save**, for example to load the file. They use the file as it is on the game,
  so save first.

Without encryption M\*st warns you once for each game, before the first save.

If the connection ends, your changes stay in their tabs. Open the file again on the next connection to save
them. If the file has changed in the meantime, it opens in a tab beside yours. Your changes survive a reload of the page,
but not the end of M\*st. M\*st asks before you close a window or a game tab with unsaved changes.
A text of 10,000 lines takes a few seconds to open. A game can open texts of up to 20,000 lines.

In a narrow window the button with the folder switches between the list and the file.

## Keys

| Key | What it does |
| --- | --- |
| Ctrl+S | Save |
| Ctrl+F, then Enter, Shift+Enter or F3 | Find in this file |
| Ctrl+G | Go to a line. A click on the line number at the bottom does the same |
| Ctrl+W, or Delete on a tab | Close the tab. The middle mouse button does it too |
| Backspace in the list | The folder above |
| Escape | Close Find, or the window |

In a browser, Ctrl+W may close the browser's own tab instead.

Files that end in `.lua` get the colors, name suggestions, indentation and line shortcuts of the
[Lua editor](automation-editor.md#lua-completion). C, LPC, JavaScript and similar files get colors and
indentation. The size of the letters and the line numbers follow **Preferences → Editor**.

People who run a game find the messages in [Edit files on a game](game-editing.md).

## For scripts

A script can open a text in a tab of its own. M\*st does not store it. When the
player presses **Save** or Ctrl+S, your function gets the new text.

```lua
local ok, why = mistOpenText("greeting.txt", "Hello!", function(text)
  local file, problem = io.open(getMudletHomeDir() .. "/greeting.txt", "w")
  if not file then return false, problem end
  file:write(text)
  file:close()
end)
if not ok then echo(why .. "\n") end
```

- `mistOpenText(title, text, save)` returns `true`, or `false` and the reason. Titles have 1 to 60
  characters, texts up to 1 MiB, and 20 can be open at once.
- The same title from the same package replaces its text. If the player has unsaved changes,
  those stay on the screen, and a message says so. Saving then asks first, because your text is newer.
- A title that ends in `.lua` gives the tab the colors, name suggestions, indentation and line
  shortcuts of the [Lua editor](automation-editor.md#lua-completion), with the settings under
  **Preferences → Editor**. Long lines don't wrap here.
- Return `false` and a reason from `save` if the text was not saved. The tab stays marked as
  unsaved, and the reason shows below the text. An error counts as not saved too.
- If you only know later, for example after the game answers, return `false, "Sending…"` and then
  call `mistTextSaved(title, true)`, or `mistTextSaved(title, false, "Line 3: missing ;")`. The `false` also
  works after you have said yes: the tab is then unsaved again.

The text takes the keyboard only if the player is not typing a command. Mudlet does
not have these functions: check `if mistOpenText then` in a package for both.
