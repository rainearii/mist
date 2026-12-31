# Notepad

**Toolbox → Notepad** (Alt+N) keeps notes for one saved game. It stays open while you play.
Nothing you type there is sent to the game.

- **+** adds a note. Type its name, press Enter, and write.
- Notes save by themselves a few seconds after you stop typing, and when you leave or close them.
- Right-click a tab, or press the menu key on it, to rename, move or delete the note. You can
  also double-click a tab to rename it, and drag tabs to sort them.
- **Bring back** returns a deleted note. It works until you close the game.
- **Find** (Ctrl+F) searches the open note. Enter goes to the next match, Shift+Enter to the
  one before.
- Escape closes the notepad and takes you back to the command line.

A game can have 100 notes of up to 1 MiB each.

## Formatted notes

M\*st formats a note while you write it. The Markdown signs, such as `**`, show only in the part
where your cursor is. **Formatting** above the note lists them.
In a narrow window this button is called **Aa**, and **Find** is a magnifying glass.

| You type | You see |
| --- | --- |
| `# Title`, `## Part` | Headings |
| `- milk` or `1. milk` | A list |
| `- [ ] milk` | A box you can tick. The note changes with it |
| `**bold**`, `*italic*` | Bold, italic |
| `` `code` ``, or lines between ` ``` ` | Code |
| `[the map](https://example.com)`, or only the address | A link that opens in your browser |
| `---` | A line across the note |

A table has a line of dashes under its first row. Colons there set the side: `:---:` is centered,
`---:` is on the right.

```
| Shop  | Price |
| ----- | ----: |
| Herbs |    12 |
```

- Click a link to open it, or a box to tick it. Ctrl+Enter does the same at the cursor.
- To change the words of a link, move the cursor into it with the arrow keys.
- Copying takes the signs along, and pasting takes only words.
- Notes of more than 4,000 lines or 100,000 characters are shown as plain text.

## Files

**Save as a file** in the menu of a tab writes a copy. **New note from a file** reads a text
or Markdown file into a new note.

The notes are ordinary files in the profile folder: `notes.txt` for the first one, and the folder
`notes` for the others. `notes/list.json` holds their names and order. Close the game before
you change them in another program. A `.md` file that you put in the folder becomes a
note the next time you open the game.

The browser version keeps notes in your browser, like the rest of the saved game.

## For scripts

A script can open a text in a tab of its own, with line numbers. M\*st does not store it. When the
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
  those stay on the screen, and a message says so.
- Return `false` and a reason from `save` if the text was not saved. The tab stays marked as
  unsaved, and the reason shows above it. An error counts as not saved too.
- If you only know later, for example after the game answers, return `false, "Sending…"` and then
  call `mistTextSaved(title, true)`, or `mistTextSaved(title, false, "Line 3: missing ;")`.

The text takes the keyboard only if the player is not typing a command or a note. Mudlet does
not have these functions: check `if mistOpenText then` in a package for both.
