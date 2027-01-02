# OpenID Connect sign-in

OpenID Connect (OIDC) lets a player sign in to a game through an identity provider, in
the browser. We want to offer this to games. Passwords, SSH keys and
[passkeys](passkey.md) stay.

## What exists now

- M\*st has the client side, behind `--oidc FILE` in a terminal. It is there for game
  operators who want to test.
- It is tested against a test provider and against [Authelia](#authelia) 4.39.28, on one
  Linux computer with a stand-in game. No real game has tried it yet.
- No game offers it. The connection page does not show it.

If you run a game and want to try it, read the exchange below and the
[open questions](#questions-for-an-operator).

## The file

    mist-client game.example 4000 --tls --oidc game.json

`game.json` describes the game and its provider:

    {"host": "game.example", "port": 4000,
     "issuer": "https://id.example", "client_id": "mist",
     "scopes": ["game.login"], "resource": "https://game.example/",
     "exchange": "https://game.example/exchange"}

| Field | Meaning |
|---|---|
| `host`, `port` | The game. They must be the same as in the command. |
| `issuer` | The identity provider. M\*st reads its settings through OIDC discovery. |
| `client_id` | The name under which the provider knows M\*st. There is no client secret. |
| `scopes` | What M\*st asks for. It always adds `openid`, and refuses `offline_access`. |
| `resource` | Optional. The service the access token is for ([RFC 8707](https://www.rfc-editor.org/rfc/rfc8707.html)). |
| `exchange` | The game's address that turns an access token into a ticket. |

All addresses use `https`. A file with another field, or larger than 16 KB, is refused. The
file holds no secret. The player chooses it: the game, a script or an imported profile
cannot change where M\*st sends a token.

The file does decide that. A bad file can name another game's provider and scopes with its
own `exchange`, and get a login for that other game. Only use a file from someone you
trust with every game at that provider.

`--oidc` needs `--tls`. It does not work with `--ssh`, `--proxy`, `--replay`,
`--saved-login`, `--passkey` or `--tsunami-passkey`. For a test provider with its own
certificate, `--tls-ca` applies to the game and to these addresses.

## The exchange

The messages on the game connection are GMCP (Telnet option 201). `HEX64` is 64 characters
of 0-9 and a-f.

1. M\*st connects to the game over TLS. The game offers GMCP and M\*st accepts. It answers
   nothing else during the sign-in.
2. Within 15 seconds the game sends a new random value for this connection:

       Mist.OIDC.Challenge {"version":1,"challenge":HEX64}

3. M\*st opens the browser at the provider, with the authorization code flow, S256 PKCE,
   a state and a nonce. The browser returns to `http://127.0.0.1:PORT/callback`, where
   the port is a different one each time. The answer must name the provider with `iss`.
   Without that, a hostile provider could send the player on to another game's provider
   and get a login for that game. M\*st then checks the ID token fully. It must be signed
   with RSA (`RS` or `PS`), ECDSA (`ES256`, `ES384`) or Ed25519, and be for M\*st alone.
4. M\*st sends the access token and the challenge to the game's `exchange` address:

       POST https://game.example/exchange
       Authorization: Bearer ACCESS_TOKEN

       {"challenge":HEX64}

   The answer is 200 with `{"ticket":HEX64}`. M\*st follows no redirects.
5. M\*st sends the ticket on the same game connection:

       Mist.OIDC.Ticket {"ticket":HEX64}

6. Within 15 seconds the game answers `Mist.OIDC.Accepted {}` or `Mist.OIDC.Refused {}`.

Only after `Accepted` do scripts, the console and a recording start. They then get
everything else the game sent during the sign-in, in order. A second challenge or a
malformed message ends the attempt. The whole attempt takes at most 100 seconds.

After a disconnect only the player can sign in again, with **Alt+R** or `/reconnect`.
Scripts and `--reconnect` never open the browser.

## What the game must check

- The access token: its issuer, signature, expiry, scope, and that it was issued for this
  game. A token for another service must not work.
- The challenge: it belongs to a connection that is still open and waiting.
- The ticket: random, valid once, for one account and only on the connection of its
  challenge. 30 seconds is long enough.
- The account: link it to the provider's issuer and subject together. Never link by email
  address or display name.

End the challenge and the ticket when the connection closes. An ID token has no place in
this exchange, and M\*st does not send it.

## Secrets

The code, tokens, verifier, challenge and ticket stay in M\*st's memory for one attempt.
The browser gets the state and nonce, and its address and history can show those and the
code. The code is of no use without the verifier.

None of these reach recordings, M\*st's history, logs, Lua or MCP. `sendGMCP` refuses the
`Mist.OIDC` names. Scripts can still write to the connection with `sendSocket`, so only
run scripts you trust.

On Linux and macOS other users of the same computer can see the address that M\*st opens
while the browser starts. Someone who has it while you sign in could sign you in to their
account instead of yours. They cannot get into your account with it.

The browser may stay signed in at the provider. On a shared computer, sign out there too.

## Questions for an operator

1. Which provider will the game trust? It must allow a client without a secret, and a
   return address on `127.0.0.1` with any port
   ([RFC 8252](https://www.rfc-editor.org/rfc/rfc8252.html)). Testing needs accounts that
   can be thrown away.
2. Can the provider issue access tokens for this game only, with a scope for logging in
   and nothing more?
3. Can the game run the `exchange` address and tie a ticket to an open connection?
4. How does a player link an existing account, recover it and unlink it? Linking needs
   proof that the player controls the account.
5. Does the provider name itself in the browser's answer, with `iss`
   ([RFC 9207](https://www.rfc-editor.org/rfc/rfc9207.html))? M\*st refuses an answer
   without it. Most providers that do so list
   `authorization_response_iss_parameter_supported` in their settings.
6. How does the player choose a character? We suggest the game's own menu, after the
   sign-in.

A provider cannot use passkeys that were made for another site. Each belongs to a domain,
its [relying party ID](https://www.w3.org/TR/webauthn-3/#rp-id).

## Authelia

This works with Authelia 4.39.28. Add it to `configuration.yml` under
`identity_providers`, `oidc`:

    scopes:
      game.login:
        claims: []
    clients:
      - client_id: mist
        client_name: M*st
        public: true
        token_endpoint_auth_method: none
        require_pkce: true
        pkce_challenge_method: S256
        authorization_policy: two_factor
        redirect_uris: ["http://127.0.0.1/callback"]
        scopes: [openid, game.login]
        audience: ["https://game.example/"]
        response_types: [code]
        grant_types: [authorization_code]

- Leave the port out of `redirect_uris`. Authelia accepts any port on `127.0.0.1`.
- `audience` must be the same as `resource` in the M\*st file. Without `resource` the token
  is for no game, and the game must refuse it. Authelia adds the audience by itself only
  with `requested_audience_mode: implicit`.
- The access token is not a JWT unless the client has `access_token_signed_response_alg`.
  The game asks Authelia about it at `/api/oidc/introspection`, with a client of its own
  that has a secret.
- M\*st says so if Authelia does not allow the scopes or the resource. For other errors,
  Authelia's log has the details.

We tested with a password only. A second factor happens in the browser, before M\*st gets
its answer, and counts towards the 100 seconds.

## Steps still open

1. Find a game that wants this, and answer the questions with its operator.
2. Test with its provider and test accounts, on Windows and Linux: linking, cancelling,
   refusal, signing out, reconnecting and two profiles at once.
3. Decide how M\*st gets the settings of an approved game, so that a player needs no file
   and nobody can hand them a bad one.
4. Show it on the connection page, for approved games only.

Sign-in on another computer, for example over SSH, is not planned for now: the browser
cannot return to M\*st there. [Device authorization](https://www.rfc-editor.org/rfc/rfc8628.html)
could be a way, if a provider supports it.
