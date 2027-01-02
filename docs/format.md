# Console formatting

Use `setTextFormat` to choose the style of the next text written by a
script. It leaves any selected characters unchanged. This example writes
a bold, italic heading and then restores the console defaults.

```lua
assert(setTextFormat("main", 10, 20, 30, 215, 240, 245, true, false, true))
echo("Travel notes\n")
resetFormat()
```

The window name comes first, followed by background RGB, foreground RGB,
bold, underline and italic. Optional arguments in order are strikeout,
overline, reverse and blink mode (`"none"`, `"slow"` or `"fast"`).
Color components are rounded and clamped to 0–255. Flags can be booleans
or numbers. Zero turns a flag off. Omitted flags are cleared. The buffer
records every flag for `getTextFormat()`. The graphical client displays
a subset. Blinking text fades in and out unless **Animate blinking text**
is off in Preferences or animations are reduced.

## Wrap long lines

```lua
assert(setWindowWrap("main", 80))
assert(setWindowWrapIndent("main", 2))
assert(setWindowWrapHangingIndent("main", 4))
assert(wrapLine("main", 0))
```

The main console wraps at the width of the window until a script calls
`setWindowWrap` for it. From then on it wraps at the script's width, and the
game is told that width if it is narrower than the window.
`getMainConsoleWidth` assumes 100 columns until then, so packages that size
side panels from it keep working.

The first indent applies to the start of a line that needs wrapping.
The hanging indent applies to its continuations. An indent at least as
wide as the window is ignored. Smaller indents are capped at half the
wrap width. `wrapLine` applies the settings from a zero-based row onward.
It does not join previously wrapped rows. Omit the name in `wrapLine(0)`
to start at the first row of the main console.

## Fonts and borders

```lua
local fonts = getAvailableFonts()
assert(setFont(fonts["DejaVu Sans Mono"] and "DejaVu Sans Mono" or "monospace"))
assert(setBorderSizes(40, 0, 0, 0))
assert(setBorderColor(24, 36, 48))
local red, green, blue = getBorderColor()
```

`setFont(name, family)` and `getFont(name)` work on consoles and labels.
Omit the name for the main console. The font table maps families to true.
It includes CSS generic families and the compatibility default Bitstream
Vera Sans Mono. On Unix the first lookup also checks `/usr/bin/fc-list`
when available. A separate browser may substitute its own fonts. The
terminal keeps its own font and does not draw the graphical borders.

As in Mudlet, every `.ttf` and `.otf` file in a package can be used by the
scripts of that game, wherever it is in the package. Nothing has to be
called for that: the names are in `getAvailableFonts()`, `setFont` takes them,
and so does `font-family` in the style sheet of a label. They do not change
the menus of M\*st. A font can have at most 16 MB. All packages
of a game together can bring 64 fonts with 64 MB. Font collections
(`.ttc`, `.otc`) are not read.

The border color fills the space reserved by the main console borders.
Each component must be between 0 and 255. The initial reported color is
black and the renderer keeps the theme background until a color is set.
