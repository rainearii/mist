# Application styles for the game console

Use `setAppStyleSheet(sheet[, tag])` to set shared defaults in the browser
or desktop game console. Each call replaces the previous sheet. Pass an
empty string to restore the original defaults. A widget's own style sheet
continues to take precedence.

```lua
registerAnonymousEventHandler("sysAppStyleSheetChange", function(_, tag, profile)
  echo(profile .. " changed the theme to " .. tag .. "\n")
end)

assert(setAppStyleSheet([[
  TConsole { background-color: #122331; }
  QLabel, TCommandLine { color: #dce6ef; }
  QLabel#health { border: 1px solid #78c4a0; }
  QToolButton { background: rgba(30, 55, 80, 220); }
]], "night"))

tempAlias("^untheme$", function()
  setAppStyleSheet("", "default")
end)
```

The call returns true and raises `sysAppStyleSheetChange` with the tag
(an empty string if omitted) and the source profile name. The event also
fires on reset. The setting lasts for the process. All graphical views
attached to the profile receive it. Separate client processes do not share
themes. The terminal can raise the event but does not render styles.

## Supported rules

| Qt selector | Target |
| --- | --- |
| `QWidget`, `*` | All targets below |
| `TConsole`, `TTextEdit` | Game output and miniconsole backgrounds and text defaults |
| `QLabel`, `TLabel` | Package labels |
| `QLineEdit`, `TCommandLine` | Main command input and package command lines |
| `QTextEdit`, `QPlainTextEdit` | Package text editors |
| `QScrollArea` | Package scroll boxes |
| `QDockWidget` | User window title bars |
| `QToolBar` | Package button bars |
| `QToolButton`, `QPushButton`, `QAbstractButton` | Package buttons |

Use `#name` or `QLabel#name` for exact, case-sensitive names consisting of
letters A–Z or a–z, digits, underscores and hyphens. Both main command input
and game output use the name `main`. Comma-separated lists work. Named
rules take priority, and later rules win ties. A sheet containing only
declarations applies to every supported target.

The widget renderer accepts foreground `color`, solid or gradient `background` or
`background-color`, `font-size`, `font-weight`, `font-style`, `text-align`,
`text-decoration`, `qproperty-alignment`, `border` and `border-radius`.
Use px or pt for sizes, and a pixel width, solid/dashed/dotted style and
color for borders. Integer alpha in `rgba` runs from 0 to 255. Explicit
console text colors and individual font settings can override defaults.
It also applies `padding`, `margin` and minimum or maximum `width` and `height`.
Use px for these.

A border may also target a single edge, such as `border-bottom`. Use
`none` or `0` to remove it. Set individual corners with properties such
as `border-top-left-radius`.

## Interactive label states

Geyser labels support `:hover`, `:pressed` (left mouse button) and
`:focus` in application and individual label sheets. Use `!` to negate
a state. Combine states to require all of them. Among selectors with
the same object name, those testing more states win. A label's own
declarations still take priority over shared rules.

```lua
local nextPage = Geyser.Label:new{name="nextPage", x=10, y=50, width=100, height=32}
nextPage:echo("Next")
nextPage:setClickCallback(function() echo("Next page chosen\n") end)
nextPage:setStyleSheet([[
  QLabel { color:white; background:#263544; }
  QLabel:hover { background:#344e62; }
  QLabel:hover:pressed { background:#162534; }
  QLabel:focus { border:2px solid orange; }
  QLabel:!focus { border:2px solid transparent; }
]])
```

Styles do not enable pointer events or keyboard focus by themselves.
Use a click callback for an interactive button. Click-through labels
continue to let input pass to underlying content.

Tab to a label button and press Enter to activate it once. Holding Space
shows its `:pressed` style. Release Space to activate the button, or move
focus away to cancel. Keyboard activation uses the centre of the label
and supports release-only callbacks. Holding a key does not repeat the
command. Links inside labels use Enter independently of the button.
During hidden input or a disconnect, label actions leave the tab order.

## Gradients

Both shared styles and individual widgets accept Qt gradients. For
example, to fill the middle half of a label with a vertical transition
and extend the endpoint colors to the top and bottom, use

```lua
local gauge = Geyser.Label:new{name="energy", x=10, y=40, width=180, height=30}
gauge:setStyleSheet([[
  background: qlineargradient(x1:0, y1:0.25, x2:0, y2:0.75,
              stop:0 rgba(255,220,128,255), stop:1 #98510c);
  border: 1px solid #ffddaa;
  border-bottom: none;
  border-top-left-radius: 6px;
]])
```

- `qlineargradient` takes `x1`, `y1`, `x2`, `y2`. Horizontal, vertical and
  corner-to-corner fills follow the widget as it resizes. Other angles
  approximate a square widget.
- `qradialgradient` takes `cx`, `cy` and `radius` as fractions of width and
  height. The focus stays at the center even when `fx` or `fy` is supplied.
- `qconicalgradient` takes `cx`, `cy` and `angle` in degrees counterclockwise
  from the right.
- Linear and radial fills support `spread:pad`, `spread:repeat` and
  `spread:reflect`. Supply 2–64 color stops with positions between 0 and 1.
  A gradient value is limited to 4096 characters.

## Limits

Only the first 256 selectors are considered. Sheets over 64 KiB return
nil and a diagnostic, leaving the previous theme intact. The renderer
ignores unsupported selectors and properties, including non-label pseudo-states,
position and size (`left`, `top`, `width`, `height`) and image URLs. Styles never target the launcher, host
controls, password field or confirmation dialogs.
