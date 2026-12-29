# Find actions in M\*st

In the connected window, press **Ctrl+K** or choose **Toolbox → Find an action**. Type a
few words such as “3D preview” or “text size”. Use the arrow keys to move through matches
and Enter to choose one. Menu actions still ask for their usual confirmation. Selecting a
preference opens its page at that field and changes nothing yet.

Before you type, your pins come first, then the actions you used most recently.
**Disconnect** comes last and is never selected for you unless your search matches it.

Start the search with one of these characters to narrow the results.

| Search | What it shows |
|---|---|
| `?mapper` | Help topics on the mapper, including how to inspect room data |
| `@mapper` | Mapper preferences |
| `>triggers` | Menu commands for triggers |
| `*` | Pinned results. Add words to search within your pins. |
| `#` | Assigned shortcuts in number order. Choose **Shortcuts** for the same list. Click an entry to manage it without running it. Choose **Remove shortcut** to free its key. |
| `=12*4` | A local calculation. Press Escape to clear it. |

Help topics are also under **Help → Getting started → More help topics**.

Escape clears a search, and closes the palette when the search is empty. During password
entry, the palette closes and discards its text. If your profile has its own binding for
Ctrl+K, that one wins in the command line. Turning off menu shortcuts in Preferences
leaves the menu entry available. The terminal keeps its existing Ctrl+K editing behavior.

### Pins and shortcuts

Press **Ctrl+K** again or choose **Pin** to keep the selected action near the top for this
session.

To assign a shortcut, select a result, choose **Shortcut…** at the bottom and pick
**Ctrl+Shift+1** through **Ctrl+Shift+9**. Use the number row from the command line.
**Shortcuts** lists what you assigned. **Remove shortcut** on the assigned result frees
its number.

These shortcuts follow the menu shortcuts preference, and your profile's own bindings win
over them. They do nothing while a dialog is open or the game requests a password.

Pins and shortcuts last for the session unless you choose **Save to profile**. **Restore
saved** undoes changes since the most recent save. To remove a saved shortcut, remove it
in the palette and save again. The profile file `action-palette.json` contains built-in
action IDs, number keys and a revision, but no search terms, calculation results or recent
actions.

## Switching profiles on the desktop

The return button on the tab bar, or **Ctrl+Shift+Space** with the bar focused, switches
back to the last profile you used in that window. Press it again to switch between the
two. Closing or detaching a tab removes it from that window’s history.
