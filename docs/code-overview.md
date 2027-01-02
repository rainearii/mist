# How the code is organized

Start here before you change something. [CONTRIBUTING.md](../CONTRIBUTING.md) has the
rules for a pull request and [testing.md](testing.md) shows how to run the checks.

## From the socket to the screen

1. `mud-client/src/transport.rs` opens the connection: TCP, TLS or SSH.
2. `mud-net` separates Telnet commands, GMCP and MSDP from the text and unpacks
   compressed data. It has no sockets, so tests feed it bytes.
3. `Session` in `mud-client/src/lib.rs` ties one connection to one Lua profile. It
   sends text to the console and protocol data to scripts.
4. `mud-core` parses colors and MXP, stores the lines and matches triggers.
5. `mud-lua` runs the scripts. Their calls change the console, widgets and map in memory.
6. `mud-client/src/screen.rs` turns that into display data. `bridge.rs` serves it to the
   page on a private local port.
7. `ui/app.ts` draws it. Typed commands and clicks go back through `bridge.rs`.

In a terminal, `mud-client/src/terminal/editor.rs` handles typing and the text is printed
directly. In the browser version, `web.rs` replaces the local port and the
network code.

**Only the main thread uses Lua and the session.** Downloads, HTTP requests and page
commands run elsewhere and send their results to it.

## Folders

| Folder | Contents |
|---|---|
| `crates/mud-core` | text buffer, parser, consoles, encodings, trigger matching, map data and pathfinding. No window and no Lua |
| `crates/mud-net` | Telnet, MCCP, MSDP and MSSP |
| `crates/mud-lua` | the Lua functions that scripts call. Mudlet's own Lua files are in `vendor/mudlet-lua` |
| `crates/mud-package` | reads Mudlet packages and XML without running their scripts |
| `crates/mud-client` | the `mist-client` program: connections, session, packages, replay, MCP and the local page server |
| `crates/mud-portable` | the `mist` program in the download: starts the right version, updates and rolls back |
| `crates/mud-feed` | reads a signed list of releases and downloads the programs in it, for `mist` and the Android app |
| `desktop/` | the connection manager and game windows (Tauri). It is a separate Cargo workspace |
| `ui/` | the game console in TypeScript, and its browser tests |
| `web/` | the page and worker of the [browser version](browser.md) |
| `server/` | the small server for [hosting it](../server/README.md) |
| `mobile/android/` | the [Android app](../mobile/android/README.md) |
| `tools/` | packaging, licence notices, coverage reports and test runners |
| `results/` | recorded results of Mudlet's own tests |
| `games/` | [listings](../games/README.md) sent in by game owners |
| `examples/` | a sample package, `arithmetic.xml` |
| `brand/` | icon |

`ui/dist` is generated from `ui/*.ts` and checked in, so building the client does
not need Node. The files in `web/`, `server/` and `desktop/launcher/` are not
generated.

## Where to change something

| To change | Look in |
|---|---|
| a Lua function | `crates/mud-lua/src`: `console.rs`, `automation.rs`, `mapper.rs`, `geyser.rs` or `profile.rs` |
| how game text looks | `crates/mud-core/src/parser.rs`, `sgr.rs`, `mxp.rs` |
| triggers, aliases and timers | `crates/mud-core/src/automation.rs` for matching, `automation/index.rs` for which triggers a line can match, `crates/mud-lua/src/automation` for scripts |
| map files and routes | `crates/mud-core/src/map` |
| map drawing | `ui/atlas.ts`, `ui/map3d.ts`, `ui/terrain.ts` |
| labels, gauges and other widgets | `crates/mud-lua/src/geyser`, `ui/widgets.ts` |
| windows moved out of the game | `ui/own-window.ts`, `desktop/src/own_windows.rs`, `crates/mud-lua/src/geyser/own_windows.rs` |
| reconnecting and its countdown | `crates/mud-client/src/attempts.rs`, `startup_idle.rs` for the wait, `attention.rs` for the alert, `ui/retry.ts` |
| stopping scripts, all or one | `crates/mud-lua/src/interrupt.rs`, `automation/stuck.rs` for which one, `crates/mud-client/src/stuck.rs`, `ui/stuck.ts` |
| profile tabs below the toolbar | `ui/tab-gap.ts` leaves the room and reports it, `desktop/src/launcher/tab_gap.rs` and `tab_views.rs` put the strip there and cut open menus out of it |
| settings in the game window | `crates/mud-client/src/preferences.rs`, `ui/preferences.ts` |
| the variables window | `crates/mud-client/src/variables.rs`, `variables/saved.rs` for `SavedVariables.lua`, `ui/variables.ts` |
| the package manager | `crates/mud-client/src/package_manager.rs`, `ui/package-manager.ts` |
| packages offered by a game | `crates/mud-lua/src/package_offer.rs` reads the message, `crates/mud-client/src/offers.rs` asks and installs, `ui/package-offer.ts` |
| maps offered by a game | `package_offer.rs` as above, `crates/mud-client/src/offers/maps.rs`, `crates/mud-lua/src/mapper/offered.rs`, `ui/map-offer.ts` |
| the Discord status | `crates/mud-client/src/discord.rs`, `discord/ipc.rs` talks to Discord, `discord_data.rs` reads the game's messages, `ui/discord-note.ts` |
| Make a package | `crates/mud-client/src/package_export.rs`, `ui/package-maker.ts` |
| TLS, SSH and trusted hosts | `crates/mud-client/src/transport.rs`, `ssh_pins.rs`, `certificates.rs` |
| proxies | `crates/mud-client/src/proxy.rs`, `desktop/src/launcher/proxy.rs` |
| saved passwords | `crates/mud-client/src/saved_login.rs`, `keyring.rs` on Linux, `auto_login.rs` |
| safe start | `Automation::halted` in `crates/mud-lua/src/automation.rs`, `prepare_session` in `crates/mud-client/src/main.rs`, `ui/safe-start.ts` |
| testing a trigger on a recording | `crates/mud-client/src/edit_automation/recording.rs`, `crates/mud-lua/src/automation/probe.rs`, `recordingTest` in `desktop/launcher/automation.js` |
| dated backups | `crates/mud-client/src/backups.rs`, `ui/backups.ts` |
| the connection manager | `desktop/src/launcher.rs`, `desktop/launcher/launcher.js` |
| Find games | `games/` and `tools/check_games.py` for the listings, `desktop/src/launcher/listings.rs` and `desktop/launcher/find-games.js`, on Android `Listing.java` and `MuIndex.java` |
| screen reader mode | `ui/speak.ts`, `crates/mud-client/src/reader.rs`, `shared_reader.rs` for the one choice for all games, `desktop/src/launcher/reader.rs` |
| color vision | `ui/color-vision.ts` |
| web pages opened from the portable version | `crates/mud-client/src/user_environment.rs`, `browser.rs` |
| tabs in the desktop window | `desktop/src/launcher/tabs.rs`, `desktop/launcher/tabs.js` |
| games side by side and the gaps between them | `desktop/src/launcher/tab_panes.rs` for the sizes, `tab_views.rs`, `desktop/launcher/tabs.js` |
| updates | `crates/mud-feed`, `crates/mud-portable/src/update.rs`, `crates/mud-client/src/app_update.rs` and `Updates.java` for Android, `desktop/src/launcher/old_versions.rs` for removing old versions |

## Rules that hold everywhere

- A script must behave as it does in Mudlet. Write differences down in
  [PORTING.md](../PORTING.md). Comments name the Mudlet function a piece was ported from.
- Passwords never reach Lua, history, logs or recordings. While the game hides
  input, commands skip all of them.
- Ordinary process calls from scripts work only when the player used
  `--allow-spawn`. This does not stop hostile Lua; see
  [Trusting scripts](security-differences.md#trusting-scripts).
  Packages that a game offers are downloaded only after the player agrees. Lua,
  packages and assistants cannot answer for the player.
- Data from a game, a package or a map file is untrusted. Its readers have size limits.
