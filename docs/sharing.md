# Session clipboard and links

In a connected graphical console or replay, open **Log → Share** to review a link or
exchange plain text with Lua. A dot marks unreviewed text from a script or a pending web
link. Scripts cannot open the dialog, read your system clipboard or change it
automatically.

## Copy from Lua

```lua
setClipboardText("meet at the north gate")
assert(getClipboardText() == "meet at the north gate")
```

**Copy to clipboard** copies the displayed text. If the system denies access, select the
text and use your normal Copy shortcut. Other authenticated consoles for the same session
can see the text.

## Paste into Lua

Paste into **Share**, then choose **Share with scripts**. Any script in the session can
now read the text with `getClipboardText()`, and send or display it. The console leaves it
out of its state updates. Never share secrets. To remove the text, choose **Clear session
clipboard** or call `setClipboardText("")`.

The session clipboard starts empty and is cleared on disconnect. Both directions accept up
to 8,192 UTF-8 bytes without NUL. Invalid text returns a Lua warning and leaves the old
value intact. In a terminal these functions exchange text only within the session.

## Review a web link

```lua
local queued = openUrl("https://example.org/help")
-- openWebPage is an alias
```

True means the link is ready for review. Only the latest request is kept. The terminal and
invalid destinations return false. Use absolute HTTP or HTTPS addresses without
credentials, whitespace, control characters or backslashes. Both input and normalized URLs
must fit in 4,096 bytes.

Check the destination and full address before using **Copy link** or **Open in new tab**.
**Dismiss link** removes it. In the desktop shell, copy addresses to a browser yourself. A
browser may also block a new tab. A Discord invite set by `setDiscordGameUrl` has separate
controls.

Sharing is disabled during hidden input. If a script replaces its text while you review
it, the dialog closes and discards any unsent draft. Reopen **Share** to see the new text.
