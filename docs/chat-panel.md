# Chat panel

Many games send chat a second time, separately from the text on the screen (over GMCP).
M\*st shows it in a window of its own, which opens with the first line of chat. The lines
also stay in the console.

- **Tabs** appear when there is more than one kind of chat: **Channels**, **Tells** and **Say**.
  A dot marks a tab with new lines.
- Drag the title or use the menu in it to put the panel at another edge, let it float or move it
  to its own window. M\*st remembers the place for each game.
- If you close it, it stays closed. **Window → Dockable script windows** opens it again.
- **Preferences → Appearance → Chat panel** sets its colors and turns it off. Until you choose
  colors it uses those of the console, dark or light.

If no panel opens, the game probably does not send its chat separately. A script can still
[add lines](#for-scripts) from a trigger.

The panel keeps the last 240 lines while the game is open. It does not save them. In the terminal version of
M\*st there is no chat panel.

## Which games work

There is no standard for chat, so M\*st goes by the meaning of the names, in upper or lower case.
It reads packages such as `Comm.Channel.Text`, `Comm.Channel`, `comm.tell`, `Chat.Message`,
`Room.Speech` and `communication`, and fields such as `text`, `msg`, `message`, `channel`, `chan`,
`talker`, `player` and `sender`.

M\*st asks the game for chat with
`Core.Supports.Add ["Comm 1","Comm.Channel 1","comm.channel 1"]`. A game that sends one line in two
packages shows it once.

M\*st puts the channel and name before the words, unless the line already starts with the name of who
talks. So if the game says who talks, nobody can write a line that looks like someone else's.

Some games send the whole line as `text` and only the words as `msg`. M\*st then shows `text` as it is, if the talker's
name is in the part before the words.

## For scripts

The panel closes itself while a script or package handles one of the game's chat events, such as
`gmcp.Comm.Channel.Text`, and comes back when the handler is gone. Chat then belongs to the script
alone. The player can choose **Always** in Preferences to keep both. After **Emergency stop** the panel shows chat
until automation runs again.

A script that finds chat with triggers cannot be noticed that way. It can turn the panel off, which
also wins over **Always**:

```lua
if mistChatAdd then setConfig("mistChatPanel", false) end
```

### Change or hide lines

`mistChatMessage` is raised before a line is shown. Change `text` or `tab` in its table, or set `hide`.

```lua
registerAnonymousEventHandler("mistChatMessage", function(_, line)
  if line.channel == "auction" then line.hide = true end
  if line.channel == "guild" then line.tab = "Guild" end
end)
```

The table also has `package`, `channel`, `talker`, `recipient` and `message` (the text as the game sent it).
`text` is the finished line and may contain ANSI colors.

### Add lines

`mistChatAdd` takes a text, or a table with `text` and, if you like, `channel`, `talker`,
`recipient` and `tab`. It returns `true`, or `false` and the reason.

```lua
tempRegexTrigger("^\\[(\\w+)\\] (\\w+): (.+)$", function()
  if mistChatAdd then
    mistChatAdd({channel = matches[2], talker = matches[3], text = matches[4]})
  end
end)
```

There can be 12 tabs. Lines for more go to **Channels**. The window is called `mist-chat`, so a script can style it,
dock it or give it another title. `echo` and `clearWindow` do not change its lines.
