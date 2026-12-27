# Session clipboard and links

In a connected graphical console or replay, select **Log → Share** to review a link or exchange plain text with Lua. A dot marks unreviewed text from a script or a pending web link. Scripts cannot open the dialog, read your system clipboard or change it automatically.

## Copy from Lua

```lua
setClipboardText("meet at the north gate")
assert(getClipboardText() == "meet at the north gate")
```

**Copy to clipboard** copies the displayed text. If the system denies clipboard access, use your normal Copy shortcut on the selected text. The text can be seen by other authenticated consoles for the same session.

## Paste into Lua

Paste into **Share**, then choose **Share with scripts**. Any script in the session can now call `getClipboardText()` to read it. The console does not include this pasted text in its state updates, but scripts can send or display it. Never share secrets. To remove the current text, choose **Clear session clipboard** or call `setClipboardText("")`.

The session starts empty. Both directions accept up to 8,192 UTF-8 bytes without NUL. Invalid text returns a Lua warning and leaves the old value intact. Disconnect clears the session clipboard. In a terminal these functions exchange text only within the session.

## Review a web link

```lua
local queued = openUrl("https://example.org/help")
-- openWebPage is an alias
```

A true result means the link is ready for review. Only the latest request is kept. The terminal returns false, as do invalid destinations. Use absolute HTTP or HTTPS addresses without credentials, whitespace, control characters or backslashes. Both input and normalized URLs must fit in 4,096 bytes.

Check the destination and full address before using **Copy link** or **Open in new tab**. Use **Dismiss link** to remove it. A Discord invite set by `setDiscordGameUrl` has separate controls. In the desktop shell, copy addresses to a browser manually. A browser may also block a new tab.

Sharing is disabled during hidden input. If a script replaces its text while you are reviewing it, the dialog closes and discards any unsent draft. Reopen **Share** to review the new content.
