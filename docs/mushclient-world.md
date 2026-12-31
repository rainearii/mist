# Bring a MUSHclient connection into M*st

On Android, use **Import from MUSHclient** under **My games**. On the desktop:

1. In the connection window, open **More → MUSHclient world…** and choose the `.MCL` world file, up to 2 MiB. In MUSHclient, **File → Save World Details** writes it.
2. Check the new profile name, server address and port. M*st suggests a numbered name if a saved profile already uses the world name.
3. Choose the transport yourself. Check the game's TLS port before using TLS. Telnet sends passwords in plain text. M*st preserves the port from the file until you edit it.
4. Select **Save new profile**. This creates a new connection and leaves it disconnected. Cancel discards the preview. If the name belongs to existing profile data, choose a different name.

Only the world name, server address and port are taken from the file. The file stays local. M*st leaves out login details, proxies, scripts, plugins, logs and other settings. Configure any server encoding or SSH details separately. To migrate rules, import the file separately in the [automation editor](automation-editor.md).

## Send to Variable

M*st recognizes the [MUSHclient Send to Variable destination](https://www.gammon.com.au/mushclient/functions/GetTriggerInfo.html)
on triggers, aliases and timers. Review the destination in **Import XML**,
select the entry and add it to the draft. It works once you save.
For example, an alias matching `record *` can store `%1` in
`MistVars["target"]` after you enable **Convert %1–%9** and save the
imported rule. Use the exact spelling of the XML variable name in Lua.

The assignment updates the current Lua session. Restarting the profile
discards runtime changes. The saved rule includes literal values in plain
text, even though preview hides them. Check the original for secrets.
M*st skips sensitive-looking names, dynamic variable names, variable
expansion and mixed templates. Use a single-line literal or one numbered
capture of at most 256 bytes without control characters. Timers support
literals only. Separators in the assigned text never trigger game commands.

## Hide lines or omit transcript entries

Import a trigger with **Import XML** in **Triggers**. The preview shows
**Hide line in console** for `omit_from_output="y"` and **Omit line from
transcript** for `omit_from_log="y"`. Each flag accepts `y` or `n` and
defaults to `n`. A rule can use either or both without a command.

These triggers work once you save, unless they are off in the file.
**Highlights** skips rules that request suppression and explains why.
A trigger with an unsupported command and suppression is skipped as a
whole. Suppression is a display or transcript preference. It does not
redact replays or text that appeared before a line was complete.
