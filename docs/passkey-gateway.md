# Offer passkey sign-in for your game

Players of M\*st for the desktop can [sign in with a passkey](passkey.md) if your game
has a sign-in site. That site is a gateway: it shows the sign-in page, checks that the
sign-in belongs to the waiting player, and then carries the game's text. This page is
for game operators, and for anyone who writes their own gateway.

It is tested with a stand-in game and website, not yet with a real game other than
Tsunami, which has its own gateway.

## With the server in this repository

The [server](../server/README.md) for the browser version is also such a gateway.

1. Your website and game must support [passkey login](browser.md#passkey-login). That
   section has the two posts to your website, the domain rules and the messages
   to the game. The desktop uses the same ones.
2. Add `passkey` to the game in `games.json`, as described there. The same setting turns
   on the button in the browser version and sign-in from the desktop.
3. Give players the address of the page, for example `https://play.game.example/`,
   and the game's host and port. The host and port must be the same as in
   `games.json`.

The address must use `https`. It has no user name, password, query or fragment, and at
most 512 characters. Your web server must pass on WebSockets and the `Host` header, as
the [server guide](../server/README.md#https) shows. The site can be in a folder, such as
`https://www.game.example/play/`, if your web server removes the folder from the
address before it passes a request on.

To test with your own certificate, add `--tls-ca FILE` to `--passkey` in a terminal.
M\*st then trusts it for the sign-in site; your browser must trust it too.

If your game uses another gateway, it needs the protocol below.

## What happens

`S` is the sign-in site's address, ending in `/`. An "attempt" is one sign-in of one
waiting player.

1. M\*st opens the WebSocket `S?host=GAME_HOST&port=GAME_PORT`, with `wss` for `https`.
   It sends no `Origin` header. For Tsunami it leaves out the query.
2. M\*st listens on a free port of `127.0.0.1` and sends

       {"type":"desktop.begin","port":PORT,"state":STATE,"challenge":CHALLENGE}

   `STATE` and a secret `VERIFIER` are 32 random bytes each, as base64url without
   padding. `CHALLENGE` is the base64url SHA-256 of the text of `VERIFIER`.
3. The gateway stores the attempt and answers

       {"type":"desktop.pending","id":ID,"echo":true,"gmcp":true}

   `ID` is 64 characters of 0-9 and a-f. M\*st stops if `echo` is not `true`. Without
   `gmcp` it sends no GMCP.
4. M\*st opens the player's browser at `Sdesktop#ID`. The page reads `ID` and removes it
   from the address bar.
5. The page asks which game this is, with `POST Sdesktop/attempt`:

       {"id":ID}

   The answer is `{"name":GAME_NAME,"api":WEBSITE}`.
6. The page shows the game's name and one button. When the player presses it, the page
   signs in at your website and gets `ticket`, `account` and `character`, as in
   [passkey login](browser.md#passkey-login).
7. The page hands these over with `POST Sdesktop/finish`:

       {"id":ID,"ticket":TICKET,"account":ACCOUNT,"character":CHARACTER}

   The answer is `{"port":PORT,"state":STATE,"code":CODE}`. `CODE` is a new random
   value, 64 characters of 0-9 and a-f.
8. The page goes to `http://127.0.0.1:PORT/callback?state=STATE&code=CODE&site=SITE`,
   replacing itself in the browser's history. `SITE` is `S`, percent-encoded. The page
   takes it from its own address (`location`), never from a request or the link.
9. M\*st checks the host, path and state, and that `SITE` is the site the player chose.
   Then it sends on the WebSocket from step 1

       {"type":"desktop.redeem","code":CODE,"verifier":VERIFIER}

10. The gateway checks both. Then it connects to the game, waits for the name prompt and
    sends the ticket and the name. When the game confirms the login, the gateway answers
    `{"type":"desktop.accepted"}`. If anything fails, it answers
    `{"type":"desktop.refused"}` and closes the WebSocket.

Both posts are JSON. The answer is 200, 400 for bad data, or 410 if the attempt is unknown,
expired or used. The server in this repository refuses the wrong origin with 403, another
content type with 415 and a body over 4 KB with 413. It also refuses a port below 1024.

## After the sign-in

All frames are JSON text.

| Direction | Frame | Meaning |
|---|---|---|
| to M\*st | `{"type":"text","data":TEXT}` | the game's text |
| to M\*st | `{"type":"gmcp","raw":"Module json"}` | a GMCP message from the game |
| to M\*st | `{"type":"desktop.echo","hidden":true}` | the game hides typing now; `false` ends that |
| to M\*st | `{"type":"status"}`, with any other fields | ignored, also during the sign-in |
| to the gateway | `{"type":"input","data":TEXT}` | what the player or a script sends |
| to the gateway | `{"type":"gmcp","raw":"Module json"}` | a GMCP message to the game |

The gateway speaks Telnet with the game, and M\*st sees none of it:

- It accepts GMCP (option 201) and follows ECHO for the hidden typing.
- It answers ENVIRON (option 36) itself and refuses compression.
- It reads the text as UTF-8, also when a character is split over two packets.
- It never sends the game an unescaped byte 255 from a frame, so a player cannot send
  Telnet commands through it.
- It closes the WebSocket on a frame it does not know.

M\*st leaves out GMCP messages with login data in both directions.

## Checks a gateway must make

| Check | Why |
|---|---|
| Refuse a WebSocket that has an `Origin` header for `desktop.begin`. | A browser always sends one. Without this check any website could start attempts in a visitor's browser. |
| Accept both posts only with your own site as `Origin`, as JSON and with a small size limit. | Another website must not be able to look up or finish an attempt. |
| Connect only to games in your own list that have passkeys turned on. | The host and port come from the player. Otherwise your gateway connects to any address for anyone. |
| Take the port, state and challenge from `desktop.begin` only, and always send the browser to `127.0.0.1`. | The page must not be able to send the code elsewhere. |
| Add the page's own address to the callback. | The sign-in site of another game can start an attempt at yours and send its player to your page. M\*st then sees that the code is not from the site the player chose, and does not give it away. |
| Before the page uses a passkey, check that the website's host is `rpId` or below it. | `rpId` comes from the website. Without this check one listed game's website can sign the player in at another listed game. |
| Tie the attempt to its WebSocket. Accept the code only there, and end the attempt when it closes. | Someone who sees the link or the code cannot use it on another connection. |
| Compare the SHA-256 of `verifier` with `challenge` (PKCE, method S256). | It proves that the program that started the attempt is the one that finishes it. That can still be another site; see the row about the callback. The verifier never passes through the browser. |
| Let `finish` work once and the code once. A wrong code or verifier ends the attempt. | Browser history and other programs on the computer can see both addresses. A repeat or a guess must be worthless. |
| End an attempt after 90 seconds, and allow the game 15 seconds to answer. | M\*st gives up after 100 seconds. An old link must not work. |
| Send `desktop.accepted` only when the game itself confirms the login. Drop the game's text from before that. | M\*st starts the player's scripts then. Before it, the text can be a password prompt. |
| Stop reading from the game while M\*st has not taken its text, or the game has not taken your Telnet answers. | A game that only asks and never reads would fill the gateway's memory and end everybody's session. |
| Limit the waiting attempts, in total and for one network. | One visitor could otherwise take them all. The server in this repository allows 1000, and 100 for one IPv4 address or IPv6 /48. |
| Make `ID` and `CODE` from a secure random source, and compare secrets in constant time. | They must not be guessable. |
| Send `Cache-Control: no-store`, and keep the ID, code, verifier and ticket out of logs and error messages. | They must not stay behind after the sign-in. |

The ticket goes from your website through the page to the gateway. M\*st never gets it.
Your website should make it work once, for that account, and for about a minute.
