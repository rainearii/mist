# Look at and change your scripts' variables

Open **Toolbox → Variables** while connected, or press **Ctrl+K** and search
for Variables. The window lists the global Lua variables your scripts hold
right now, with their type and value.

- Click the arrow beside a table to see its entries. Long tables show 200
  at a time.
- Type in the search box to find a name, also inside tables.
- Lua's own names and M\*st's are left out. **Show built-in** lists
  them too. They can only be looked at, because changing them would break
  M\*st's functions.
- The list is a snapshot. Choose **Refresh** to read it again.

With the keyboard, use the arrow keys to move through the list, Right and Left
to open and close a table, Enter to edit and Delete to delete.

## Change something

Select a variable to edit its name, type or value, then choose **Apply**.
What you type is stored as it is. It never runs as Lua.

- Text `1` and number `1` are different table keys. In the list, a text key
  inside a table has quotes. **Kind of name** chooses between them.
- Turning a table into text, or the reverse, drops the old contents.
- Functions and similar objects can only be looked at. So can text that is
  longer than 256 KiB or that the text box cannot hold unchanged. You can still
  delete such text.
- If a script changed the value after you opened it, M\*st does not
  overwrite it. It shows you the new value instead. For a table, this check
  notices a different table or another number of entries.

**Add variable** makes a new one, **Add entry** adds to the selected table, and
**Delete** asks first.

## Keep a variable

Tick **Save this variable** and M\*st puts it back the next time you open
this game. It writes ticked variables when you edit them here, every 30 seconds
while you play, and when you disconnect, reset or close the game. After a crash you can
lose the last half minute.

Saved variables are back before your scripts start. A script that sets the same name at
the start replaces the saved value. Write this in the script to keep it:

```lua
hunter = hunter or {}
```

The values go into `SavedVariables.lua`, the file that
[`remember` and `saveVars`](scripts.md#profile-events-and-saved-variables) use.
You can use both. A variable selected with `remember` is also marked *saved*, but your
scripts still decide when it is saved and loaded. Select it to see which of the two it is. If the file contains anything
other than saved values, this window leaves it alone and tells you.
If the file could not be read when the game opened, M\*st keeps it as
`SavedVariables.unread-DATE.lua` before it saves new values.

Functions are not saved. The file holds up to 100,000 entries and 8 MiB. If there
is more, M\*st keeps the last save and tells you. The file is plain text, so do
not keep passwords in it.

**Hide this variable** leaves a variable out of the list. **Show hidden**
brings it back. Hiding changes nothing for your scripts. The names you saved and hid are kept in
`variables.json` in the game's profile folder.

## Limits

One list shows at most 10,000 entries and 32 levels. A search looks at 20,000 entries.
The window says so when it left something out.

A password prompt closes the window and clears it. It stays closed while the game hides
your input, and during playback.
