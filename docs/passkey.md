# Sign in to Tsunami with a passkey

This works with Tsunami over TLS, using a passkey you already added on its
website. Set **Sign in** to **Browser passkey** on the connection page. The
profile remembers the choice, and it also works in tabs. In a terminal, use
`mist-client tsunami.thebigwave.net 8023 --tls --tsunami-passkey`.

M\*st opens `https://client.thebigwave.net` in your browser. Complete the
prompt there, then return to M\*st. You should not need a password. Close the
browser tab when you are done.

After a timeout, refusal or disconnect, press **Alt+R** or type `/reconnect`
to open the browser again. Only you can do this. Scripts and `--reconnect`
never open the browser.

## Choose a browser

On Windows, check **Choose a browser for this sign-in** before **Connect** and
pick the program, for example `floorp.exe`. It must be on a local drive. M\*st
does not save the choice or change your default browser. Reconnecting in the
same window uses that browser again. The browser decides which of its profiles
opens the page.

Portable M\*st uses your normal browser with its usual profile and passkey
extensions. The browser keeps its own history outside the portable folder.

## Limits

- The text encoding must be UTF-8.
- The game connection goes through `client.thebigwave.net` on port 443, so that
  address must be reachable. M\*st checks its certificate.
- Exact prompt timing (Telnet GA) is not available this way. Use a direct TLS or
  SSH connection if a script needs it.
- Keep the address of the sign-in page private. Browser history and other
  programs on the computer may see it.

The sign-in itself stays out of recordings, Lua and MCP. M\*st starts your
scripts only after the game accepts the sign-in.
