# Porting notes

Source: Mudlet `development` at commit e78d575 (15-DEC-2026). Each Rust file
names the Mudlet file it comes from in its header.

## Ported

| Mudlet | Here | Notes |
| --- | --- | --- |
| `TBuffer.h` `TChar`, attribute flags | `mud-core/src/tchar.rs` | Flag values are Mudlet's, so the numbers Lua sees stay the same. |
| `TBuffer::decodeSGR` | `mud-core/src/sgr.rs` | Semicolon and colon forms, 16/256/true colour, underline styles, alternate fonts. |
| `TBuffer` line store and editing (append, insert, replace, copy/cut/paste, delete, shrink, apply attribute/colour/link, find, move cursor) | `mud-core/src/buffer.rs` | |
| `TBuffer::translateToPlainText`, `parseChunk`, `commitLine` | `mud-core/src/parser.rs` | CSI, OSC and string sequences split over packets, flush marker, prompt lines, text encodings. |
| `fitsUnwrapped`, `TBuffer::getWrapInfo`, `wrapLine` | `mud-core/src/wrap.rs` | Indent, hanging indent, wrap gap. |
| `TBuffer::bufferToHtml` | `mud-core/src/html.rs` | The caller formats the timestamp. |
| `TRoom` data, exit stubs, locks, weights, doors, custom lines | `mud-core/src/map/room.rs` | |
| `TArea` room set, span, per-level and position indexes, area exits, labels | `mud-core/src/map/area.rs` | |
| `TRoomDB` rooms, entrance map, areas, area names, area nesting, room hashes; `TRoom::setArea`, `setSpecialExit`, `TMap::setExit` | `mud-core/src/map/room_db.rs` | |
| Direction codes and names, `TMap` zoom and area-name constants | `mud-core/src/map/mod.rs` | |
| `TMap` map user data, custom environment colours, player room, `mapClear`, `setRoomArea`, `connectExitStubBy*` | `mud-core/src/map/tmap.rs` | Room and area edits, route cleanup and mapper events are shared with `room_db.rs`, `path.rs` and the Lua mapper. See "Map files" below. |
| Binary map file (`TMap::serialize`, `TMap::restore`, `TRoom`/`TArea`/`TMapLabel` stream code), versions 17 to 20; `Host::loadMapFile`, `Host::saveMapFile` | `mud-core/src/map/file.rs`, `qdatastream.rs` | Checked on 233 files written by Mudlet: all load without repairs and save again at the same size. See "Map files" below. |
| Lua argument checks (`getVerifiedInt/String/Bool`, `dirToNumber`, `dirToString`), `warnArgumentValue` | `mud-lua/src/args.rs`, `mud-lua/src/lib.rs` | Message texts are Mudlet's. |
| JSON map file, format 1.000 (`TMap::writeJsonMapFile`, `readJsonMapFile`, `TRoom`/`TArea`/`TMapLabel` `writeJson*`/`readJson*`) | `mud-core/src/map/json.rs` | Checked on the same 233 maps: each one written as JSON, read back and saved as binary gives the bytes of the original, apart from what the format drops (below). |
| Pathfinding (`TMap::initGraph`, `findPath`, `gotoRoom`, `TAstar.h`) | `mud-core/src/map/path.rs` | Costs checked against an exhaustive search on a random grid and on real maps. |
| 157 mapper functions of `TLuaInterpreterMapper.cpp` (list: `mud_lua::mapper::function_names()`) | `mud-lua/src/mapper.rs` | Covers all 30 mapper names in the UI package test list. See [map audit and PNG export](docs/export.md). |
| Console text, window state, borders and fonts (`TConsoleModel`, `TLuaInterpreterUI`), 124 Lua functions | `mud-core/src/console.rs`, `mud-lua/src/console.rs` | See "Console text" below. |
| Commands and GMCP (`Host::send`, `TLuaInterpreter`, `TLuaInterpreterNetworking`), 3 Lua functions | `mud-lua/src/automation.rs` | See "Outgoing commands, GMCP, ATCP and MSDP" below. |
| Triggers, aliases, timers, events (`TTrigger`, `TAlias`, `TTimer`, their `*Unit` classes, `TEvent`), 75 names in the automation function list | `mud-core/src/automation.rs`, `mud-lua/src/automation.rs` | Own design, not a translation. See "Triggers, aliases, timers, events" below. |
| Profile, packages, settings and connection information (`TLuaInterpreter`, `TLuaInterpreterNetworking`, `Host`, `MudletMedia`) | `mud-lua/src/profile.rs`, `config.rs`, `automation.rs` | See "Profile and settings" below. |
| Mudlet Lua library | `mud-lua/vendor/mudlet-lua/lua` | Import of `src/mudlet-lua/lua` at `e78d575`, unchanged except for the lines named in "Lua library and Geyser" below, which also lists the parts loaded. |
| Telnet and MCCP2 (`cTelnet`) | `mud-net/src/` | Incremental decoder, option negotiation, decompression and framing. |
| Session and terminal | `mud-client/src/` | Rust host for one profile with TCP, TLS and SSH gateway connections. |
| Incoming GMCP (`cTelnet::setGMCPVariables`, `TLuaInterpreter::parseJSON`) | `mud-lua/src/json.rs` | JSON, table merging and per-level events. |

## Differences from Mudlet

- Line text is UTF-16 (`Vec<u16>`) with one `TChar` per code unit, as in
  Mudlet, so column numbers in the Lua API mean the same thing.
- Line breaks come from the `unicode-linebreak` crate (UAX #14), where Mudlet
  uses `QTextBoundaryFinder` and its own ASCII table. Results can differ at
  unusual punctuation.
- Console wrapping and terminal editing use extended grapheme clusters
  (`unicode-segmentation`) with cell widths that follow Mudlet's
  `getGraphemeWidth`: the first code point decides, and VS16 widens emoji.
  Flags stay two cells wide, where Mudlet counts one. Lua labels use the same measurement as wrapping. See [East Asian width settings](docs/encodings.md#east-asian-character-width)
  for automatic and explicit ambiguous character widths.
- [Legacy encodings](docs/encodings.md) include Mudlet's CP437, CP667,
  CP737, CP869 and MEDIEVIA tables. Other encodings beyond ASCII, Latin-1
  and UTF-8 go through `encoding_rs`.
- The buffer reports a shrink through `TBuffer::take_events` where Mudlet
  raises `sysBufferShrinkEvent` itself.
- Triggers see a new line through the callback of `TBuffer::feed_with`.

- `RoomDB` owns rooms and areas; a change that touches more than one of them
  is a `RoomDB` method (`set_exit`, `set_room_area`, ...), where Mudlet has
  rooms and areas call each other through pointers.
- Where Mudlet calls into `TMap` or raises a Lua event, `RoomDB` sets
  `unsaved` / `graph_needs_update`, queues a `MapEvent` (`take_events`) or an
  error-log line (`take_errors`).
- `RoomDB::add_area_id` refuses ids that can never be looked up (0, below -1).

## Map files

- In a registered Lua profile, successful `loadMap` and `loadJsonMap`
  calls raise `sysMapLoaded`. `deleteMap` raises `sysMapDeleted`.
  Changing a parent or deleting an area that has children raises
  `sysAreaParentChanged(area, oldParent, newParent)` for each moved child.
  Top-level parents are Lua nil. Repeating an unchanged assignment is silent.
  Handlers run synchronously after the edit releases the map, so they can
  read rooms, compute paths or edit the map again. Standalone core users
  drain `RoomDB` events themselves.
- The Lua mapper and desktop mapper use the same room database and route
  graph. A room move updates area membership and boundary exits. Deleting
  rooms retires player, view and route references before an ID can be reused.
  File loads audit the replacement before exposing it to scripts. Mist
  leaves Qt progress dialogs, widget repaint signals and font caches to the
  frontend. These are outside the Lua and core map API.

- A saved file is not byte-identical to Mudlet's: Mudlet writes rooms and
  the members of sets in Qt's hash order, this writes them in ascending
  order. Mudlet reads both.
- Empty strings are written as null `QString`s, which is what Mudlet's
  unset strings are in its files.
- Version 21 is read and written by the code but refused, as in Mudlet
  (`MAX_MAP_VERSION` is 20). Version 17 keeps one profile's player room,
  a limit of that format.
- A room's area comes from the room; the room list stored with each area is
  not used. Room hashes that point at missing rooms are dropped. Labels of
  versions 11 to 13 are dropped when their area is unknown.
- Colours stored as text must be `#rrggbb` / `#aarrggbb`; named, HSL and
  extended colour texts are not understood. Label fonts are kept as the
  description text Qt 5 writes.
- The audit Mudlet runs after a load is ported (`map/room_db/audit.rs`:
  `TMap::audit`, `TRoomDB::auditRooms`, `TRoom::audit*`). It renumbers rooms
  with an id below 1 and areas with an id of 0 or below -1, makes areas that
  rooms name but the file lacks, turns exits to missing rooms into stubs,
  removes doors, weights, locks, stubs and custom lines that belong to no
  exit, and leaves `audit.*` keys in the user data as Mudlet does. Differences:
  - Only the error-log wordings are used, in one list with `Area id: N:` and
    `Room id: N:` in front; the "satisfactory" and "audit completed" lines
    are left out, so a sound map gives no messages.
  - Labels of versions below 16 without a pixmap are not redrawn (that needs
    text rendering); they keep what the file has.
  - Mudlet's check of each area's stored room list against the rooms is
    not needed: the port derives the list from the rooms.
  - Lists of surplus items are in ascending order, not Qt's hash order;
    duplicate stubs and locks keep the first of each; the entrance map is
    always rebuilt; a room's bounds are recalculated when one of its custom
    lines is removed.
- `loadMap()` and `loadMap("")` try binary and JSON maps in the profile's
  `map` directory in descending modification time, ignoring suffix case.
  A failed search leaves the live map intact. Explicit `loadMap(path)`
  reads XML or binary. Use `loadJsonMap(path)` for explicit JSON imports.
  Explicit paths can refer to read-only maps mounted from a package.
  Unloading the package exposes any underlying disk file again.
  `file::load_from` reports skipped candidates and repairs after a successful
  load. Lua does not display the report. Paths are not normalised.
- `Map::profile_dir` must be set for relative paths to mean the profile
  directory and for `saveMap()` / `loadMap()` without a path to work.

## XML map import

`mud-core/src/map/xml.rs` reads IRE-style UTF-8 maps with areas, rooms,
coordinates, exits, doors, features and environment colour mappings.
`loadMap("world.xml")` resolves relative paths under the profile. The
import builds and audits a fresh database before replacing the current
map. Invalid and duplicate room IDs are skipped. Missing areas receive
generated names. At least one valid room is required. Import clears the
player location. Call `centerview(id)` or supply `--room ID` at startup.

Limits are 32 MiB, one million XML nodes, 100,000 rooms and 10,000 areas.
DTDs are rejected. The importer has no XML writer. Save converted maps
using the existing binary or JSON writer.

## JSON map files

- A JSON file drops what Mudlet's drops: room highlights, temporary labels,
  the order of exit stubs (they come back sorted by name), and the symbol
  font's fields that are not in its description string. A special exit named
  like a direction (`in`, `out`, `north`...) comes back as the normal exit,
  with its lock, door, weight and custom line.
- Differences: a parse error gives serde_json's reason and offset, not Qt's.
  A label's image is written as the bytes read, not re-encoded. `[]` is
  written for an empty array. Names of the default and unnamed areas are not
  taken from the file. An invalid player-room colour keeps the map's.
  A relative path is inside the profile directory. No progress dialog.
- The player-room marker settings (style, diameters, colours) are drawn on the
  2D maps, and give the 3D ring its colour and size. Mudlet's `original` style
  keeps Mist's gold ring instead of Mudlet's red disc. The terrain and
  perspective panel keeps its own marker.

## Pathfinding

- Same graph as Mudlet: unlocked rooms with id 1 or more, exits in Mudlet's
  order, the cheapest exit between two rooms, exit weight before room weight,
  and the same A* estimate. `speedWalkPath`, `speedWalkDir` and
  `speedWalkWeight` are filled as Mudlet fills them.
- Differences: rooms enter the graph in id order, so equal-cost routes are
  chosen the same way on every run (Mudlet's order follows a hash). A
  negative exit or room weight is searched as 0; Mudlet's search can run
  without end on those.
- The exit weight filter is called while no map borrow is held, so it may
  change room properties. Exits to rooms it locks are dropped.
  Exit weight filters and map info callbacks cannot delete rooms, areas
  or the map, or load a replacement map.
- `gotoRoom` calls `doSpeedWalk` if it is a function. An error in it is
  listed under **Log → Show errors** and does not reach the caller. The map view is not refreshed.
- Like Mudlet, moving a room does not rebuild the graph: the estimate uses
  the coordinates from the last build.

## Mapper rendering differences

- During route preview and walking, a gold marker indicates the destination
  if visible on the local sidebar map.
- [Custom paths](docs/views.md) are projected from visible rooms. The client
  lacks Mudlet’s renderer indexes. The area map draws plain rooms below 4 pixels
  per map unit, Mudlet's limit, and leaves out the exits they cover. It shows at
  most 8,192 rooms of an area.
  The 2D canvas is a local view with [room editing and map copies](docs/map-tools.md).

[Console logs](docs/console-port.md) support plain text and HTML with
optional timestamps. Logs record committed game rows before display wrapping.
With `undoServerWrap`, the client first joins likely wrapped prose, using
a 300 ms wait and an 8,192-unit paragraph limit. See [rejoining
prose](docs/console-port.md#rejoin-prose-wrapped-by-the-game).

## OSC 8 link styling (`mud-core::link_style`)

Ports the `config=` JSON of Mudlet's OSC 8 extension (`TLinkStore`,
`TBuffer::decodeOSC`): `style` with its `hover`, `link`, `visited`, `active`,
`focus`, `any-link`, `selected` and `disabled` layers, `tooltip`, `menu`,
`spoiler`, `visibility` (`action`, `delay`, `wholeline`, `expire`), presets
and the short key names. See [OSC 8 links](docs/console-port.md#incoming-osc-8-links).

Differences from Mudlet:

- Looks are display data. Buffer cells keep the text and colours the game
  sent, so triggers, logs, `getCurrentLine` and copies see the original.
  Mudlet rewrites the cells.
- A spoiler or a hidden link is blanked in the snapshot sent to the view,
  never in the buffer. A whole-line hide keeps an empty hidden row, so line
  numbers hold. Mudlet deletes the line.
- `send:` and `prompt:` targets and `menu` entries only fill the review
  dialog. Nothing is sent without the player. A menu label is shown beside
  the exact command or address, never alone. A styled `title` heads the
  dialog.
- A web address in a menu passes the same checks as a link target and opens
  the address review. A link with both an address and a menu lists its own
  address first.
- `selection` links share one state per `group` and `value`, for the kept
  links. The state changes when the player chooses the command or opens or
  copies the address, not when the game confirms it. As in Mudlet, a link
  with one command gets `selected=true` or `selected=false` added to it; a
  menu entry or a web address does not.
- An OSC 8 link never becomes a Lua link (`setLink` does not see it).
- A link counts as visited once a command was chosen or its address opened
  or copied, reported by the view with the `linkclick` bridge command.
- Hints are kept for the latest 256 links. An older link falls back to plain
  text, so an evicted spoiler shows its text.
- Unsupported: `gmcp:`, `telnet:` and `mailto:` targets. Menu entries with
  these are left out.
- A menu's `"-"` draws a line in the review dialog. It is dropped before the
  first and after the last entry.
- Chromium coverage in `ui/mxp-test.mjs` checks styling, reveal, row hiding,
  menus, titles, selection, command review and `linkclick` messages.

## MXP formatting and actions

- Secure SEND suggestions support dynamic foreground and background colours,
  inline ATT arguments, separate ATTLIST
  declarations and default values.
  [Custom formatting elements](docs/telnet.md#custom-formatting-elements), Telnet option 91,
  [formatted text and named entities](docs/telnet.md#mxp-formatted-text)
  are supported. [SEND suggestions](docs/telnet.md#review-commands-suggested-by-the-game)
  require review and manual submission.
- `specialForceMXPProcessorOn` starts the display parser in secure mode,
  including for local `feedTriggers` calls. Partial tags are independent
  for local and remote text. Game actions never become executable Lua.

## Buffer ingest and trigger snapshots

The session thread parses all game text. Lua runs there in wire order and
sees the original text and colour snapshot even when an earlier trigger
edits the visible row.

Stored rows get process-wide IDs. Trimming keeps surviving IDs and the
first segment keeps the ID on rewrap. A row stores its formats as runs of
equal cells, and shares them with the row before it when both look the
same. Reading single cells expands the runs to one cell per UTF-16 unit.
Rows above the newest 400 give those cells up again. Snapshots share a
row's formats until something edits it.

## Lua mapper API and view differences

- [Map repair and image export](docs/export.md) cover `auditAreas()` and
  `exportAreaImage()`. The exporter writes PNG files independently of the
  displayed map. [Primary view panning](docs/views.md) stays within the
  current nine-by-nine room preview.
- Deleting rooms and areas via the map clears affected player locations,
  view centres and route references before room IDs can be reused.
- [Map information overlays](docs/mapinfo.md) support built-in and Lua
  labels. The Full overlay includes live area bounds on all three axes.
- [Secondary views](docs/views.md) support independent 2D centring and
  zoom. Up to eight read-only views float over the game or dock in the
  sidebar, which also has an optional perspective panel covering up to five
  floors. Movement stays on the 2D map.
  Environment kits persist in map user data and appear as terrain symbols
  in the perspective panel.

The [area graph](docs/area-graph.md) exposes connections and pinned positions
to Lua and a bounded view in the console. See [room tools](docs/map-tools.md) for the supported map menus, events,
built-in visibility settings and room edits.

## Lua mapper API: differences from Mudlet

- `createMapLabel` estimates text dimensions using Unicode cell widths
  and 96 dpi. It stores text and font metadata without a rendered pixmap.
  Temporary labels stay out of exported maps. The main map displays up to
  64 nearby labels on the current floor, a zoomed-out view up to 128. Text
  labels use a sans-serif font with up to 256 characters and 12 drawn lines.
  Both kinds respect layer order.
- `createMapImageLabel` accepts static PNGs. Relative paths resolve under
  the profile directory. The source bytes survive binary and JSON saves.
  The zoom argument must be positive. The renderer scales the original
  image to the requested dimensions in map units. It caps each dimension
  at 128 units. PNG limits are 2 MiB, 4096 pixels per side and 4,194,304
  pixels total. The `png` crate validates the image before use.
- The host publishes at most 16 distinct map images totalling 8 MiB.
  Authenticated `/map-image` requests use IDs from the current snapshot.
  No source paths are exposed. Removing a label or switching maps retires
  an ID once its image leaves the snapshot. Identical PNGs share an ID.
- The primary map supports `getMapSelection`, `clearMapSelection` and
  `getMapMousePosition` when the player has a known room. Selection holds
  up to 81 rooms and follows the player on the same floor and area.
  Lua receives sorted IDs and the room nearest their mean position.
  Mouse coordinates come from the sidebar with a 40 ms delay after motion.
  Moving the map or leaving the canvas invalidates the position.
- `getMapEnvColor` returns RGBA and a flag indicating whether the
  environment resolves to a colour. Unresolved ids fall back to red.
  Profile colours 257–272 override imported values for display and Lua
  queries. Original entries survive saves until explicitly changed with
  `setCustomEnvColor`.
- `mud-lua/src/map_view.rs` registers `getMapZoom`, `setMapZoom` and
  getters and setters for `MapBackgroundColor` and `MapRoomExitsColor`.
  They work without an open map window. `createMapView` opens up to eight
  [more views](docs/views.md).
  Lua reads black and light grey as the default colours. The browser
  uses its theme until a script explicitly sets the colours.
- `searchRoom` without case: each character is lower-cased on its own where
  Qt uses its case-fold table. The two differ for a few characters only.
- `connectExitStub` by direction: of rooms equally near, the lowest id is
  taken (Mudlet's choice follows a hash). Mudlet measures a candidate with
  offsets left over from the room it looked at before when an axis is not
  part of the direction; they are always 0 there, so the result is the same.
- `connectExitStub`: when several stub pairs fit, the message lists the
  directions in code order (Mudlet: hash order).
- `highlightRoom`: a colour part outside 0 to 255 gives opaque black, which
  is how Qt paints the invalid colour it makes of it.
- `addCustomLine` reads a coordinate table in `pairs` order, like Mudlet's
  `lua_next`.
- `getMapLabel`: `Pixmap` is the base64 text of the stored image bytes, as
  in Mudlet. See the creation limits above for text and image labels.

## Direction: not a 1:1 translation

The port need not follow Mudlet's source line by line.
Where the Rust core (`mud-core`) can be simpler, safer or faster it is
designed on its own terms. The Lua layer (`mud-lua`) is the compatibility
surface: Mudlet's function names, arguments, return values and messages, so
Mudlet scripts and packages keep working. Every place where a script could
see a difference is listed in this file.

## Console text (`mud-core::console`, `mud-lua::console`)

`Console` is the UI-free part of Mudlet's `TConsole`: a `TBuffer`, the
current format, a cursor and a selection. The Lua console functions work on it
(`mud_lua::console::function_names()`), for the main console and named
mini consoles held in `Windows`.

Eight functions read and set individual borders. `getBorderSizes` and
`setBorderSizes` handle all four sides together. Each console also
supports `getFont`, `getFontSize` and `setFontSize`.
The host reads `Windows::borders` in top, right, bottom, left order.

Additional functions query window geometry and mouse coordinates, control
scrolling, and update the profile stylesheet, backgrounds and SVG tint.
The host supplies pixel dimensions and pointer position. Missing main
window metrics return `nil, "the profile has no main window"`. User window
widths below 50 pixels use the last usable size queried by Lua if available.

See [responsive layouts](docs/layout.md) for viewport classes, input device
changes, adaptive owners, widget geometry and image and label measurements.
The Rust host uses imagesize for raster headers and roxmltree for SVG sizes.

Differences and gaps:

- Graphical consoles reserve space for borders. Font changes update
  the model without package ownership tracking or system font lookup. `getFont` reports the
  requested family. Consoles start with Bitstream Vera Sans Mono at 14 pt.
- Border range warnings use Rust number formatting, which can differ from
  Qt's 14 significant digits for large or high-precision numbers.
- The trigger engine tracks its own row and exposes the original text
  in Lua `line`. Selections and `getCurrentLine()` follow the user cursor.
- No mirroring to other consoles. See [console compatibility](docs/console-port.md)
  for text and HTML logs, hidden buffers, timestamps and OSC 8 hints.
- Labels registered by the host support backgrounds and tint reset.
  Image validation for labels and cover mode uses the host's decoder check
  or checks file existence. The model does no rendering or SVG decoding.
  `echo` replaces the text of a Geyser label. An unknown name warns
  `console/label 'X' does not exist`. Mudlet's "window not found or
  unsupported" cases are plain not-found here.
- `echoPopup`, `insertPopup` and `setPopup` accept a table of Lua
  strings or callbacks and one label per action. An extra leading hint
  supplies the title. Links and popups keep callback handles in
  `Link.functions` and the functions in the Lua registry. `LinkStore`
  counts linked UTF-16 cells. Trimming, deleting or editing the final cell
  retires the entry. Wrapping preserves the surviving cells and copying
  to the clipboard or another console shares ownership of the callbacks.
  The last copy releases its Lua keys, which the console or session
  flushes on the Lua thread. The 16-bit index skips occupied slots on
  wraparound. If all 65,535 slots are live, new text has no action and
  existing actions stay bound to their original links.
  See [linked scrollback memory](docs/link-memory.md).
- `getTextFormat`: `underline` is true for any underline style.
- A function that returns nothing in Mudlet returns nothing here too (the
  wrapper used to return one `nil`).

## Triggers, aliases, timers, events (`mud-core::automation`, `mud-lua::automation`)

Own design. `mud-core` holds the items (one `Store` per kind: ids, names,
parents, enabled state) and only decides what fires; it never runs a
script. `mud-lua` keeps each item's Lua function in the registry and runs
it with no state borrowed, so a script may create, kill, enable or disable
anything, itself included, while a line, command or timer round is being
handled. The host calls `process_line`, `process_command`, `run_timers`
(with `next_timer_in` for its sleep) and `raise_event`; text to send lands
in `Automation::outbox`, script errors in `Automation::errors`.

The trigger, timer, alias and event functions include `tempTrigger`,
`tempBeginOfLineTrigger`, `tempExactMatchTrigger`, `tempRegexTrigger`,
`tempPromptTrigger`, `tempLineTrigger`, `tempTimer`, `tempAlias`, `permAlias`,
`permTimer`, `permRegexTrigger`, `permSubstringTrigger`,
`permBeginOfLineStringTrigger`, `permExactMatchTrigger`,
`permPromptTrigger`, `setTriggerStayOpen`, `killTrigger`,
`killTimer`, `killAlias`, `enable`/`disable` + `Trigger`/`Timer`/`Alias`,
`exists`, `isActive`, `registerAnonymousEventHandler`, `raiseEvent`.
Argument checks, return values and messages are Mudlet's unless listed here.

Differences a script can see:

- Triggers, aliases and Lua now use PCRE2 with UTF and Unicode properties.
  This includes recursion, backreferences, lookaround, named groups, `\K`
  and `\G`. No callout handler is installed. A capture splitting a UTF-8
  character is rejected. Trigger offsets still count UTF-16 units.
  Compilation errors include the PCRE2 binding's diagnostic.
- Code given as a string is compiled once, when the item is made. Mudlet
  compiles a temp timer's string at every firing. A trigger or alias whose
  string does not compile is still made (as in Mudlet) and the error is
  reported once, in `errors`.
- `permAlias` argument 4: the two error texts
  (`bad argument #4 type (lua script as string expected, got T!)`,
  `bad argument #4 (invalid Lua code: ...)`) only approximate Mudlet's.
- Empty trigger patterns are left out, as in Mudlet: they match nothing, and a
  trigger with no other pattern only passes lines to its children. An empty
  Lua condition is still counted, so an AND trigger that has one never fires.
- Killing is immediate (Mudlet marks the item and deletes it later); the
  item's function is freed with it. A trigger killed by an earlier trigger
  on the same line does not run; one made during a line first sees the
  next line.
- `exists` and `isActive` also inspect key bindings, legacy buttons and
  named scripts using the types `keybind`, `button` and `script`.
- Buttons, menus and bars are saved rules like the others. Differences from
  Mudlet's actions: a push-down button starts released in each session and its
  script does not run on load (Mudlet saves the state and runs the script to
  restore it), a command is one line, a bar's rows or columns stop at 99,
  picture icons are dropped on import, Mist's text icon is not exported, and a
  floating bar has a fixed place. A bar's own script is kept but never runs, as
  in Mudlet. `sysButtonClicked` is Mist's own event.
- An alias inside a disabled group is not tried (Mudlet has a corner case
  where it is).
- A match-all substring trigger steps one character after a match (Mudlet:
  one UTF-16 unit).
- `raiseEvent` hands the Lua values to the handlers as they are, tables and
  functions by reference (Mudlet copies them through `TEvent`).
  `automation::register` installs the native handler registration by global
  name. `Profile::register` also loads Mudlet's Lua wrapper, which accepts
  functions, returns handler IDs and defines `killAnonymousEventHandler`.
  A local source lookup supports named handler deduplication without
  exposing the Lua debug library. `showHandlerError` records script errors
  in `Automation::errors`.

- Named definitions last for the session unless saved with `--automation`. A permanent trigger starts
  enabled. Several patterns on a root trigger require all conditions on
  one line and fill `multimatches`. Child pattern lists use alternatives.
  The editor can override those defaults with OR or ordered multiline matching.
  Named rules also support ANSI colors, line spacers and Lua conditions.
  See the [trigger editor](docs/automation-editor.md#advanced-trigger-options).
  `tempLineTrigger` skips the specified number of enabled lines and counts
  empty lines and prompts. Returning true does not extend its lifetime.
- Lua `permTimer` starts disabled. Enabling a group restarts its enabled
  descendants from that instant. A zero time and empty script make a folder.
- `selectCaptureGroup` accepts an index or name during an ordinary trigger
  callback and uses UTF-16 positions on the main console. A capture on a
  wrapped continuation row is selectable if the entire group fits on that
  row. Moving the cursor to an unrelated line selects relative to that line.
  During trigger dispatch, inline replacements, cuts and insertions adjust
  selection offsets while the Lua match strings retain the original text.
  It returns 1 on success, 0 for an invalid selection and -1 when the
  capture is empty or absent. Pass the one-based `multimatches` row as
  a second argument to select a group from that condition. Each group
  must fit on a single rendered row. See [named captures](docs/scripts.md#named-captures).

A timer directly inside another timer runs once per parent firing after
its own delay. A new firing restarts the delay. Disabling a parent cancels
pending offsets. Calling `enableTimer` directly on a scripted offset also
starts its delay if its ancestors are enabled. A command-only offset
waits for its parent.
Timer folders under ordinary XML timers and orphan offsets are skipped.

XML `mStayOpen` keeps a trigger open for that many subsequent nonempty
lines. A fresh match restarts the count. A leaf repeats its action on a
miss while a parent passes the line to its children. A filter passes the
original line on a miss. `setTriggerStayOpen(name, lines)` overrides the
live countdown for every matching name. Zero closes it. Disabling the
trigger or its ancestor and disconnecting clear the countdown.
XML pattern type 4 compiles a zero-argument Lua function before startup.
Use `getCurrentLine()` to inspect the input. Ordinary alternatives stop
after the first match. Multiline rules evaluate each Lua predicate once
per nonempty line and add an empty row for a successful predicate.
Runtime errors are reported and count as false.

`tempAnsiColorTrigger` matches foreground and optional background colours
from the ANSI palette (0–255). Use -1 to ignore a channel and -2 for its
profile default. `tempColorTrigger` uses legacy Mudlet numbers and requires
both channels. XML type 6 accepts `FG4BG-2` and
`ANSI_COLORS_F{1}_B{DEFAULT}` syntax. Each contiguous matching run contributes
a capture with its UTF-16 column. Expiry counts matching lines. The session
snapshots styles before wrapping when a colour trigger is present. Hosts
calling `process_line` directly must use `process_formatted_line` to supply
styles.
XML colourizer triggers apply foreground and background colours before
the callback. Each transparent channel preserves the original colour.
Regex groups, repeated matches and nested filters retain their positions
across wrapped rows. Multiline conditions paint as each condition matches.
Multiline filters retain the original offsets, prompt state, row identities
and available style data within the capture budget. A delayed child can
recolour an earlier row. `selectCaptureGroup` can select a single wrapped
segment. Deleted or replaced rows are skipped.

## Outgoing commands, GMCP, ATCP and MSDP

`send` skips aliases. `expandAlias` runs them and restores the caller's
capture tables and, inside an alias, its `command`. Both split on
`Automation::command_separator` (default `;;`, empty disables splitting).
The host drains `command_echoes` for display and `outbox` for transmission.
The latter holds commands and protocol frames in script order.
Commands use the encoding selected at dispatch. The host adds line endings
and escapes IAC. GMCP, ATCP, channel 102 and MSDP frames already include
Telnet framing and escaping.

With the chat panel on and no script handling chat, M\*st follows its `Core.Supports.Set` with
`Core.Supports.Add ["Comm 1","Comm.Channel 1","comm.channel 1"]`. Mudlet does not ask for chat.

- `showSentText` controls echo requests in script, always and never modes.
  Remote echo and prompt handling are left to the host.
- The host supplies `connected`, `gmcp_enabled` and `ascii_profile` (all
  initially false). `sendGMCP` checks the connection and negotiation flags.
  Success means queued. The terminal reports later socket errors.
- Commands raise `sysDataSendRequest` after alias expansion. A handler can
  use `denyCurrentSend` to stop that command. A nested send has its own
  decision. GMCP, ATCP, MSDP and remote-echo input bypass this event.
- Nested expansion uses Lua table references. There is no Mudlet capture
  table builder or special refusal during its garbage collection finalizers.

The Lua runtime supports [named scripts and automation lookup](docs/scripts.md),
[command buttons and menus](docs/toolbar.md) and [SVG transforms and label
cursors](docs/svg.md). Session hosts also supply [synchronous simulated
input, raw sends and connection controls](docs/telnet.md#testing-with-simulated-input).

The graphical console supports [mapper information callbacks](docs/mapinfo.md),
[console formatting and wrapping](docs/format.md) and [text to speech](docs/speech.md).
Speech requires a local browser voice. Terminal profiles have no synthesis backend.

See [complex triggers](docs/complex.md) for named temporary patterns and
highlighting, and [scrollback](docs/scroll.md) for per-console timestamps
and scroll positions. [Local media](docs/media.md) covers 23 APIs for sound, music and video.
Web Audio supports stereo panning and glides. GMCP
`Client.Media.Listener` changes listener facing until disconnect.
The console supports [command line colors and menus](docs/editors.md)
and [screen reader announcements and silencing](docs/speech.md). The graphical host supports [legacy buttons](docs/buttons.md) and
[command links](docs/html.md) in Geyser labels.

[Session recording and playback](docs/replay.md) writes 32-bit intervals
and reads both Mudlet interval formats. Recording observes the Telnet stream
after MCCP inflation, including any plain bytes following the stream.
The host accepts `loadReplay` and `loadRawFile` at startup. Playback uses
the session parser with decompression disabled for previously inflated data.

[Mud Sound Protocol](docs/media.md) supports Telnet option 90 and
`receiveMSP` with exact local filenames. The parser consumes standalone
commands after negotiation and ignores remote media URLs.

[Animated GIF labels](docs/movies.md) use Rust GIF compositing and six Lua
controls. [Asynchronous ZIP extraction](docs/script-io.md) requires a new
destination directory. The retired `showUnzipProgress` command returns
Mudlet's diagnostic and counts toward registration.

## Profile and settings

[Server changes](docs/telnet.md#switching-servers) preserve the current
transport for direct Lua calls. The graphical console asks before following
game links. [Profile queries and exit requests](docs/preferences.md) reflect
the one-game-per-process model.

See [diagnostics](docs/diagnostics.md) for client version, process memory
and subsystem counts, and [console actions](docs/mouse.md) for context
menus with text selection coordinates.

The host supplies [focus and in-window notifications](docs/preferences.md)
and [Lua spelling queries](docs/spelling.md) using Spellbook with an optional
Hunspell dictionary and a persistent per-profile word list.

See [profile queries and saved commands](docs/preferences.md) for character
names, profile descriptions, automation counts and optional history files.
The main graphical command line and interactive Unix and Windows terminals
support saved history.

`mud_lua::profile::Profile::new(name, home)` sets the map's profile name and
home directory. Call `profile.register(&lua)` once on a fresh Lua state.
The test in `tests/profile.rs` checks all 86 names from the saved UI package
list, including the nested mapper. It checks registration separately from
the behavior tests. Separate CLI tests check package startup.
See [catalogue checks](docs/catalogue.md) for pinned community fixtures.
Mounted packages support Lua `require` of profile-relative files and directory
initializers. Packages can query source and line metadata via `debug.getinfo`,
for a call level or a function,
and the working directory with `lfs.currentdir()`. Standalone scripts
also have the same LuaFileSystem subset. The global `lfs` and
`require("lfs")` share currentdir, chdir, mkdir, rmdir, attributes,
symlinkattributes and dir. A directory change affects that Lua state
only. `lfs.dir` returns both an iterator and a handle with `next` and
`close`. Both attribute functions can populate an existing table.
`rmdir` removes empty disk directories only. For disk files, `lfs.attributes` reports available modification
and access timestamps in Unix seconds. The package overlay exposes mounted files and directories to these
calls, `io.open`, `io.lines`, `io.exists`, `loadfile` and `dofile`. Local
`os.rename` and `os.remove` respect the session directory and reject
mounted resources. The host process, shell commands and native library
search paths retain their original working directory.

`mudlet.supports` reports Lua coroutine, OS version, named pattern and
MMCP support. [MMCP](docs/mmcp.md) supports outbound chat, side channels and
opt-in incoming calls. Snooping and relaying are unavailable.

The `debug` module exposes the same limited table
as the global, with ordinary `getmetatable` protection. The `system.core`
subset supplies wall time, monotonic time and synchronous sleep in seconds.
Sleeping blocks script dispatch.

For a broader registration check, the terminal exposed 644 of the 645
global function names from Mudlet e78d575 on fresh and package profiles. The bundled
DebugTools.lua captures `errorc` for `printError` and removes the global
unless the profile is named exactly `Mudlet self-test`. The self-test
profile exposes all 645 names. Run `python3 tools/api-coverage.py --json`
to check each profile. Like Mudlet, calling `errorc()` without arguments
does nothing. Mist records the message in the profile error list and
omits the optional source annotation. This counts a name
when `type(_G[name]) == "function"`, including partial implementations.
It does not measure API behavior or overall conversion progress.

See the [upstream Lua spec results](docs/api-behaviour.md) for the
behaviour audit and remaining failures. Mist exposes `stt` with the
disabled-engine contract, including guarded `sysSTTError` callbacks.
It does not access a microphone or load a native recognizer. Trigger
and alias captures are deferred by default. Reading `matches`, `multimatches`
or `line` resolves pending values. Inspecting the globals metatable or
turning off `lazyCaptureGlobals` switches to eager publication. Scripts
that replace the thread environment receive captures in that environment.
The Lua runtime has no Mudlet write barrier.
A decoder error in offline `feedTelnet` resets the simulated decoder so
the next recording can start cleanly.

- `getProfileName` and `getMudletHomeDir` use the same profile as the map.
  `getEpoch` reads Unix time in seconds at millisecond precision.
  `getConnectionInfo` returns the peer, falling back to the configured
  server if either peer field is missing, and the same connection flag
  that `sendGMCP` checks. The host supplies both addresses.
- `getConfig` and `setConfig` support more than 120 keys, including inverse aliases.
  The bundled Other.lua wrappers support snapshots, key lists and table updates.
  See `config.rs` for the list. Other keys return the invalid option warning.
  `commandSeparator` updates `getCommandSeparator` and the command splitter.
  Changes to either media mute switch raise `sysSettingChanged` synchronously
  for this profile. Mudlet shares media mute state across all open profiles.
  The session reads GMCP, MSSP, MSDP, MCCP1/2, MSP, MXP, NAWS, CHARSET, MTTS, MNES and NEW-ENVIRON preferences for negotiation,
  `specialForceGAOff` for prompts and `inputLineStrictUnixEndings` for
  outgoing commands. [Display settings](docs/preferences.md#console-and-map-display)
  expose a subset of visual options in the graphical client. Some settings
  remain in memory only. The graphical client can save selected
  [Telnet preferences](docs/preferences.md#telnet-protocols) separately.
  Map room size is stored in tenths directly. Numeric warnings can differ
  from Qt in precision.
- `getPackages` returns a snapshot of installed names in host load order.
  `getPackageInfo` and `setPackageInfo` use profile-local metadata for
  startup packages loaded through the package manager. `setPackageInfo` also
  writes the package's `config.lua`. Replays keep metadata in memory.
  `uninstallPackage` raises `sysUninstall` and `sysUninstallPackage` before
  removing the record and queueing the name in `Packages::removed`.
  A package from the package manager is also switched off in the profile's
  package list first. If that fails, the package stays and the call returns nil
  and a reason. The file is kept, where Mudlet deletes it. A terminal's
  `--package` and `--package-list` install their packages at every start.
  Recursive removal of the same package succeeds once. An active save
  returns a warning immediately. Temporary automation and anonymous handlers created directly by
  package scripts and mounted Lua files are detached during removal,
  including named IDManager registrations. Other indirect
  registrations and global side effects can survive.
  Uninstalling a package or module deletes
  [its folder](docs/runtime-packages.md#the-package-folder) if an install made it.
  Mudlet deletes any folder of that name except its own four.
  Mudlet puts off an install while it saves the profile in the background.
  `saveProfile` here ends before the script goes on, so nothing is put off.

The host implements [IRC](docs/irc.md), [Discord presence](docs/discord.md)
and [child process callbacks](docs/script-io.md#child-processes) with explicit
launch flags. The [session clipboard and link review](docs/sharing.md)
require user interaction to transfer text or open a browser tab.
[Profile settings](docs/preferences.md) cover launcher icons and JSON
snapshots. `saveProfile` exports permanent automation, config and main console display settings.

Desktop [profile events](docs/preferences.md) work through process pipes.
The [file chooser](docs/preferences.md#select-a-local-file-or-folder-from-lua)
uses a local GTK helper on Linux and the system dialog on Windows. The launcher asks
before opening another saved profile. [Application styles](docs/app-style.md)
apply to game views with a restricted set of selectors and properties.

See [live profile reset](docs/preferences.md#reset-the-running-profile) and
[Lua waits and test helpers](docs/scripts.md#delays-and-event-tests). The
vendored DebugTools.lua makes `errorc` private after initialization, as
does this host. Test helpers pump profile timers only.

## Saved automation

The [offline editor](docs/automation-editor.md) supports triggers, aliases,
timers, keys, scripts and buttons and checks files without executing the Lua actions.

- `--automation PATH` opts into a versioned JSON file with a limit of
  8 MiB and 64 levels of nesting. It saves permanent definitions
  created through Lua constructors and explicitly persistent stopwatches.
  Parents must also be saved definitions. Names can repeat. The file
  references parents by creation order so IDs can change across sessions.
- The loader validates the entire file and compiles Lua as text before
  installing definitions. It restores enabled states and restarts active
  timers with their initial delay. Repeating timers normally use a numeric
  interval in milliseconds. A staggered repeat stores `{ "interval": 60000,
  "offset": 15000 }` for a first delay of 45 seconds followed by one
  firing per minute. An offset must be positive and less than the
  interval. Build 98 and earlier cannot read this timer format.
  Since build 100, a clock schedule stores `{ "at": 30600000, "onceAt": false }`
  for 08:30 local time every day. The value is milliseconds since local
  midnight. The runtime resolves each deadline with Jiff, independently
  of the monotonic interval clock. Older builds reject this timer format.
  Callback globals, pending matches, temporary
  items and definitions imported directly from XML are excluded.
- Changes are checked after startup scripts, during the session loop and
  after disconnect handlers. Writes use a sibling lock, a temporary file
  and atomic replacement. The client checks for intervening changes before
  replacing an existing file. Cooperating clients serialize writes.
  If a save fails during play, Mist says so once, keeps the changes in
  the session and tries again every 30 seconds. No file is loaded implicitly from a profile.

## Stopwatches

The 11 stopwatch functions support names, numeric IDs, signed adjustments,
elapsed seconds, component tables, renaming, reset and deletion. Numeric
`startStopWatch(id)` restarts by default. Pass false as a second argument
to resume, or start by name. Times use millisecond precision, bounded to
±10¹² seconds. `setStopWatchPersistence(id, true)` opts into saving with
`--automation`. IDs survive restarts. Running watches use monotonic time
in session and include elapsed wall time between sessions, clamping a
backwards wall clock to zero additional time. Stopped watches stay frozen.

## Local modules

The [module loader](docs/modules.md) shares XML compilation and action
ownership with packages. Twelve Lua functions manage session-local modules.
Priority is metadata only. Sync follows edits to trusted files without writing back.

## Startup packages

- `mud-package` reads local ZIP archives up to 48 MiB for `--package`, with at most 4096 entries,
  16 MiB per file (24 MiB for .db, .sqlite and .sqlite3 assets) and
  64 MiB total expanded data. It reads single-line
  literal metadata from config.lua and one UTF-8 root XML file without a DTD.
  The importer strips one shared wrapper directory containing `config.lua`
  after validating the archive. It accepts a legacy `.trigger` document
  when the root has no `.xml` file. For identified forum exports the
  importer recognizes some standalone Lua attachments named `package.xml`,
  normalizes slash-separated titles and repairs a missing script close
  before a sibling. A gzip-compressed tar attachment in a forum export's
  `package.xml` is read one level deep in memory. Regular files share the
  outer ZIP entry and byte budgets. All root XML documents load in lexical
  order with a shared parsing budget. Links, other tar entry types and 7z
  attachments are unsupported. `--inspect-package` stops before executing Lua.
  Use `--inspect-module` for a standalone XML file or module archive.
- Nonempty active `ScriptGroup` code runs before its children. Lua imports
  can resolve unqualified names and `package.path` templates inside the
  calling archive. This fallback does not search unrelated packages.
  `require("socket.url").parse` provides URL components. The
  [LuaSocket subset](docs/script-io.md) supports outbound TCP clients.
- `require("__gc")` provides an opt-in replacement for `setmetatable`
  supporting Lua 5.1 table finalizers via userdata. Its private anchor
  key can appear in `pairs`. The global `setmetatable` stays unchanged.
- `--package` creates a directory for generated files and registers metadata,
  [active scripts and named event handlers](docs/scripts.md). XML aliases, triggers, keys and timers
  compile before scripts execute and register after scripts finish. Their
  names and active folder paths are retained within each package. Empty
  folders are omitted. The host raises `sysInstall` and `sysInstallPackage`
  synchronously. `sysLoadEvent` follows once, after all packages and startup
  scripts have run.
- `--package-list PATH` restores local startup archives in order. Explicit
  packages replace entries by name in place or append. The client checks
  every saved digest and parses all archives before saving updates, then
  installs from the same bytes. A later Lua error leaves the update saved.
  The list itself must be trusted. Limits are 128 entries and 256 MiB of
  expanded files combined. Bundled installs remain session-local.
- Patterned `TriggerGroup` folders gate their children. A malformed
  condition skips the branch. Pattern types take precedence over a stale
  `isColorTrigger` flag. See [media](docs/media.md) for sound actions.
- XML trigger children require a matching parent. With `isFilterTrigger`,
  children receive the matched literal or individual nonempty regex
  subgroups, retaining the original UTF-16 columns. An ordinary filter with one regex
  match and no subgroups feeds no children. Multiline filters forward the
  captures from each completed condition at their original columns. Ordinary multiline
  parents pass the completing line once.
- Supported XML trigger alternatives include substring, regex, line
  prefix, exact and prompt. Top-level XML timers repeat. Commands
  run before the corresponding Lua action. Unsupported modes and malformed
  pattern lists are reported at inspection and startup. Invalid regexes
  or Lua actions fail installation. Folder depth is limited to 64.
- XML `isMultiline="yes"` checks ordered conditions and publishes one
  `multimatches` row per condition. The first line can satisfy several
  conditions. `conditonLineDelta` (Mudlet spelling) or `conditionLineDelta`
  allows up to 1024 subsequent non-empty lines. Overlapping matches fire
  oldest first. Zero requires all conditions on one line. Disabling the
  trigger or a parent folder and disconnecting clear partial matches.
  A cross-line trigger limits retained and completed captures to 4 MiB
  per turn. An oversized match is discarded. A type 5 line spacer
  after a condition contributes an empty capture row. Its count (0 to 1024)
  delays the following condition by that many nonempty lines, within the
  original line delta. Zero allows another condition on the same line.
- A [package the game offers](docs/game-packages.md) with `Client.GUI` over GMCP or
  ATCP is installed only after the player agrees. Mudlet installs it at once.
- A [map the game offers](docs/game-packages.md#when-a-game-offers-a-map) with
  `Client.Map` is downloaded only after the player agrees. Mudlet downloads it
  at once if the profile has no rooms. Mist backs up an existing map before it
  replaces it, tells XML from binary by the content instead of the end of the
  address, and has no fallback address of `https://www.HOST/maps/map.xml`.
- [Runtime installs](docs/runtime-packages.md) accept local archives
  approved at launch with `--allow-package-install PATH`. The host verifies
  the archive against its launch-time digest on each install.
- Trusted startup packages can call `installPackage`
  with the exact profile path of a bundled .mpackage. The loader uses
  archive bytes from the parent, permits one level and rejects duplicate
  or recursive requests. Uninstall detaches XML actions, named
  handlers and anonymous handlers that the package's own scripts registered.
  Lua-created globals and handlers registered indirectly can outlive their owner.
- The CLI overlays archive paths under `getMudletHomeDir()/NAME/` for
  `io.exists`, `loadfile`, `dofile` and read-only `io.open` calls. The latter
  uses temporary files. Other paths use the real filesystem. The host
  provides `debug.traceback` and a LuaFileSystem subset for real paths including
  mkdir, directory iteration and mode/size attributes. Lua settings saved
  with Mudlet's table.save are executable Lua when read with table.load.
- A large game UI package and its bundled mapper reported loaded together
  in a fresh desktop profile on loopback. These checks do not cover live
  game behavior or automatic map imports.

## Asset packages

- Without a startup manifest or asset source, [downloadFile](docs/script-io.md)
  saves HTTP(S) responses to new files. A manifest or explicit asset source
  restricts downloads to the asset installer. Without an asset source,
  a matching request queues `sysDownloadError` without accessing the network.
  Use `--asset-dir` or `--download-assets` to enable asset installation.
  Requests must match a startup package's asset-manifest.json. A local
  mirror resolves the requested bundle by name. HTTPS uses reqwest with
  no redirects, a 15 second connection timeout and 90 second total timeout.
  [Script HTTP requests and file watches](docs/script-io.md) run independently
  of the manifest installer. Trusted Lua can access local files and the network.
- A bounded queue feeds one worker. The archive must match both the
  manifest byte count and SHA-256 before ZIP parsing. Only declared PNG,
  SVG and JSON resources of the expected sizes are staged. XML scripts
  and aliases cannot be activated by asset installation. The temporary
  .mpackage destination must be inside the profile and must not exist.
- The host delivers `sysDownloadDone(filename, bytes)` or
  `sysDownloadError(reason, filename)` on the Lua thread. No progress
  events, request IDs or cancellation API yet. During the success callback,
  `installPackage(filename)` publishes the staged directory and sends the
  regular install events. It cannot run an arbitrary downloaded package.
  The caller removes the downloaded archive after use.
- A matching .mud-asset-sha256 marker and expected file sizes restore
  package names on later starts. This does not rehash individual resources.
  Lua uninstall removes the in-memory record only.
- Offline `--asset list` reports marker status. Verification and repair
  compare declared contents with the authenticated local bundle. A missing
  or mismatched installation marker blocks maintenance. Repair exchanges
  directories atomically and remove uses a no-replace move. Both keep
  originals in `.mud-backup-NAME-*/NAME` directories under the profile.
  Mutations require supported rename flags on Linux, Android or Apple systems.

## Desktop and browser console

`--web` replaces stdin with an IPv4 loopback HTTP service on a random port.
The private URL carries a random 256-bit token in its fragment. The page
removes the fragment and sends the token in an Authorization header for
state and commands. The bridge checks the host and any supplied origin.
The Rust process owns the connection and must run on the browser machine.
Without arguments, [the desktop launcher](desktop/README.md) offers saved
connections in a local window. Game sessions run in separate processes
without access to launcher commands. The Tauri 2 game window starts a separate Rust client and opens its private
console in WebKitGTK on Linux and WebView2 on Windows. It blocks other origins and all new windows
except the [separate windows](docs/user-windows.md#move-a-window-out-of-the-game) that the player moves out.
Closing the desktop window stops the child. There is also a
[browser version](docs/browser.md), a Windows installer and an
[Android app](mobile/android/README.md).

[Profile tabs](desktop/README.md#profile-tabs) hold several live profiles in
one window. A tab can move to another window and keeps its game, console and
unsent text. `desktop/tabs_smoke.py` checks this on Linux.

- The console loads at most 200 rows at a time, 65,536 UTF-16 units and
  4,096 styled spans, including the unfinished prompt. After 80 rows, very
  colourful text gets half of those spans. Concealed and
  silenced characters become spaces before serialization. Game text
  is inserted as plain text. Dim ANSI colours are brightened against
  the dark background.
- Lua links and popup actions work in the main log and visible Geyser mini
  consoles. Only labels and random action IDs cross the bridge. The host
  checks the active connection, input mode, live link identity, visible
  text and choice before invoking a Lua function or text chunk. Concealed
  and silenced runs carry no action. Links support at most 32 choices,
  160 characters per label and a combined 64 KiB label budget per snapshot.
  Clicking a valid link cancels automated walking.
- The page asks for the next snapshot, which the client sends when something
  has changed, and keeps up to 100 commands
  in memory. Remote echo switches to a password field, bypasses command
  history and disables movement buttons. The Rust host discards commands
  queued under a different echo mode. After a disconnect the session stays
  open and `/reconnect` tries again.
- Resizing sends cell dimensions to NAWS and pixel dimensions to the Lua
  profile. The sidebar reads selected numeric fields from the latest
  successfully decoded `Char.Vitals` packet, matching package names without
  regard to ASCII case. It accepts `max_hp` and `max_sp` as alternatives to
  `maxhp` and `maxsp`. Lua tables and events retain the wire spelling.
- The map shows up to 81 positions in a nine by nine square on the current floor
  and area. Straight links show one-way chevrons. Area and floor transitions have
  separate indicators. Secondary views share the primary PNG budget and
  render their own text labels, image labels and custom paths.
  Room symbols, environment colours and vertical exits appear on both maps.
  The sidebar saves zoom in the current area. Twenty map units correspond
  to 100% and ten to 200%. Rendering clamps to 100–250% while Lua retains
  the stored units. Sidebar gestures leave an embedded map at its prior
  scale. A scripted zoom applies to both. For single-step movement the host
  rechecks the origin, destination, direction, room and exit locks, door
  status and input mode. Movement goes through normal aliases. Special
  exits are excluded. See [embedded maps](docs/embedded-map.md) for movement,
  selection, editing, route preview and independent gestures.

### Map loading and route planning

- `--map` resolves a path relative to the working directory. Files ending
  in `.json` or `.xml` use the corresponding reader, ignoring case. Other
  files use the binary reader. An optional `--room` selects an existing room. Loading
  happens before packages, scripts and network setup. The file is never
  autosaved. Sessions without `--map` autosave to `map/autosave.dat`, see
  [map tools](docs/map-tools.md#keeping-the-map-between-sessions).
- The sidebar searches visible, unlocked rooms. It returns at most 12
  results, ranking exact room names before prefixes, substrings and area
  matches. Search uses Unicode lowercase. Display labels shorten bracketed
  room paths, with the original names available on hover.
- Route previews use weighted Dijkstra search over ordinary open exits
  across areas and floors. Each edge uses its saved exit weight or the
  destination weight. A search allows 100 steps and 25,000 expansions.
  The planner skips hidden and locked rooms and ignores special commands
  and Lua exit filters. It leaves the Lua speedwalk globals untouched.
- Start requires the current preview ID. Each direction goes through normal
  aliases and waits for the mapper to update the player room. No generic
  GMCP room ID mapping is assumed. Each confirmation has a ten-second
  timeout. Unknown or unexpected positions, hidden input, invalidated
  exits and disconnects stop the walk without retry. Commands, widget
  actions and adjacent moves cancel it. Reconnect starts idle.

## Geyser overlays

- The desktop and browser use the same bounded snapshot of visible main
  window widgets. Up to 768 widgets and 24 scroll-box levels are included.
  Mini consoles show their most recent 64 rows within shared text limits.
  Use Ctrl+F in a mini console or user window, or choose **Find…** in
  the docking list. Search covers recent output at opening. Each matching
  line shows its first literal match in bold. Use Up and Down or Previous
  and Next to cycle through matching lines. Enter selects the current line
  in the console. If the selected line scrolls out of the buffer, choose
  another one. A password prompt closes the search and discards the query.
  Mini consoles and user windows retain selected text and reading position
  across incoming output while the same rows remain visible in the snapshot.
  Scrolling to the bottom resumes following new output.
  Labels, gauges and tables use a subset of Mudlet markup and Qt styles.
  Text is decoded into DOM nodes without injecting raw package HTML.
- Geyser labels support presses, double-clicks, releases, enter, leave,
  move and wheel callbacks. Moves are limited to 25 per second per label.
  Wheel deltas use the browser's units with reversed signs. The host checks
  the event type, label bounds and live widget visibility before dispatch.
  Labels with move or release callbacks can capture a drag from one primary
  pointer. The initial press must be inside the label. Subsequent moves and
  the matching release can carry signed coordinates outside it. Hiding
  the label or entering hidden input cancels capture.
- Scripted edits and selections apply once per revision. Browser drafts
  stay local until submission, so `getCmdLine` sees script-provided text.
  Enter invokes the field action or submits through the usual alias path.
  Hidden input and disconnects clear drafts. Scripted prefills must be a
  single line of at most 8192 bytes. Tab cycles through script suggestions
  and words from the last 100 displayed rows. Matching ignores case.
  Each field receives up to 256 suggestions and 256 excluded words.
- Custom main command line placement works on the main surface. The
  default position is used for other parents, small screens that cannot
  fit the requested size and hidden input. The [multiline editor](docs/multiline.md) supports reviewing and sending
  batches of commands. User windows sharing an edge can switch
  between tabs and split views. See [Geyser user windows](docs/user-windows.md)
  for in-console docks, resizing and profile-local layout persistence.
- The [chat panel](docs/chat-panel.md) is M\*st's own (`mud-client::chat`). It is a user window named
  `mist-chat`, so scripts see it as one of theirs. It closes while a script handles a chat event of the game.
- In Mudlet a floating user window is always a desktop window, and a script opens
  one with `openUserWindow(name, loadLayout, autoDock, "floating")`. Here
  "floating" means above the game text, inside the game's window. Only the player
  makes it a desktop window, at most eight per game. This way a script cannot
  cover the desktop or open windows out of sight.
- `saveWindowLayout` and `loadWindowLayout` cover the place inside the game. Mudlet
  keeps one file for the whole program that includes floating windows. Here each
  profile remembers its separate windows by itself in `own-windows.json`. Like
  Mudlet's `keepFloatingDocksOnScreen`, they open on a screen that exists.
- `setUserWindowTitle` also sets the title of the separate window, followed by
  " - M*st" in the desktop app. `moveWindow` and `resizeWindow` on a separate
  window take effect when it comes back.
- Embedded mappers show the same nearby rooms as the optional sidebar.
- Artwork requests require the session token. They are limited to
  manifest-declared, marker-checked PNG/SVG resources, embedded PNGs and
  SVG files generated by trusted startup packages in their folder or
  one subdirectory. Generated SVGs use
  simple filenames, a 2 MiB limit and a UTF-8 SVG root check. Reapplying
  an image refreshes the label even if the path is unchanged.

## Session and Telnet

`mud_client::Session` owns the Lua state, profile and `mud_net::Decoder`.
The CLI runs Lua on a single-threaded Tokio runtime. On Unix an interactive terminal uses noncanonical input with
Tokio readiness. A blocking reader sends lines over a bounded channel for
pipes and other platforms. The game loop waits for a
network read, an input line or the next timer deadline. The host can also drive the session
directly using `connect`, `receive`, `input`, `tick`, `take_output`,
`take_display` and `disconnect`.

- The client answers server offers for ECHO, SGA, EOR, GMCP and MCCP1/2.
  It answers requests for SGA, TTYPE, NEW-ENVIRON and NAWS. The first
  TTYPE response is `MIST`. Further requests support
  [MTTS and NEW-ENVIRON terminal discovery](docs/telnet.md#terminal-discovery).
  NAWS starts at 80 by 24 cells. Hosts can set the dimensions explicitly.
  Interactive Unix terminals and Windows consoles sample the window at
  connection time and every 500 ms. Piped input or output keeps the default size.
- A doubled IAC is text. GA and EOR commit separate prompt markers.
  Wire CR is removed before the buffer sees it. Unfinished lines are
  visible immediately. Triggers run after the buffer commits each line,
  with its text captured before wrapping. Input defaults to UTF-8.
  See [server encodings and Telnet events](docs/telnet.md) for `--encoding`,
  the Lua encoding functions, CHARSET, channel 102 and custom options.
  Outbound commands use CRLF or LF.
- MCCP1 and MCCP2 start immediately after their respective Telnet markers. `flate2` streams zlib
  data through the same Telnet decoder and returns to plain data after
  the trailer. A nested or corrupt stream ends the session. Subnegotiation
  payloads above 1 MiB are dropped. A read expanding above 8 MiB or a
  pending line above 1,048,576 UTF-16 units ends the session.
- While the server requests remote echo, typed input bypasses aliases and
  Lua. Interactive Unix terminals and Windows consoles suppress echo and
  history while hidden, discarding pending input when the mode changes. Piped
  input keeps the operating system's echo settings. The CLI prints plain text
  and main-console echoes. Styling, links and
  edits to earlier lines stay in the model.
- Optional `--reconnect` retries three times, 5 seconds apart (scripted
  retries without it: after 1, 2 and 4 seconds). Windows and
  interactive terminals then go on for about 15 minutes. The limit resets
  after five seconds online or a typed `/reconnect`. Only established connections can trigger a retry.
  A window does not retry a clean close within a minute of a quit command, if
  that was the player's last line.
  TCP dial failures consume the budget. Verification and authentication
  errors stop immediately. The host disables new SSH host key acceptance
  after the first connection. Input lines received offline are discarded.
  The profile and timers survive, with due timers processed on return.
  Disconnect clears stream state, pending sends, echo mode and GMCP data
  after callbacks can inspect the last packet.
- `sysConnectionEvent` and `sysDisconnectionEvent` bracket each session.
  GMCP negotiation sends `Core.Hello` and `Core.Supports.Set` before
  `sysProtocolEnabled` lets `gmod` re-register subscriptions. Disabling
  GMCP raises `sysProtocolDisabled`.
- With `enableGMCP` off, ATCP accepts WILL or DO for option 200.
  `sendATCP` requires an active connection and negotiation. Incoming UTF-8
  keys lose dots and trigger an event with the same flat name. The last
  value is available in `atcp`. Reserved `sys` events and wildcard names
  are rejected. Positive `Room.Num` IDs update the map after callbacks.
  There is no composer UI or automatic authentication.
- MSDP is off by default. With `enableMSDP` on, the client accepts WILL
  and DO for option 69. WILL also sends LIST COMMANDS and the client
  name and version. Both directions share one pair of protocol events.
  `sendMSDP(variable, ...)` accepts strings or numbers while connected,
  including before negotiation. It rejects embedded protocol delimiters.
- The decoder validates a whole MSDP packet before publishing variables
  in wire order. Scalars stay strings and arrays use one-based indices.
  Dotted keys populate nested `msdp` tables and raise events from general
  to specific with the full event path as the second argument. Disable
  and disconnect callbacks can read the last values before the table is
  cleared. Limits are UTF-8, 1 MiB, 32 nested containers and 16,384 values.
  Malformed packets produce a diagnostic without ending the connection.

## TLS and SSH

The CLI chooses plain TCP by default. TLS and SSH are explicit, mutually
exclusive choices. Both complete verification and setup before
`sysConnectionEvent`. A failed handshake ends the attempt. There is no
fallback to plaintext. `getConnectionInfo` keeps its original three results.
The SSH branch's `getConnectionTransport()` returns the transport name,
a secure flag and the SSH channel type.

| Connection | Name | Secure | Channel |
| --- | --- | --- | --- |
| Disconnected | `none` | false | empty string |
| Plain TCP | `telnet` | false | empty string |
| TLS | `tls` | true | empty string |
| SSH | `ssh` | true | `shell` or `subsystem` |

- TLS uses tokio-rustls with the AWS-LC provider. Public roots come from
  webpki-roots. An explicit PEM bundle replaces them. There is no STARTTLS,
  OS certificate store integration or client certificate authentication.
  A player can trust one certificate for one host and port. There is no
  setting that accepts every certificate.
- A profile can use a SOCKS5 or HTTP CONNECT proxy for its game connection,
  including reconnects and `connectToServer`. Mist never falls back to a
  direct connection. Downloads do not use it, see
  [what uses the proxy](docs/terminal.md#proxy).
- SSH uses russh with Ed25519 keys. Profiles share a host-managed OpenSSH-format
  `known_hosts` with exact host names and `[host]:port` for nonstandard
  ports. Hashed names, wildcards, markers and host certificates are
  unsupported. Unknown keys require explicit trust. The client locks the
  file during comparison and recording, and refuses a changed key.
- SSH login uses a Unix agent, a key file or a separate terminal password
  prompt. The CLI selects one method. It has no automatic authentication
  fallback, keyboard-interactive login or credential store. Passwords and
  key passphrases are read outside Lua before the game input thread starts.
- An SSH shell is the default, without a PTY. An explicitly requested
  subsystem may fall back to a fresh shell channel on refusal. Both use
  the normal Telnet decoder. Stripped gateway output arrives as plain text.
- On the plain SSH shell only, M\*st reads Tsunami's text GMCP,
  `ESC _ tsu-gmcp <package> <json> ESC \` and a line feed. Mudlet has no SSH
  and no such route. See [GMCP on a plain SSH shell](docs/terminal.md#gmcp-on-a-plain-ssh-shell).

## Incoming GMCP and JSON

`yajl.to_value`, `yajl.to_string`, `yajl.null` and `json_to_value` use
`serde_json` and mlua's Serde bridge. Error texts, mixed tables, numeric
precision and null representation can differ from lua-yajl. Empty
payloads and `Char.Login.Token` become empty objects. GMCP messages never log
you in. A `Client.GUI` or `Client.Map` offer is downloaded only after the player
agrees, and `Client.Media.Listener` only changes the direction the listener
faces. Package names must have nonempty segments,
at most 64 levels and at most 1024 UTF-8 bytes.

A valid `Char.Vitals` update sets `gmcp.Char.Vitals`, then raises
`gmcp.Char` and `gmcp.Char.Vitals` with the full key as the argument.
Invalid JSON leaves the previous value untouched and raises no arrival
events. `Char.Status` and keys added with `setMergeTables` merge table
fields in place. Other payloads replace the previous value.

## Lua library and Geyser

`Profile::register` loads Inspect, TableUtils, GMCP, IDManager, key and
cursor constants, TTS values, DateTime, DB, GUIUtils, StringUtils, DebugTools and selected parts of
Other. These supply named handlers and timers, `sendAll`,
`permGroup` for supported automation types, speedwalk controls, timeframe
helpers, display functions and colour echoes. See [keyboard shortcuts](docs/keys.md)
for key dispatch, package import and persistence.
`remainingTime` returns seconds from the automation clock.

- The original Lua files stay unchanged, except that `Geyser.Container:flash`
  (`GeyserContainer.lua`), `showColors` and `showAnsiColors` (`GUIUtils.lua`) pass
  a function where Mudlet builds Lua code from a window or colour name. A name with
  a quote in it cannot run as code.
- `escapeHtml(text)` is an addition for [text from the game in labels](docs/html.md#text-from-the-game).
  The tooltip of a label link starts with its command, and targets with hidden
  characters are not links.
- The UTF-8 subset supports code point slicing, case changes,
  display width, validation, iteration, normalization and common Lua
  patterns via PCRE2. Balanced and frontier patterns and numeric position captures
  are supported, including `%X` inside sets. The same module is available as
  `require("lua-utf8")`. Scripts can locate and repair invalid input with
  `invalidoffset` and `clean`, edit by character with `insert` and `remove`,
  and use byte-range `len`, `codepoint`, `offset` and `charpos`. Use
  `grapheme_indices` to get inclusive byte ranges for user-perceived
  characters such as flags and joined emoji. `reverse` keeps combining marks
  with their base unless its second argument is true. The display helpers
  measure individual Unicode scalars. `widthindex` locates a column and
  `widthlimit` returns a prefix end or suffix start in bytes plus unused
  columns. Joined emoji may occupy fewer cells in the actual renderer.
  `upper`, `lower`, `title`, `fold` and `ncasecmp` use simple Unicode
  case mappings so a single input scalar never expands into multiple
  characters. Unicode tables may differ from luautf8. Optional lax
  decoding in `utf8.codes` and `utf8.codepoint` accepts non-scalar byte sequences.
  Strict decoding remains the default. GUIUtils now provides
  `replaceAll`, `replaceLine` and `replaceWildcard` with UTF-16 console
  selection offsets. String interpolation and DebugTools use private read-only
  access to Lua frame metadata, locals and tracebacks. The general Lua debug
  API stays disabled. See [profile events and saved variables](docs/scripts.md#profile-events-and-saved-variables)
  for explicit persistence with `remember`, `saveVars` and `loadVars`. The
  [variables window](docs/variables.md) replaces the Variables part of Mudlet's editor.
  It reads tables without running metamethods, refuses to replace built-in
  names, and refuses an edit if the value changed since it was shown. Ticked
  variables go into `SavedVariables.lua` instead of the profile XML. GUIUtils uses the shared regex engine
  for colour echoes, ANSI conversion and stripping. The host preloads
  the 256 ANSI entries in `color_table` from the initial console palette.
  The first 16 also have named aliases such as `ansiRed` and `ansi_light_blue`.
  Classic gauges, lists, buttons and main command line placement run
  through the bundled Lua widgets. Loading the complete file does not
  imply every helper or its error paths have been tested.
  The legacy `rex_pcre` and current `rex_pcre2` imports share the same PCRE2 implementation.
  The [Lrexlib](https://rrthomas.github.io/lrexlib/manual.html) subset
  provides `rex.new`, `flags`, `find`, `match`, `gmatch`, `split`, `count`,
  `gsub` and compiled `tfind` and `exec`. Both methods return strings for
  named entries. Lua offsets count bytes and absent groups return false.
  [Regex options](docs/rex.md) cover numeric execution flags, metadata,
  DFA searches and conditional substitution. Invalid UTF-8 subjects use byte
  matching unless UTF mode is explicitly required.
  JIT requests depend on the linked PCRE2 build. Current character tables
  and C/POSIX defaults are supported. DFA restarts remain unsupported.
  Mudlet's DateTime.lua now runs.
- [Profile databases](docs/database.md) use Mudlet's DB.lua and a
  LuaSQL subset backed by bundled SQLite. `library.rs` edits DB.lua as it
  loads, to quote values that could carry SQL in Mudlet's copy. Scripts can bind parameters,
  read declared column types and open databases read-only. Cursors buffer
  bounded results.
- Twenty-three Geyser modules run headlessly. The native operations in
  `geyser.rs` cover labels, gauges, mini consoles, scroll boxes, user
  windows, [multiline editors](docs/editors.md), horizontal and vertical layouts, sizing, visibility, styles
  and label callbacks. Widget records are in `Windows::widgets`. The
  host supplies pixel dimensions and mouse events. Percentage layouts
  need main window dimensions. `dispatch_label` invokes a callback
  without borrowing the widget during script execution.
- `CSSMan` supports stylesheet parsing, property and table access and
  serialization. `Geyser.TabWindow` and `Adjustable.TabWindow` provide
  clickable headers, CSS rgb backgrounds and fixed pages. Loading a saved
  layout restores the order and selection of existing tabs. Drag a header
  to reorder it and use the tab window’s `save` method to persist the order.
  Drag a header vertically out of its strip to float the page in a movable
  Adjustable container inside the client. Click the ↩ header or the frame’s
  close button to dock it again. Scripts can call `deck:detachTab(name, x, y)`
  and `deck:attachTab(name)` using a tab name or index. Coordinates are
  optional and relative to the deck. Existing child widgets move with the
  page. Floating positions last for this session only.
- `getMousePosition()` enables browser motion reports for the main surface.
  An initialized window reports (0, 0) until the first position arrives.
  Motion reports pause during password entry.
- Native widget argument checks and messages cover the constructor and
  layout subset. The CLI provides a 1024 by 768 virtual canvas.
  `calcFontSize` estimates monospace metrics at 96 dpi. For a mini console in the
  default font, `calcFontSize(name, true)` returns the exact width the page
  measured, so `autoWrap` fills it. Adjustable containers
  use untranslated keys. The model tracks parent changes, sibling stacking,
  singleton mapper geometry and command line actions via `dispatch_command_line`.
  User windows notify scripts of their initial font and size, defer hidden
  resize notifications until shown and restore saved layout once per dock.
  Creating a mapper fires `mapOpenEvent` and `sysMapWindowOpened`.
  Hiding a nested command line container returns the input to the footer.
  `createMapper` draws the map in the main window or in a user window, and
  `openMapWidget` opens it in a window the player can dock, move and close.
  Mudlet's `windowLayout.dat` holds Qt's own state for its whole main window
  and is not imported. `saveWindowLayout` leaves out the map window's place.
  The terminal provides no graphical surface.

## Lua API design

Every API function is `fn(&Lua, &mut State, &Args) -> Ret`. Returning
`warn(lua, text)` gives Lua `nil, text`; `ApiError::Raise(text)` raises a Lua
error whose value is the plain string, as Mudlet's `lua_error` does (a small
Lua wrapper calls `error(text, 0)`, because an error raised from Rust reaches
`pcall` as userdata, not as a string).

## Open checks

These features are built in. No test or note records a check of these cases:

- [Profile tabs](desktop/README.md#profile-tabs) on Windows: dragging a tab to
  another window, holding Shift to drag a tab out or cancelling that (also with
  several monitors), and moving a window between monitors with different scaling.
- The unread, offline and script alert marks on tabs with a Windows screen
  reader.
