# Host M\*st for your players

This small server gives players the [browser version](../docs/browser.md) and
connects it to the game. The client runs in each player's own browser. Their
scripts, maps and settings stay there, and players never share a session.

## Allow only your game

**M\*st comes without games, and the server does not start until you name yours.**
Set `MIST_ONLY_GAME` when you start it ([with Docker](#run-it-with-docker) or
[without](#install-without-docker)):

    MIST_ONLY_GAME=tls://game.example:4000 MIST_ONLY_GAME_NAME="My Game" npm start

- The page opens your game at once. It has no list and no link to other games.
- The server refuses every other address, also when somebody changes the page's
  address or writes their own client. They are told
  "This site only connects to its own game".
- Write `tls://` for a TLS port, or `telnet://` for a plain one. The port is
  required. With `tls://` the game needs a valid certificate for that name;
  a self-signed one is refused.
- If you leave `MIST_ONLY_GAME_NAME` out, the page's title uses the game's name in
  `games.json`, or the address if it is not listed there.

The server says what it allows each time it starts:

    Players can only connect to My Game (tls://game.example:4000).

If a `MIST_` setting is misspelt or its address is not valid, the server stops
with an error. It never opens other games instead.

The `npm` commands here are for Linux and macOS. On Windows, set the variables first,
in PowerShell for example `$env:MIST_ONLY_GAME = "tls://game.example:4000"`.

## Run it with Docker

The image has the server and the built page, for x86-64 and ARM64 computers. Copy
[compose.yaml](compose.yaml), put your game's address in it and start it:

    docker compose up -d
    docker compose logs

The second command shows what players can reach. Then open http://127.0.0.1:8080/ on
the same computer to try it.

- Players need HTTPS, so put [a web server in front](#https).
- `MIST_BEHIND_PROXY` is `yes` there, because a container does not see your web
  server as the same computer. Without it all players count as one address and
  share its 20 games.
- The port is open only to the same computer. Keep it that way: anyone who reaches
  the container without your web server can make up an address and avoid the limit.
  If your web server is a container too, put both in one Docker network, leave out
  `ports` and let it use `http://mist:8080`.
- `127.0.0.1` in the game's address is the container itself. For a game on the same
  computer add `extra_hosts: ["host.docker.internal:host-gateway"]` and use
  `telnet://host.docker.internal:4000`. The game must then accept connections from
  Docker's network, not only from `127.0.0.1`.
- For [a few games](#a-few-games-instead-of-one), leave out both `MIST_ONLY_GAME`
  settings and add your list with
  `volumes: ["./games.json:/mist/site/games.json:ro"]`. An update keeps that file.
- To update, run `docker compose pull` and `docker compose up -d`. That ends open
  games.

To build the image yourself, run this in the top folder of the repository. It needs
a few GB of memory and disk space:

    docker build -f server/Dockerfile -t mist .

## Install without Docker

You need Node 18 or newer and a built page. [Build it](../docs/browser.md#build-and-test)
into `server/site`, then:

    cd server
    npm ci
    MIST_ONLY_GAME=tls://game.example:4000 npm start

Open http://127.0.0.1:8080/ on the same computer to try it.

## HTTPS

Players need HTTPS, so put a web server with a certificate in front. It must
pass WebSockets on and keep the `Host` header. If either is missing, the page
opens but no game connects: the server refuses a page whose address is not its
own `Host`. For nginx, inside the `server` block that has your certificate:

    location / {
        proxy_pass http://127.0.0.1:8080;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection "upgrade";
        proxy_read_timeout 1h;
    }

Use `$http_host` instead of `$host` if players type a port in the address. The
server sends the page's security headers itself, and contacts each player every
30 seconds, so the time limit above does not end a quiet game.

Without Docker, run it as a service, for example with systemd, so that it starts again after a
reboot. Put the settings in the service, not only in your shell.

## Settings

| Setting | Meaning | Default |
|---|---|---|
| `MIST_ONLY_GAME` | The only game that players can reach | the games in `games.json` |
| `MIST_ONLY_GAME_NAME` | Its name in the page's title | its name in `games.json`, or the address |
| `MIST_LISTED_GAMES` | `yes` also offers the [games listed with M\*st](#games-listed-with-mst) | `no` |
| `MIST_DIR` | Folder with the built page | `server/site` |
| `MIST_HOST` | Address to listen on | `127.0.0.1` |
| `MIST_PORT` | Port to listen on | `8080` |
| `MIST_BEHIND_PROXY` | `yes` if players can only come through your web server and that is on another computer, or this server is in a container. If there are more in a row, such as a CDN and your web server, their number: `2` | `no` |
| `MIST_MAX_PER_ADDRESS` | Games that one address can have open at once, with those of desktop players who came through this server; `0` means no limit | `20` |

### A few games instead of one

Leave `MIST_ONLY_GAME` out and edit `games.json` in the built page
(`server/site/games.json`), then restart the server:

    [
      {"name": "My Game", "host": "game.example", "port": 4000, "tls": true},
      {"name": "Test game", "host": "127.0.0.1", "port": 4001, "tls": false}
    ]

The server connects only to what is in that file. Two games with the same host and port
stop it from starting. An address is looked up from
the server, so `127.0.0.1` is the server itself. **Every new build writes an
empty list**, so keep a copy and put it back before you restart.

### Games listed with M\*st

`MIST_LISTED_GAMES=yes` adds the [games whose owners asked to be listed](../games/README.md)
to your page, in a section of their own below yours. It is off unless you turn it on.

- Players reach these games through your server, so the games see your server's
  address, and it carries their traffic.
- The server refuses private addresses, its own, and those of the networks it is in, wherever
  a game's domain name points. If you run one of these games there, put it in your `games.json`.
- **In a container** the server cannot see the public address of the computer it runs on, nor of
  others in your network. If services there must not be reached, block them for the container
  in your firewall.
- An update of M\*st can add and remove games.
- If your `games.json` has one of them too, your entry is used.
- It cannot be used with `MIST_ONLY_GAME`. To offer your game and these, put yours in
  `games.json`.

### Passkeys

If your website signs players in with passkeys, the login form can offer that
too: see [passkey login](../docs/browser.md#passkey-login). The setting goes in
`games.json`, also when you use `MIST_ONLY_GAME`.

The same setting lets players of the desktop client
[sign in with their passkey](../docs/passkey-gateway.md).
There is nothing else to turn on:

- They enter your site's address, for example `https://play.game.example/`, as the
  sign-in site in M\*st. It must be HTTPS.
- M\*st opens the page `desktop` of your site in their browser. If you have an older
  built page, build it again.
- The client connects to the site's own address and stays connected through it while the
  player plays. Your web server must pass WebSockets on there, not only at
  `/gateway`. The nginx example above does that.
- The site can also be below a path, such as `https://game.example/mist/`. The web
  server must then take the path off, in nginx with `location /mist/` and
  `proxy_pass http://127.0.0.1:8080/;`, with the slash at the end.
- A desktop player counts as one of the address's 20 games, also while signing in. The
  player has 90 seconds for that.
- The game must show the same name prompt as in the browser version. It has 15 seconds
  for that and for accepting the ticket.

## Before you open it to players

- The game sees every player at this server's address, and this server has no
  setting to pass on the real one. Bans and limits by
  address then affect all of them together, so you may need to exempt it
  and ban by account or character instead.
- One address can have 20 games open. The server reads the address from the end
  of `X-Forwarded-For`, which the web server in front must set as above; without
  it there is no limit. If that web server is on another computer, or this server
  is in a container, it needs `MIST_BEHIND_PROXY=yes`. If players come through another service first, such as a
  CDN or Cloudflare Tunnel, many players would count as one. Then set
  `MIST_BEHIND_PROXY` to the number of web servers they pass, `2` in that case. Each
  must add to the header and not replace it, and players must not get past the
  first one: otherwise they can make up an address. Or keep `yes` and make your
  web server pass on only their real address (nginx: `real_ip_header`). `MIST_MAX_PER_ADDRESS` changes the limit.
- With `telnet://`, traffic between this server and the game is not encrypted.
  That is fine on one computer or a private network.
- The server keeps no logs of what players type and no passwords.

Run the tests with `npm test`. They need `openssl`.
