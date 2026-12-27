# OpenID Connect game login

**OIDC proposal for review.** Give players an
optional **Sign in with browser** action for participating games. Keep existing
password and SSH methods available. A successful browser login identifies the
player to an identity provider. The game still has to accept that identity and
authorize a character.

## First pilot

Start with one operator-approved game over verified TLS, on Windows desktop and
portable builds. Keep the action hidden for other games.
Leave the launcher, updater, MCP and Workshop independent of game login.

Before implementation, agree with the operator on these points.

1. Which issuer and public native client registration will the game trust?
   Confirm loopback redirect support, an API audience specific to the game,
   the minimum login scope and a test tenant with disposable accounts.
2. Can the game expose a small HTTPS exchange endpoint and bind its result
   to an already open game connection? Agree on the message names, errors,
   versions and timeout. Nothing here assumes a standard GMCP login extension.
3. Who owns account linking, recovery and unlinking? Map a verified issuer and
   subject pair to a game account on the server. Require proof of control of
   the existing account to link it. Never auto-link on email or display name.
   Let the game present the character menu.

If the operator cannot provide the handoff, stop at a local prototype. Do not
paste a provider token into a password prompt or make it a Lua workaround.

## Proposed flow

1. The client connects to the approved TLS endpoint. Before ordinary GMCP
   dispatch the Rust session handler consumes a private, versioned capability
   and an opaque challenge for this connection. Match the game against trusted
   configuration containing the issuer, client ID, audience, scopes and exchange
   origin. Server messages, scripts and imported profiles cannot select a new
   token destination. Show the game and issuer before opening a browser.
2. On explicit player action, Rust starts one short-lived attempt. Bind a
   dedicated ephemeral loopback listener on an IP literal, register the exact
   callback path, and generate independent random state, nonce and PKCE verifier.
   Open the system browser for authorization code flow with S256 PKCE and
   `openid`. Ship no client secret. Do not reuse the console listener, WebView
   or MCP. See [RFC 8252](https://www.rfc-editor.org/rfc/rfc8252.html) and
   [RFC 9700](https://www.rfc-editor.org/rfc/rfc9700.html).
3. Require the expected loopback host, port, path, current attempt and state.
   Reject duplicate parameters and unsolicited callbacks. Accept one matching
   response, close the listener and return a static no-store completion page
   with no external content. Exchange the code in Rust using the original
   redirect URI and verifier. Use an established OIDC library with pinned issuer,
   HTTPS discovery, trusted keys, allowed algorithms, signature, issuer,
   audience, authorized party where applicable, expiry and nonce checks.
   Follow [OpenID Connect Core, ID token validation](https://openid.net/specs/openid-connect-core-1_0.html#IDTokenValidation).
4. Send only the game-scoped access token and challenge to the approved HTTPS
   exchange endpoint. Refuse redirects. The game validates the token, scope,
   audience, issuer and identity using its provider contract. Keep ID tokens
   out of the game protocol. Issue a random, single-use ticket scoped to the
   account, game and live connection, with a proposed 30-second maximum life.
5. Return the ticket on that same TLS connection in a reserved private frame.
   The server consumes it atomically and confirms success on that connection.
   Only then enter the ordinary logged-in state. On cancel, timeout, profile
   switch, reconnect or disconnect, invalidate the attempt and discard late
   responses. Start a fresh attempt on retry. Never retry a spent ticket.

## Client boundaries

- Keep the state machine in Rust. Limit UI messages to start, cancel and coarse
  status. A browser return means “Finishing sign-in” until the game confirms.
  Expose no raw provider responses, callback URLs or token-bearing errors.
- Route private frames in `crates/mud-client/src/lib.rs` before Lua JSON
  dispatch. Use a dedicated transport write outside command echo, aliases,
  triggers, send events and history. Reject script attempts to send reserved
  login frames. Review raw capture separately in `capture/privacy.rs` since
  recording can occur before dispatch. Treat `auth.rs` redaction as a backup.
- Keep codes, verifier, tokens, nonce, challenge and ticket in memory for the
  attempt only. Request no offline access. Exclude secrets from command-line
  arguments, profile exports, portable data, snapshots, replay, diagnostics,
  MCP and crash reports. Discard them on all exit paths. Browser SSO may
  persist independently. Explain this on shared machines.
- Defer remembered login, nonlocal browser sessions, SSH and terminal login.
  A loopback callback on another machine cannot reach the client. Evaluate
  [device authorization](https://www.rfc-editor.org/rfc/rfc8628.html) only
  for providers that support it and after reviewing phishing risks.

## Delivery and acceptance

1. **Contract and mock game.** Write fixtures for capability, challenge,
   denial, expiry, redemption and cancellation. Prove that absent support,
   plain Telnet and unrelated GMCP messages preserve existing behavior.
2. **Local prototype.** Use a mock issuer, exchange service and two simultaneous
   TLS game sessions. Test wrong issuer, audience, nonce, state and signature,
   expired codes, duplicate callbacks, exchanged tickets on the wrong session,
   second redemption, browser cancellation, disconnection and late completion.
3. **Privacy gate.** Use unique synthetic markers for every secret. Split
   frames across reads and test malformed messages. Check Lua events, GMCP
   tables, console and history, logs, recordings, exported profiles, MCP,
   portable folders and debug output for those markers on success and failure.
4. **Opt-in pilot.** Register the real client with the operator. Test Windows
   browser launch, account linking, character selection, cancellation, logout,
   reconnect and two profiles in parallel. Enable only the tested endpoint
   after operator approval. Roll back by disabling the capability and retaining
   normal login.

## What exists now

A local test has run this flow with a test provider and a stand-in game. No
game offers it yet, and no build of M\*st shows the action.

M*st reserves Mist.OIDC and its submodules. Incoming frames bypass Lua
decoding and events, and sendGMCP rejects those names. Only run trusted
scripts, since raw socket access remains available through sendSocket.
The browser privacy test in ui/login-privacy-test.mjs checks synthetic
login data against history, transcripts and replays.

Passkey support depends on the identity provider and the credential's
[WebAuthn relying party ID](https://www.w3.org/TR/webauthn-3/#rp-id). A
provider cannot import passkeys made for another site.

Tsunami's [passkey sign-in](passkey.md) works today and does not use OpenID
Connect.
