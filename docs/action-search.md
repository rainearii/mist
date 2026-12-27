# Find actions in M\*st

In the connected window, press **Ctrl+K** or choose **Toolbox → Find an action**.
Type a few words such as “3D preview” or “text size”. Use the arrow keys
to move through matches and Enter to choose one. Menu actions use their
usual controls and confirmations. Selecting a preference opens its page and
focuses the field so you can check the setting before changing it.

Before you type, your pins come first, then the actions you used most recently.
**Disconnect** comes last and is never selected for you unless your search
matches it.

Start the search with one of these characters to narrow the results.

| Search | What it shows |
|---|---|
| `?mapper` | Help topics on the mapper, including how to inspect room data |
| `@mapper` | Mapper preferences |
| `>triggers` | Menu commands for triggers |
| `*` | Pinned results. Add words to search within your pins. |
| `#` | Assigned shortcuts in number order. Choose **Shortcuts** for the same list. Click an entry to manage it without running it. Choose **Remove shortcut** to free its key. |
| `=12*4` | A local calculation. Press Escape to clear it. |

Help topics are also available under **Help → Getting started → More help topics**.

Press **Ctrl+K** again or choose **Pin** to keep the selected action near the
top for this session. Escape clears a query. Escape with an empty query
closes the palette. A profile key binding takes priority in the command
line. Turning off menu shortcuts in Preferences leaves the menu entry
available. Search closes and discards its text during password entry.

To assign a shortcut, select a result and choose **Shortcut…** at the bottom.
Choose **Ctrl+Shift+1** through **Ctrl+Shift+9** and use the number row from
the command line. Choose **Shortcuts** to review assignments. Choose
**Remove shortcut** on the assigned result to free up its number. These
shortcuts follow the menu shortcuts preference
and leave existing profile bindings in control. They do nothing while a
dialog is open or the game requests a password.

Pins and shortcuts start as session changes. **Save to profile** keeps them
for future connections. **Restore saved** undoes changes since the most recent
save. To remove a saved shortcut, remove it in the palette and save again.
The profile file `action-palette.json` contains built-in action IDs, number
keys and a revision. It omits search terms, calculation results and recent
actions.

The terminal keeps its existing Ctrl+K editing behavior.

## Switching profiles on the desktop

Use the return button on the tab bar or press **Ctrl+Shift+Space** with the bar focused to switch back to the last profile you used in that window. Press it again to switch between the two. Closing or detaching a tab removes it from that window’s history.
