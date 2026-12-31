# List your game

The games in this folder are listed in M\*st itself, under **Find games** on the
desktop and on Android. Their owners asked for that. A new game shows from the next
version of M\*st on. Sites that host the browser version show the list only if they
[turn it on](../server/README.md#games-listed-with-mst).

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
      "language": "English",
      "mssp": "game.example:4000"
    }

| Field | What to write |
| --- | --- |
| `name` | The game's name, up to 40 characters. M\*st also uses it as a folder name, so it cannot have `/ \ : < > " ? *` or a vertical bar, end with a dot or start with `--` |
| `host` | The domain name players connect to, in lower case, not an IP address. A name on a shared domain is fine |
| `port` | The port players connect to |
| `tls` | `true` if that port uses TLS, otherwise `false`. If you have both, list the TLS port, unless its certificate is self-signed, expired or for another name. Then list the plain port |
| `website` | The game's website, starting with `https://` or `http://`, up to 200 characters |
| `about` | One or two sentences in your own words, up to 200 characters |
| `language` | The language or languages the game is played in, up to 60 characters |
| `mssp` | Optional: where M\*st may ask for your game's [status](#player-count), as domain name, colon and port |

All fields except `mssp` are required and there are no others. Save the file as UTF-8.

## Player count

M\*st shows how many players are online on the desktop and on Android if [MUIndex](https://mu-index.com) has your game under the same name.

If your game answers [MSSP](https://tintin.mudhalla.net/protocols/mssp/), you can also allow M\*st to ask it directly.
Add `mssp` with the address that answers. It can be the one players connect to. If it is another port, it must
be one without TLS. With this field you allow M\*st, and copies of M\*st, to connect there now and then without
logging in, to read the status your game gives out, and to show the number of players.

M\*st does not ask yet. A later version may, for when MUIndex has no count. Leave `mssp` out if you do not want that.
Your game is listed either way. You can add or remove it later like any other change.

## Your badge

The badge is the picture for your game in the list: at full size on desktop, smaller
in the browser and on Android. The game's name always shows as text below it. The badge
is optional: without one, the desktop and Android show a plain one with your game's name.
M\*st puts its own small flag next to the badge, never on it.

- a PNG file named `badge.png`, exactly 240 pixels wide and 60 high
- at most 50 KB, and not animated
- readable at half that size, on dark and on light backgrounds
- suitable for all ages

Use only artwork that you made or may share. You keep the rights to your
badge. It is not under the GPL. By adding it you allow M\*st, and copies of
M\*st, to include it unchanged to show your game. Name the artist in the pull
request. Do not use the M\*st icon in it.

## Badges for your website

Any game can use the "Play it with" badges. The "Listed on" badges are for games in this list.
Please take yours down if your game leaves the list.

| 184 × 72 | 122 × 28 | 88 × 31 |
| --- | --- | --- |
| <img src="../brand/badges/play-large.png" width="184" height="72" alt="Play it with Mist"> | <img src="../brand/badges/play-small.png" width="122" height="28" alt="Play it with Mist"> | <img src="../brand/badges/play-classic.png" width="88" height="31" alt="Play it with Mist"> |
| <img src="../brand/badges/listed-large.png" width="184" height="72" alt="Listed on Mist"> | <img src="../brand/badges/listed-small.png" width="122" height="28" alt="Listed on Mist"> | <img src="../brand/badges/listed-classic.png" width="88" height="31" alt="Listed on Mist"> |

Save the picture from [brand/badges](../brand/badges), put it on your site and paste this:

    <a href="https://github.com/rainearii/mist"><img src="play-large.png" width="184" height="72" alt="Play it with Mist"></a>

The files are twice as large as they are shown, so that they stay sharp. Change the size and the name
of the file for another one. Please do not change the pictures, or use them to say that M\*st
recommends your game.

## What happens next

A maintainer checks the files, connects to the game and checks that it is yours.
They may ask you to change something. They can decline a game, and will say why.

If your game is for adults only, say so in `about`.

To change your listing later, edit the files in your folder and open another
pull request with the same form. To remove it, delete the folder.

A game that cannot be reached for a long time is taken off the list.
