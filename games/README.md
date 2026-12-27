# List your game

M\*st has no built-in game list yet. This folder collects games whose owners
asked to be listed, for a list in a later version. Until then players add your
game by its address and port.

You can be listed if:

- you own or run the game, or its owner asked you to list it
- it is open to the public and players can connect to it now
- it has a website

Listing is free. If you only want to offer M\*st on your own site, you do not
need to be listed: [host it for your players](../server/README.md).

## Steps

1. Fork this repository and make a branch.
2. Add a folder here named after your game, in lower-case letters, digits and
   hyphens, for example `games/my-game`.
3. Add `game.json` to it, as described below.
4. Add `badge.png` if you want your own badge.
5. Run `python3 tools/check_games.py`. It needs Python 3 and nothing else.
6. Push the branch and open a pull request. To load the listing form, add
   `template=list-a-game.md` to the address of the page where you write it,
   after `?`, or after `&` if the address already has a `?`. You can also copy
   the text from [the form](../.github/PULL_REQUEST_TEMPLATE/list-a-game.md).

Change nothing outside your game's folder.

## game.json

    {
      "name": "My Game",
      "host": "game.example",
      "port": 4000,
      "tls": true,
      "website": "https://www.game.example",
      "about": "Explore a flooded city with up to four friends.",
      "language": "English"
    }

| Field | What to write |
| --- | --- |
| `name` | The game's name, up to 40 characters |
| `host` | The domain name players connect to, in lower case, not an IP address. A name on a shared domain is fine |
| `port` | The port players connect to |
| `tls` | `true` if that port uses TLS, otherwise `false`. If you have both, list the TLS port, unless its certificate is self-signed, expired or for another name. Then list the plain port |
| `website` | The game's website, starting with `https://` or `http://`, up to 200 characters |
| `about` | One or two sentences in your own words, up to 200 characters |
| `language` | The language or languages the game is played in, up to 60 characters |

All fields are required and there are no others. Save the file as UTF-8.

## Your badge

The badge is the picture for your game in the list. It is optional. Without
one, the list will show the game's name as text.

- a PNG file named `badge.png`, exactly 240 pixels wide and 60 high
- at most 50 KB, and not animated
- readable at half that size, on dark and on light backgrounds
- suitable for all ages

Use only artwork that you made or may share. You keep the rights to your
badge. It is not under the GPL. By adding it you allow M\*st, and copies of
M\*st, to include it unchanged to show your game. Name the artist in the pull
request. Do not use the M\*st icon in it.

## What happens next

A maintainer checks the files, connects to the game and checks that it is yours.
They may ask you to change something. They can decline a game, and will say why.

If your game is for adults only, say so in `about`.

To change your listing later, edit the files in your folder and open another
pull request with the same form. To remove it, delete the folder.

A game that cannot be reached for a long time is taken off the list.
