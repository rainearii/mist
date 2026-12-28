# Sign in with a passkey

Some games let you sign in with a passkey instead of a password. You complete the
sign-in in your browser, and M\*st then opens the game. It needs three things:

- The game has a sign-in site for this. Ask the game's operator for its address.
  Tsunami needs no address.
- You already added a passkey on the game's website.
- M\*st connects to the game over TLS.

A password or an SSH key still works as before. Operators can read
[how to offer it](passkey-gateway.md).

## Set it up

1. On the connection page, choose **TLS** and set **Sign in** to **Browser passkey**.
2. Enter the game's **Sign-in site**, for example `https://play.game.example/`. It must be
   an `https` address. For Tsunami M\*st knows it and does not ask.
3. Press **Connect**. Your browser opens a page on the sign-in site with the game's
   name. Tsunami has its own page, which can look different.
4. Check the address and the name, press **Sign in with a passkey** and use your passkey.
5. Return to M\*st. You should not need a password. Close the browser tab.

You have 90 seconds for this. The profile remembers the choice and the address,
and it also works in tabs. If you change the game's host or port, enter the site again.

Only use an address that you got from the game's operator. The whole game goes
through that site, so its operator can read what you type and what the game sends.
A game or a script cannot change the address. If your browser ends up signing in at another
site, M\*st stops and says so.

In a terminal:

    mist-client game.example 4000 --tls --passkey https://play.game.example/
    mist-client tsunami.thebigwave.net 8023 --tls --tsunami-passkey

## Reconnect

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
- It does not work with SSH, a [proxy](terminal.md#proxy) or a saved password.
- Scripts cannot move the session to another server.
- The game connection goes through the sign-in site, so that address must be
  reachable. M\*st checks its certificate. For Tsunami it is `client.thebigwave.net`
  on port 443.
- Exact prompt timing (Telnet GA) is not available this way. Use a direct TLS or
  SSH connection if a script needs it.
- Keep the address of the sign-in page private. Browser history and other
  programs on the computer may see it. Someone who has it while you sign in could sign you
  in to their account instead of yours. They cannot get into your account with it.

The sign-in itself stays out of recordings, Lua and MCP. M\*st starts your
scripts only after the game accepts the sign-in.

A player has signed in to Tsunami this way. For other games it is tested only on
one computer, with a stand-in game and website.
