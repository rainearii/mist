# Multiple commands

Press **Shift+Enter** in the main command field to insert a line break at
the cursor and open the multiline editor. You can also click **Multiline**
or paste several lines in the command field to review them before sending.
**Cancel** or **Escape** restores your original draft.

Use **Enter** for a new line. **Ctrl+Enter** (or **Command+Enter**) and
**Send all** send each nonblank line in order, including leading and
trailing spaces. Each line runs through normal command handling, including
aliases and command history. The editor accepts up to 100 nonblank lines
and 8,192 UTF-8 bytes in total.

Use this only for commands that can run back to back. The client does
not wait for game replies or prompts. **Stop** cancels outstanding lines
that haven't yet been submitted. After a delivery failure, check game
output before retrying any commands.

Never include passwords. Switching to hidden input, going offline or
changing profiles closes the editor and clears its contents.
