# Changes

## 0.7.5 (January 2027)

- [Discord status](docs/discord.md): while you play, Discord shows M\*st and how long you have been connected, and what
  the game shares, such as its name. This is on by default, and a note tells you the first time. To turn it off or to show
  only M\*st, go to **Preferences → Privacy and sharing**. Your choice counts for all your games.
- Notes are now saved while you are not connected to the game. Before, what you wrote then was only saved after you
  connected again. If a save gets no answer, M\*st tries again by itself.
- [Fonts inside a package](docs/format.md#fonts-and-borders) now work, as in Mudlet.
- M\*st in the browser, on your own server: the page loads faster when many players open it at the same time.
- Files: a path that you type while the first folder is still loading no longer ends up behind the name of that folder.
  When a script opens a text again while it is being saved, the window says that your changes are kept.

## 0.7.4 (January 2027)

- [Files](docs/files.md): a game can let you look through its folders and edit its files, in a window with tabs, colors
  and line numbers. File names in the game's text open with a click. It works with any game that adds it:
  [the messages are described for game makers](docs/game-editing.md).
- Backspace now edits the command line without a click on it first, like typing already did.
- Script editor: new lines are indented for you, and `end` moves back to its block. Name suggestions open in a
  list beside the cursor, cover every function of the client, and Tab inserts one.
- Texts that a script opens have moved from the notepad to the Files window. One named like `heal.lua` gets the same
  colors, indentation and suggestions.
- Closing a game with changes in Files that are not saved now asks first.
- Linux: Ctrl+Z undoes what you wrote in a text field of a game window, and Ctrl+Shift+Z or Ctrl+Y does it again.
- `--oidc`: when signing in fails, the page says what the sign-in service refused. `MIST_BEHIND_PROXY` can be the
  number of web servers in front of Mist.

## 0.7.3 (January 2027)

- Android: the app now tells you when there is a new version and can install it. It asks GitHub at most once a day.
  Under **My games → Updates** you can turn that off, or let updates install by themselves. This
  works for updates after 0.7.3, so install this one yourself.
- M\*st uses less of the processor while nothing happens in a game.

## 0.7.2 (January 2027)

- Pressing Escape twice in the script editor, Highlights or Variables no longer closes it without asking. Until now
  that could lose changes you had not saved.
- [Output review](docs/scroll.md#bookmark-lines-in-output-review): each button shows its key, buttons that belong
  together stand together, and lines have the colors of the console. A small window shows one row of buttons.
- Every panel now follows the theme. In the light theme the map, the atlas, Highlights, the notepad, Room data and
  the recording window were partly dark, or had text that was hard to read. A map label too pale for a
  white map is shown dark, and so are pale exit lines and paths.
- In the dark theme every panel, the script editor and the Package Manager now have the dark grey of Preferences.
  Some were blue-green and some a lighter grey. Transcripts and the sign-in questions match the connection manager.
- In the light theme a command you send is dark text on the normal background, not olive on a black box. Colors you
  or a script picked stay.
- **My games** shows the badge of a listed game, until you give the game a picture of your own.
- Ctrl+Tab and Ctrl+Shift+Tab switch between the games in a window. Scripts can no longer use these keys there.
- You can install packages of up to 2 GiB, or 4 GiB unpacked. The limit was 768 MiB, and still is
  in the browser version.
- Notepad: 0.7.1 could mix up or delete words in a note with signs in a row, such as `____` or `*****`. Fixed.
- Notepad: words could also be lost if you wrote while a note opened, closed the window during a save, or wrote with
  a phone's or Japanese keyboard over a selection of several lines. A text that a script opened could show, and
  save, the words of another tab. All fixed.
- Notepad: Ctrl+A also copies the Markdown signs at the start of a note, and a note file that M\*st cannot read is set
  aside only once.
- Notepad: the formatting help is always the **Aa** button, and Find is always the magnifying glass.

## 0.7.1 (December 2026)

- [Notepad](docs/notepad.md) with tabs: keep several notes for a game, name, sort and search them,
  and save or open them as Markdown files. Your note from before is the first tab. A deleted note can be brought back.
- Notes are formatted while you write: headings, lists with boxes to tick, tables, bold, links and code. The Markdown
  signs show only where your cursor is, and **Formatting** lists them.
- Android: saving a file works, for notes, highlights and packages you make.
- Packages can open a text in the notepad for you to edit, and get it back when you save.
- M\*st uses much less of the processor while nothing happens in a game: about a third of 0.7.0 with the connection
  manager open, about half in a single window.
- A game that opens or ends while you work in another program no longer takes the keyboard away from it.
- [Explore](docs/packages.md#community-packages) in the Package Manager shows Mudlet's current list of packages. M\*st
  asks for it once a day at most, and only when you open Explore. New and changed packages are marked "Not tested with M\*st".
- **Find games** keeps the lists from MUIndex for an hour, so player counts can be up to an hour old there.
- Scripts have more access to debugging tools: `debug.getinfo` now works on functions, as in Mudlet.

## 0.7.0 (December 2026)

- **Find games**, a tab beside **My games**: games whose owners [asked to be listed](games/README.md), with their
  badge, description and address. Mark favorites to keep them at the top. The first two are Procedural Realms and Tsunami.
  Below them are hundreds more from [MUIndex](https://mu-index.com) (CC BY 4.0). Player counts come from there too.
  Sites with the browser version show the first kind only, and only if the host [turns that on](server/README.md#games-listed-with-mst).
- [Android](mobile/android/README.md#games): **Find games** has both kinds, with a search. Each game has its own page, where you play
  it, add it, or save a login if you want one. **Import from MUSHclient** takes the name, address and port from a world file.
- [Color vision](docs/color-vision.md): M*st can shift colors you mix up, red and green or blue and yellow, in the
  console, the chat panel, the map and the bars. It is off until you choose it under **Preferences → Appearance →
  Color vision**. Scripts, logs and copied text keep the colors of the game. Packages can ask for matching colors.
- [Screen reader mode](docs/screen-reader.md): turn it on in the connection manager or the Android
  app, or press **Alt+Shift+R** in a game. Keys then repeat the last ten lines
  and read your room, health and gauges, F7 opens the game's text as a text field, and rows of signs and repeated
  prompts are left out. Choose what is read under **Preferences → Accessibility**.
- For screen readers without that mode too: questions such as "Name?" are read before you answer, a password field
  is called one, lost connections are announced, and quick text no longer replaces what was not read yet.
- While the icon toolbar shows, the menu bar no longer repeats its **Map** and **Console only** buttons.
- The icon toolbar is shorter. **Packages** and **Find an action** (Ctrl+K) are in the Toolbox menu, **Errors** is in the Log menu, and **Record log** is there and beside the command line.
- After a click in Preferences or another dialog you can type a command again without clicking the command line first.
- With NVDA, the arrow keys work in the menus after F10, and letters are read again after a password instead of "star".
- The portable version opens web pages in your own browser with your bookmarks and logins, not in a new empty profile.
- Android: with the phone on its side, the menus make room for the text of the game while the keyboard is open.
- Screen readers say the name of the program as "Mist" in window titles and on hosted pages, and read the tour for new players.

## 0.6.4 (December 2026)

- [Chat panel](docs/chat-panel.md): games that send chat separately (GMCP) get a window with tabs for channels,
  tells and say. It uses your console colors, and closes itself when a script handles chat. Choose colors or turn
  it off under **Preferences → Appearance → Chat panel**.
- Script windows have grey title bars like the menu instead of teal ones.
- Text in chat windows and other mini consoles uses their whole width. M*st assumed how wide a character is,
  so with narrower fonts such as Consolas lines ended early.
- Middle click scrolls the panel under the pointer to its newest line. Choose another click or turn it off under
  **Preferences → Shortcuts**.
- Portable version: when **Check for updates** finds a release, **Apply update and restart now** installs it and
  restarts M*st. If games are open in tabs it asks before closing them.
- **Retry dropped connections** waits 5 seconds before each of the first three tries, not 1, 2 and 4.
- It now stays disconnected only after a command to leave, such as `quit`, `logout` or `exit`. Any line within two
  seconds used to count, so a game that crashed in a fight was not tried again. Games that take up to a minute
  to let you go work too.
- M*st uses about half as much processor time while nothing happens.
- Fonts installed for a profile now show. Text stayed in the default font.
- The notice that a script is busy goes away when a script started by a timer ends. It could stay until something
  else happened.
- Linux: if the system keyring refuses to remove the login you replaced, M*st still uses the new one.

## 0.6.3 (December 2026)

- Windows: long bursts of text take about a third less time. Windows ran the part of M*st that reads the game on
  its slow power-saving cores, and handed it the text in small pieces.
- A window that retries dropped connections stays disconnected when the game closes within two seconds of a
  line you sent, such as `quit`. It used to connect again, and an SSH key then logged you back in.
  Android always retries, so there you could not log out.
- SSH: a connection that breaks now says "Connection lost". It used to look as if the game had closed it.
- Android: SSH games have an [SSH subsystem](mobile/android/README.md#games) setting.
- An emoji button beside **Send**, with search. It only shows for games whose text can carry emoji (UTF-8 or GB18030).
- Linux: M*st can [save passwords](desktop/README.md#saved-passwords) for games and proxies, in the system
  keyring such as GNOME Keyring or KWallet.
- Android: M*st can [save the login](mobile/android/README.md#games) of a Telnet or TLS game, encrypted on the device.
- Android: moving to a new phone no longer copies your SSH keys.
- Linux and Android: a script can no longer read the memory of M*st, which can hold passwords.
- The pages for players use plainer language, and several mistakes in them are fixed.

## 0.6.2 (December 2026)

- Portable version: old versions no longer pile up. After an update M*st keeps the current
  version and the three before it, and removes the rest. **Updates** shows how much space they use,
  with a button to remove them now and a switch to keep them all.
- Portable version: **Roll back** works more than once, one version at a time.
- New text from the game shows sooner, and long bursts of text and many triggers take less time.
  The end of a burst no longer waits for its turn on the screen.
- M*st uses less memory after long or colourful text. The console loads 200 rows at a time, not 400, as
  you scroll up.
- Windows: a window that opens no longer takes the keyboard from another program you have gone on to.
- Games side by side: [drag the gap between them](desktop/README.md#profile-tabs) to change their sizes.
  Double-click it for even sizes. M*st remembers them.
- A package whose patterns take far too much memory is refused. Before, a tiny one could freeze M*st while
  you only looked at it.
- Portable version: an update whose last step fails, for example on a full disk, is tried again. It used to
  be skipped until the next release. This part is in the `mist` program itself, which
  [updates do not replace](docs/portable.md#signed-updates).
- Uninstalling a package named `AdjustableContainer`, `AdjustableTabWindow` or `speech` no longer deletes the
  saved windows or speech files of other scripts.

## 0.6.1 (December 2026)

- Browser version: a game that the site lists with `tls` is no longer called "Unencrypted Telnet".
  "Always install from this game" works there too; it used to ask every time.
- When a game's package is updated, the console says from which version to which.

## 0.6.0 (December 2026)

- [Passkey sign-in](docs/passkey.md) works for any game that has a sign-in site for it.
  Enter the site's address on the connection page, or use `--passkey` in a terminal. It
  used to work only for Tsunami, which still needs no address.
- The [server for the browser version](docs/passkey-gateway.md) can be that sign-in site, with
  the same `passkey` setting in `games.json`.
- Game operators can test [OpenID Connect sign-in](docs/oidc.md) with `--oidc`. No game
  offers it yet.
- The connection manager, the tab bar and all games have [one theme](docs/preferences.md#interface-theme).
  Change it in either place and the others follow at once. The first start takes over the
  mode saved in the game you played last.
- The releases now have an [Android app](mobile/android/README.md). It is new and less tested
  than the others.
- Give a saved game [your own picture and colour](desktop/README.md#picture-and-colour) under
  **Options → Session**. The picture can be an icon or fill the game's tile.
- SSH works in a new portable folder on Windows. It used to stop with "an absolute host
  configuration directory is required" until Windows had made its own folders there.
- The path of an SSH private key can be pasted with the quotes that "Copy as path" adds. If the
  key cannot be read, the error now says so.
- With one game open in several pages of different sizes, its windows fit the page you use.
  Docked windows used to be cut off in the smaller page.
- Browser version, for servers that list several games: the website of one game can no longer
  use a player's passkey to sign in at another. A game's website must now be on the passkey's own
  [domain](docs/browser.md#passkey-login).
- Browser version: a game can no longer use up the server's memory, for example with endless
  questions or with tiny messages to a player who does not read them.

## 0.5.1 (December 2026)

- Scripts can copy game data that contains lists with `table.deepcopy`. It used to stop
  with "bad argument #2 to 'set'".
- The map draws the [player marker](docs/views.md#player-marker) that a map or script
  chose: a red ring, a yellow and blue ring, or your own colours and sizes.
- Scripts can put the map [inside their own window](docs/embedded-map.md) with `createMapper`,
  and `openMapWidget` opens a [map window](docs/embedded-map.md#the-map-window) that you
  can move, dock and close. Neither used to show a map.
- The area map shows room colours when zoomed far out. Outlines used to cover them.
- When a script uninstalls a package, [its folder](docs/runtime-packages.md#the-package-folder)
  goes too, with the files its scripts saved there. Folders that held other files first stay.
- Each tab has a dot that is green while the game is connected, and a number that counts
  new output while you are on another tab. The button beside the tabs shows how many
  other games have something unread.
- Docks keep the size you gave them after a reload and a restart.
- `setPackageInfo` writes the package's `config.lua`, as Mudlet does.

## 0.5.0 (December 2026)

The first public version. It is a preview: 1.0 waits for a checked list of games to
choose from.

- Runs on 64-bit Windows and Linux, in a desktop window or a terminal.
- Has a [Windows Setup](docs/windows.md) that needs no administrator rights. The ZIP
  still runs without installing.
- Connects over Telnet, TLS and SSH, also [through a proxy](docs/terminal.md#proxy).
- Explains why a game's certificate is not accepted and lets you
  [trust it for that game](docs/terminal.md#when-the-certificate-is-not-accepted).
- Runs Mudlet scripts and packages with Lua 5.1. [PORTING.md](PORTING.md) lists
  what is missing or different.
- Has a map with route previews and walking,
  [extra map views](docs/views.md#secondary-map-views) that float or dock, in 2D or 3D, and an editor for triggers, aliases,
  timers, keys and buttons.
- Imports [highlight colours](docs/highlights.md#mudlet-highlights) from MUSHclient worlds and Mudlet
  packages or profiles.
- Leaves out [empty trigger patterns](docs/automation-editor.md), as Mudlet does, and
  marks them in the editor.
- Keeps a package uninstalled when a [script removes it](docs/runtime-packages.md#uninstall-and-reload).
  You can enable it again in the Package Manager.
- Has a [container image](server/README.md#run-it-with-docker) for hosting the browser
  version for your own game.
- Tries again when Windows says a file is in use while it saves.
- Opens a game even if its rules file or package list is damaged, says which file it is and
  [keeps a copy](docs/backup.md#a-damaged-file).
- Can open a game in [safe start](docs/automation-editor.md#safe-start), without your scripts and
  packages, so you can repair one that breaks or freezes it.
- Keeps [dated copies](docs/backup.md#go-back-to-earlier-rules) of your rules and package list,
  and can restore one under **Toolbox → Backups**.
- Can [test a trigger on a recording](docs/automation-editor.md#test-a-trigger-on-a-recording)
  before you save it, and shows which lines it matches.
- Ends a stuck script with [Emergency stop](docs/automation-editor.md#emergency-stop),
  without closing the game. If one script is the cause, a bar names it and can
  [stop only that one](docs/automation-editor.md#stop-one-script). If a script cannot be
  stopped, a second Emergency stop or closing the game
  [ends M\*st for that game](docs/automation-editor.md#if-a-script-does-not-stop).
- Shows the [tab strip](desktop/README.md#profile-tabs) only when a window has two or more
  tabs. **Games → Connections…** opens another profile.
- Has one connection button on the toolbar and in the Games menu: Disconnect while connected,
  Reconnect when the connection is gone.
- Lets scripts restyle the 3D map and draw markers and paths on it. See the
  [functions only M\*st has](docs/api.md#only-in-mst).
- Lists an error in a `doSpeedWalk` script under **Log → Show errors**.
- Shows, changes and saves the [variables](docs/variables.md) your scripts hold.
- Shows what a game connection is using, and what to change when SSH opens the plain
  shell, under [Help → Connection health](docs/troubleshooting.md).
- Keeps trying for about 15 minutes when a game restarts, and stays open when a game
  sends [data that cannot be read](docs/telnet.md#failed-connections).
- Counts down to the [next try](docs/terminal.md#reconnect) after a lost connection, with
  **Try now** and **Stop trying**, and tells you when the game is back.
- Asks before it installs a [package that a game offers](docs/game-packages.md), and
  can make packages from your own rules. Before anything runs, it shows the package's real
  name and says if it replaces one you have, even a disabled one.
- Shows the command of a [link in a script's label](docs/html.md#clickable-text-inside-a-label)
  before you click it. Scripts can use `escapeHtml` for text from the game.
- Can move script windows and map views to
  [windows of their own](docs/user-windows.md#move-a-window-out-of-the-game), for example on a second monitor.
- Opens games in tabs, with up to four [side by side](desktop/README.md) in one window. Each game can
  have a window of its own instead.
- Keeps the newest output in view below while you [read back](docs/scroll.md).
- Can open chosen games when it starts, and open `telnet://` links from websites if
  you [turn that on](desktop/README.md).
- Can give an [AI assistant](docs/mcp.md) access to a game. Choose Claude Code, Claude Desktop,
  Codex or another one in Preferences and copy one command.
- Can save a game's password in the Windows Credential Manager.
- Can install later versions from GitHub after checking their signature.
- A [browser version](docs/browser.md) that a game can host for its players, and
  an [Android version](mobile/android/README.md). Both are new and less tested.
- There is no built-in game list. You enter the address of your game.
