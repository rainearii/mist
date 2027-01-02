# Edit files on a game

A game can open a text in M\*st for the player to edit: a room description, a script, a letter. It
opens in a tab of the [Files window](files.md). When the player presses **Save**, the text goes back to
the game, which stores it or says what is wrong. A game can also let players look through its folders. This page is for people who run a game.

It works over [GMCP](telnet.md) with the package `Client.Edit`. Nothing in it belongs to one game or
one server language. To see it work, start the example game and connect to `localhost`, port 4000:

    node tools/edit-game.mjs

## Messages

M\*st announces the package after the connection begins. Send these messages only to a client that does:

    Core.Supports.Set ["Char 1", "Client.Edit 1"]

| From | Message | Fields |
|---|---|---|
| Game | `Client.Edit.Open` | `id`, `title`, `text`, and if you like `version`, `readonly`, `max`, `message`, `line`, `new`, `actions` |
| Client | `Client.Edit.Save` | `id`, `version`, `text`, and `overwrite` if the player chose that |
| Game | `Client.Edit.Saved` | `id`, the new `version`, and if you like `message` |
| Game | `Client.Edit.Error` | `id`, or `path` in answer to a `Get`; `message`; and if you like `line`, `column`, `conflict`, `missing` |
| Game | `Client.Edit.Offer` | `folder`: see [Folders and links](#folders-and-links) |
| Client | `Client.Edit.Get` | `path`, and if the player chose it `line` or `create` |
| Game | `Client.Edit.Folder` | `path`, `entries` |
| Client | `Client.Edit.Do` | `id`, `action`: see [Buttons of your own](#buttons-of-your-own) |
| Game | `Client.Edit.Done` | `id`, and if you like `message`, `line`, `column` |
| Both | `Client.Edit.Close` | `id`. The client adds a `reason` if it could not open the text, and tells the player too |

    Client.Edit.Open {"id":"f3a91c", "title":"/hall/door.lua", "text":"return 1\n", "version":"8d2e"}
    Client.Edit.Save {"id":"f3a91c", "version":"8d2e", "text":"return 2\n"}
    Client.Edit.Error {"id":"f3a91c", "message":"Line 1: missing end", "line":1}

- **id**: 1 to 64 ASCII characters without spaces, quotes or backslashes. The same id and title
  again replace the text in its tab. With another title it is another file: the old tab closes, or stays apart if it has changes.
- **title**: the name of the tab, up to 512 characters. Keep it the same for the same file. A path shows only its last part, and all of it
  below the text. A title that ends in `.lua` gets the colors and help of the Lua editor, and one like `.c` or
  `.js` gets colors.
- **text**: up to 1 MiB of UTF-8 and 20,000 lines. A longer one is not opened. Lines come back with `\n` as their only line ending.
- **version**: any name for the state of the file, up to 100 characters and 200 bytes as written in JSON, such as a hash or the time of
  the last change. It comes back with the save, and is empty if you never sent one. Use one that stays the
  same when the player connects again. Title and version together must mean one text: if two rooms both have a
  `description` with version 1, changes meant for one could be saved in the other. Put the room into the title, or use a hash.
- **readonly**: the player can read and copy the text, but not change it.
- **max**: the largest text you accept, in bytes of UTF-8. M\*st does not send a longer one. 0 means
  no limit.
- **message** in `Open` is a number: the largest GMCP message you can receive, in bytes, with its telnet bytes.
  Without it M\*st sends at most 4000. The smallest it uses is 512.
- **message** in `Saved`, `Error` and `Done` is a text for the player, up to 200 characters. In `Saved` it is shown in
  place of "Saved", for example "Saved, but line 3 has a mistake."
- **line** and **column** start at 1. In `Error` and `Done` the line is marked, and the player gets a button that
  leads there. In `Open` the cursor goes to that line.
- **new**: the file does not exist yet. The player makes it by saving it.

`true` and `false` can also be 1 and 0. Answer every save once with `Saved` or `Error`. After 20 seconds
without an answer M\*st tells the player that the text may not be saved.

`Close` needs no answer. If the game closes a text that has changes, the player can still copy them.

If you open the same id again while the player has unsaved changes in it, M\*st keeps the changes and tells the player.
After a new connection your ids are new. Then M\*st keeps the changes if the title and the version are the same, and
the player is connected to the same address and port.

If you close a text that has unsaved changes and then open it with a new id, it opens in a tab beside them.

If your game changes a text while it saves, for example to clean up the indentation, send `Open` with the same id, the
text as it is now and its new version, and then `Saved` with that version. The player then sees your text. If they wrote
more in the meantime, their words stay and M\*st asks before it saves over yours.

Up to 20 texts can be open. While the game hides the player's typing, as for a password, M\*st ignores `Open`.

### Long texts

A long text comes in several messages, in order. Each has `id`, `part`, `parts` and a piece of `text`.
The other fields are only in the first. Cut between whole characters: half an emoji is not valid JSON.
Parts count from 1. Send all parts of one text before you begin another. If
one is missing or out of order, M\*st drops the text and answers with `Close`, also if the same id was open before.

    Client.Edit.Open {"id":"f3a91c", "title":"book.txt", "version":"1", "part":1, "parts":2, "text":"Once "}
    Client.Edit.Open {"id":"f3a91c", "part":2, "parts":2, "text":"upon a time"}

Saves are split the same way, and all parts come at once, without waiting for you: your game must be able to take a whole
save in a row. Change your file and answer only when the last
part is there. If something is wrong earlier, answer with `Error` and ignore the parts that follow. A part
that is not the next one makes the save worthless. One message to M\*st can have up to 1 MiB with
everything in it, so send a text near that size in parts.

### Folders and links

A game can stop here: a command such as `edit door.lua` that sends `Open` is enough. If players may also look
through the files, send `Offer` after the client has announced `Client.Edit`:

    Client.Edit.Offer {"folder":"/hall"}

The window then has a list of files that begins at this folder. M\*st sends `Get` for the folder when the window opens,
and for every file or folder that the player goes to. Answer each `Get` once:

- a folder with `Folder`. The names of folders in it end with `/`. M\*st sorts them.
- a file with `Open`, whose `title` is the whole path. Add the `line` from the question if there was one.
- anything else with an `Error` that has the `path` in place of the `id`.

For example:

    Client.Edit.Get {"path":"/hall"}
    Client.Edit.Folder {"path":"/hall", "entries":["rooms/", "door.lua", "rules.txt"]}
    Client.Edit.Get {"path":"/hall/door.lua", "line":12}
    Client.Edit.Get {"path":"/hall/new.lua"}
    Client.Edit.Error {"path":"/hall/new.lua", "message":"There is no such file.", "missing":true}

`missing` means that the player may make this file. Do not send it for a file that exists but that they may not see.
If the player typed the name, M\*st asks them, and sends the same `Get` with
`"create": true`. Answer with an empty `Open` that has `"new": true`, and make the file at the first save. If
somebody else has made it by then, answer that save with `"conflict": true`.

Paths have `/` between their parts and up to 512 bytes. Your game finds out what a path means: players also type
`~`, `..`, a folder without its slash, or a name without a folder. In `Folder` send the whole path that it led to.
Up to 20,000 names in a folder are shown. Send `Offer` without a `folder` to take the offer back.

While the offer stands, file names in the text of your game are links: words with a common ending such as
`.c`, `.lua` or `.txt`, also with a line as in `door.lua:12`. The player clicks, and you get the word as the
`path`. For names without an ending, or if the word is not the whole path, send an exact link. This is the same
OSC 8 link that `ls --hyperlink` writes in a terminal, where `\e` is the byte 27. The line after `#` is optional:

    \e]8;;file:///hall/door.lua#12\e\the door\e]8;;\e\

Each `\e\` is byte 27 and one backslash. In the address, write every byte other than letters, digits and `/._~-` as `%`
and two hexadecimal digits: a space is `%20`. The whole address can have
up to 512 bytes. Send these links only to a
client that lists `Client.Edit`, as others may show them wrong.

### Buttons of your own

`actions` in `Open` adds up to 4 buttons beside **Save**, for example to load the file into the game:

    "actions": [{"name":"load", "label":"Load", "confirm":"Load it for everybody?"}]

`name` has the same rules as an id, `label` has up to 30 characters, and with `confirm` M\*st asks this
question first. A click sends `Do` with the `name` as the `action`. It is only possible while the tab has no
unsaved changes. Answer with `Done`. With a `line` in it, the message is
shown as a problem that stays while the player fixes it, and otherwise as plain news. After 20 seconds without an answer M\*st tells the player.

## What your game must check

There is no password or token in these messages. The player has signed in on this connection, and
that decides what they may do.

- Check the player's rights when you open or make the file **and again at every save**. They can change
  in between, and anybody can write their own client.
- Find the file of a `Save`, `Do` or `Close` only by the id, from a list you keep for this connection. Make ids
  random, and forget them when the connection ends or the text is closed.
- A `path` in `Get` can be anything. Work out `..`, `~` and doubled slashes first, and then check the player's rights
  for exactly the path that is left, for folders too. Leave names out of a folder that the player may not see, and answer
  for them as for files that do not exist.
- Do an action only if the player may do it now and you offered it for this file.
- Refuse a save to a file you opened as `readonly`, or one longer than your `max`. Both only tell M\*st what to
  show.
- Limit the size of a save also while its parts arrive, and keep only one unfinished save for a connection.
- Compare `version` with the file. If it is another one, change nothing and answer with
  `"conflict": true`. M\*st then asks the player before it sends the save again with `"overwrite": true`
  and the same version. That skips only this comparison, no other check.
  It also covers a change made after the question, unless you compare again and answer with another conflict. Without versions, the last save wins.

Offer your game with TLS. Without it, others on the network can read and change the texts. M\*st warns
the player once for each game, before the first save, and then lets them go on.

## When the connection ends

The tabs stay, so no words are lost, but they cannot be saved until the game opens the file again. If the game opens a file with the
same title and version on the next connection, the player's changes are still in it. If the version is
another one, it opens in a tab beside them.

## Limits

- GMCP as text in a plain SSH shell goes only one way, so nothing opens there. Telnet, TLS and the
  SSH subsystem work.
- Files cannot be renamed, moved or deleted here, and there is no search in all files or comparison of two
  versions. Commands of your game can do that.
- Scripts can see these messages, like all GMCP. They can open texts themselves with
  [`mistOpenText`](files.md#for-scripts).
