# Checking graphical failures in Chromium

The default headless audit at `75e2a65` had 119 class D failures across
21 files in Mudlet `e78d575`. The table maps each file's D cases to what
a browser can observe. A browser observation does not change the upstream
Lua result in [the per-file table](../results/spec-files.tsv).

| Spec stem | D | What to check and where |
| --- | ---: | --- |
| AProfileStyleSheetReach | 14 | Compare rendered text, fonts and boxes in Chromium using the probe below. Qt size hints still need separate Lua checks. |
| WindowGeometry | 11 | Measure label minimum size and dock sharing in Chromium. Nine numeric limits on coordinates and sizes belong in Lua because Chromium clamps CSS independently. |
| EditorFont | 10 | Check configuration, validation and change events in Lua. A rendered editor sample alone cannot prove font tracking. |
| WindowVisible | 10 | Nine cases need MXP frames and tabs, including nesting and reopening. Check release and reuse of a name in Lua. |
| ConsoleSizeEvent | 9 | Drive display, resize, timestamps and input rows in Chromium and capture Lua events including those deferred while hidden. |
| UI | 8 | Measure the five font and column cases with known fonts. Three layout and callback ordering cases need Lua event traces. |
| ConsoleFontsByName | 7 | Check computed font, row capacity and title after changing and clearing sheets. Pair with Lua font getters. |
| GeyserAdjustableContainer | 7 | Drive drag, resize and hiding in Chromium. Log nested positioning and border callbacks in Lua. |
| Mapper | 7 | Trigger three contributor callbacks during map display. Keep three data mutation checks in Lua and check exported symbol pixels in the image file. |
| GeyserLabel | 5 | Compare SVG dimensions, padding and borders in Chromium. Verify installed family matching separately. |
| MainCommandLineGeometry | 5 | Measure footer and container heights while typing, and record the Lua resize callback sequence. |
| GeyserUserWindow | 4 | Observe container bounds, font and title changes including reopening. |
| ConsoleScrollByName | 3 | Check scrollbar state per console alongside the interactions in `ui/scroll-test.mjs`. |
| GeyserMiniConsole | 3 | Compare wrapped lines using a pinned proportional font and check accepted and rejected families in Lua. |
| MapSymbolPrivateUse | 3 | Verify binary and JSON imports with a known glyph font. Canvas output alone cannot establish exported image fidelity. |
| Media | 3 | Exercise table playback and MSP in Chromium. Qt audio thread names need a native host. |
| WindowSize | 3 | Observe available rows across input growth and toolbar changes. |
| MapSymbolVariationSelector | 2 | Use a known font and compare glyphs with and without selectors in exported images. |
| MapViewportLimits | 2 | Check exported label bounds above and below rooms in the output image. |
| zz_MapperAreaGraph | 2 | Compare graph positions after growth and deletion with ID reuse. Check the Lua graph data as well. |
| MXP | 1 | Measure a character-sized frame using a proportional font. |

## Settings page of a UI package

The package in the [settings and colour picker check](user-windows.md#a-ui-package-with-its-own-settings-and-colour-picker) hides its own pager in `custom/minimal-waves.lua:207–210`.
The vendored Geyser code has the same visibility guard as Mudlet by
source inspection. Mudlet's `TMainConsole.cpp:1529–1554` calls `show()`
on the new scroll box itself. `TScrollBox.cpp:32` installs a content
widget. Neither path explicitly shows previously hidden child labels.
The original package still scores 0 of 1 in Mist. This behavior has
not been observed in a running Mudlet client.

## Profile style sheets

Build the console, install the UI test dependencies and run
`node ui/profile-style-test.mjs`. Set `CHROMIUM` and `MUD_CLIENT` to select
local executables. The test uses a temporary profile and a loopback server.
Add `--strict` to return a failing status for any observed mismatch.
Setup failures, missing elements, stalled triggers and page errors fail
in either mode.

The 14 probes follow the order of the failing cases in
`AProfileStyleSheetReach_spec.lua`. Each samples a visible effect from
the corresponding case. They cover profile and user window scope, moving
labels, consoles and scroll boxes, ancestor and property selectors,
reapplying a sheet after text changes, command line sizing and font
precedence. A separate label with a local 18-point style verifies the
measurement path. Each trigger changes a marker in the same snapshot
as its widgets before Playwright reads the DOM. Dimensions are CSS
pixels. Font sizes are computed CSS pixels converted to nearest points.
A match covers only the sampled effects, including all steps of each move.
The upstream assertions also exercise Qt getters, size hints and selectors
outside these samples.

The existing `ui/style-test.mjs` exercises `setAppStyleSheet`. The new
probe calls `setProfileStyleSheet` and `setUserWindowStyleSheet` directly.
Mudlet applies the profile sheet to the main console and dock widgets
(`TMainConsole.cpp:3817–3829`). Mist processes profile rules after
application rules, so a profile rule takes precedence even over a more
specific application selector. Both go through the same property filter.

The initial Chromium run matched **0 of 14**. All 22 steps completed, the
local control reached 18 points and reparenting checks succeeded. The
profile and user window sheets failed to propagate the requested styles
to existing descendants. For example, both labels stayed at 11 points
and 100 × 20 pixels instead of 23 points and 311 × 87 pixels. Moving an
8-point console into a styled window left it at 8 points. The main log
stayed at 14 points after clearing the sheet and requesting 9 points.

The updated Chromium run matches **14 of 14**. Mist applies a user
window sheet within the dock, following Mudlet's
`TMainConsole.cpp:502–511`. A mini console's font size supplies its base
font. A matching sheet can override it even after a script changes the
base size. In Mudlet, `TConsole.cpp:1963–1989` sets the widget font and
`TConsole.cpp:1937–1940` passes the resolved font to the panes.
`TTextEdit.cpp:3596–3603` reports the pane font on a font change.
The browser checks include moving a console between parents and
clearing the previous dock's padding. The headless suite runs separately.

Mist supports a subset of Qt properties. Label text is plain text.
Spacing and size limits require bounded pixel values. Unsupported
features include `QToolTip`, `QScrollBar`, `:checked`, `subcontrol-*`,
remote `url()` values and `qproperty-*` other than alignment and text.
