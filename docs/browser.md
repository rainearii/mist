# Browser version

The whole client, Lua included, runs inside the player's own browser. It is the
same `mist-client`, compiled to WebAssembly with Emscripten. Scripts, maps and
settings stay in that browser's storage. Only the game's traffic leaves it,
through a WebSocket gateway, because a web page cannot open a Telnet connection.

To host it, use the [server in this repository](../server/README.md). It comes without
games: name yours with [`MIST_ONLY_GAME`](../server/README.md#allow-only-your-game).
There is a [container](../server/README.md#run-it-with-docker) for it too.

## Choosing a game

The page reads its games from `games.json`. `tools/webpage.py` writes an empty
list, for the host to fill in. With one game it opens that at once and shows no
list. With several the player chooses, and `play.html?host=…&port=…` opens a
listed one directly. Each game has its own profile. A host can add the
[games listed with M\*st](../server/README.md#games-listed-with-mst); this is off by default.

## Parts

- `web/play.html` owns the client's worker. The console is a frame inside it:
  the console reloads itself after a package change, and that must not drop the
  game.
- `web/page.js` replaces `boot.js` in the console and answers its requests from
  the worker.
- `web/worker.js` loads the saved profile, starts the client and saves changes.
- `web/library.js` joins the worker's events to `crates/mud-client/src/web.rs`.

## Build and test

The Rust target is `wasm32-unknown-emscripten`; `crates/mud-client/build.rs`
sets the linker's options. Install [Emscripten](https://emscripten.org/docs/getting_started/downloads.html),
load its environment, and run `rustup target add wasm32-unknown-emscripten`.
Tried with Emscripten 7.0.5. PCRE2's compiler for
patterns does not work in WebAssembly, so `web/nojit.h` turns it off.

    export CFLAGS_wasm32_unknown_emscripten="-include $PWD/web/nojit.h"
    cargo fetch --locked
    cargo build --release --target wasm32-unknown-emscripten -p mud-client --bin mist-client
    python3 tools/webpage.py target/wasm32-unknown-emscripten/release OUTPUT   # server/site to host it
    CHROMIUM=/path/to/chromium node web/test.mjs OUTPUT
    CHROMIUM=/path/to/chromium node web/test-files.mjs OUTPUT
    CHROMIUM=/path/to/chromium node web/test-passkey.mjs OUTPUT
    CHROMIUM=/path/to/chromium node web/test-desktop-passkey.mjs --server OUTPUT
    CHROMIUM=/path/to/chromium node web/test-desktop-client.mjs target/debug/mist-client   # Linux

`webpage.py` needs `cargo` and `rustc` too: it writes `licences.html`, with M\*st's
licence and the notices of everything in the program. It works offline, so `cargo fetch` comes first. Keep that file when you host
the page. After an Emscripten update, renew its texts in `tools/licences`.

The three passkey tests need `npm ci` in `server/` first. `OUTPUT` can be served at the root or below another path. The
`.gz` files beside the others are for servers that send compressed files as they
are; the program is 16 MB, or 6 MB compressed. The page needs HTTPS unless it is on the
same computer, and a content security policy. The server in this repository sends
that policy; for another web server, copy it from `web/test.mjs`.

## Gateway

The client opens `gateway?host=…&port=…` beside its page and exchanges raw
Telnet bytes in binary frames. When the gateway closes with a reason, the player
reads it in the console.

`server/gateway.js` does this. For another gateway:

- Serve `games.json` with exactly the games that the gateway allows, and each
  host and port only once. The client tells players that a game with `"tls": true` is
  encrypted, so say so only if nobody outside can read the way from the gateway to the game.
- Only connect to games that the gateway lists itself. One that follows the
  address in the request is an open proxy.
- Check the `Origin` header, or any website can open a game from its visitors'
  addresses.
- A game may trust its gateway to report the player's address, for example with
  the ENVIRON option. Then the browser must not be able to send that option. Read
  Telnet completely and write it again, because games differ in how they read
  malformed blocks. Refuse MCCP too: options cannot be read inside it.

## Login form

The page offers a form with a name and a password until the player has logged in,
so that a password manager can fill it in. Typing the login in the game still
works and hides the form too.

- M*st sends the name after the game's first text, and the password once typing
  has been hidden for half a second. It sends each only once.
- M*st does not save either one. The password leaves the form as soon as it is
  submitted, and does not reach history, logs, recordings or Lua.
- The form comes back when the game asks for the password again within 30
  seconds, and on the next connection. A password that the game does not ask for
  within a minute is dropped.
- M*st takes hidden typing that is visible again for a second as a login that
  worked. A game that instead refuses the password there and asks for the name
  hides the form; reloading the page brings it back.

Tried by hand with Bitwarden in Floorp, which is based on Firefox: it saved the
login and filled it in. Other password managers, including the browsers' own,
are not tested yet.

## Passkey login

A game whose website signs its players in with passkeys can offer that in the
login form too. The form then has a "Use a passkey" button. The desktop client can
[sign in through the same gateway](passkey-gateway.md), with the same setting and the
same website. The game, its website and the gateway must all support it:

1. The page asks the website for a challenge, and the player's browser answers it
   with the passkey.
2. The website checks the answer and returns a ticket that works once.
3. The page gives the ticket and the names to the gateway. The gateway sends them
   to the game only when the game's last words are its name prompt.
4. The game asks for a password as usual if it does not take the ticket.

The ticket is not saved, and does not reach history, logs, recordings or Lua.
The page makes one try for each connection to the game; reload it for another.
For the desktop, step 3 starts only after the client has proved that the sign-in is its own.

To turn it on, add `passkey` to the game in `games.json`:

    {"name": "My Game", "host": "game.example", "port": 4000, "tls": true,
     "passkey": {"api": "https://www.game.example/passkey", "prompt": "Name: "}}

`prompt` is the exact end of what the game sends when it wants a name, with any
spaces and colour codes after the last word. `MIST_ONLY_GAME` keeps this setting
if the host and port are the same as in that file.

The website at `api` takes two form posts (`multipart/form-data`) and answers in JSON. An answer without
`"ok": true` is a refusal, and the player sees its `error`.

| Post | Answer |
|---|---|
| `action=options`, `purpose=client` | `options.publicKey`, the WebAuthn request with a base64url `challenge` |
| `action=verify` and base64url `id`, `clientDataJSON`, `authenticatorData`, `signature`, `userHandle` | `ticket`, 64 characters of 0-9 and a-f; `account`, 1 to 32 letters a-z or digits; `character`, 1 to 32 letters a-z, or empty |

The server sends the game these names in lower case. It ends the connection if a value has any other form.

- It must allow the page's origin with credentials in its CORS headers, because
  its session cookie ties the two posts together.
- It must accept the play page's origin, for example `https://play.game.example`,
  when it checks `clientDataJSON`. Many sites only accept their own. The desktop's
  sign-in page has the same origin.
- The page's address must be the passkey's domain or below it. A passkey for
  `game.example` works on `play.game.example`, but not on another domain.
  A passkey made for `www.game.example` does not work on `play.game.example`.
  The domain is the `rpId` that your website used when the passkey was made.
- Your website's own address must also be that domain or below it. The page refuses
  a website that asks for the passkey of another domain. If you list several games
  whose websites share one passkey domain, each of them can sign in as your
  players at the others, so list only games that trust each other with that.
- The ticket should expire within a minute or so and work once, for that account.

The game asks the gateway for ENVIRON (Telnet option 36) with `IAC DO`, and the
gateway agrees. It then sends the ticket as variable 6, in the ENVIRON
subnegotiation written as text `0 0 6 1 TICKET`, or `0 0 5 1 ADDRESS 0 6 1 TICKET` if it also reports the
player's address, which the server in this repository does not. The name follows as `character@account`, or `account` alone.
The game must take that variable only from its own gateway. It confirms a login
by sending the gateway the ENVIRON subnegotiation `0 0 8 1 passkey`.

For another gateway: the ticket arrives in a text frame, as JSON with `ticket`,
`account` and `character`. Answer with the text `done`, `refused`, or `early` if
the game is not asking for a name. The page's content security policy must allow
the website in `connect-src`; `server/server.js` adds it. The desktop client needs
[more from a gateway](passkey-gateway.md#what-happens).

Tested with a stand-in website and game: a simulated passkey in Chromium, and a
real one in a Firefox-based browser on Windows. Not yet tried with a real game's
website, or in Safari.

## Differences from the desktop client

- One tab at a time. A second one says that M*st is already open.
- No saved logins; see the login form above.
- Passkeys only where the site offers them; see above.
- No packages from the game. If it [offers one](game-packages.md), the console says that the browser version cannot install it. The same goes for [maps](game-packages.md#when-a-game-offers-a-map).
- No SSH, no terminal, no MCP, no Discord and no starting of
  programs.
- Clearing the browser's site data deletes the profile.
- Changes are saved a moment after they are made, and an open log every 15 seconds.
  Hiding or leaving the page saves both, but a browser that closes at once can
  stop the last save.
