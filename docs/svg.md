# SVG label artwork and cursors

A Geyser label can show a tinted, rotated SVG beneath its text. This example
assumes a trusted startup package called Compass has written `arrow.svg`
directly in its profile package directory.

```lua
local icon = Geyser.Label:new{name="bearing", x=20, y=30, width=96, height=96}
assert(icon:setSvgTint("#f5a031"))
assert(icon:setSvgRotation(45))
assert(icon:setSvgShear(0.1, 0))
assert(setBackgroundImage("bearing", getMudletHomeDir() .. "/Compass/arrow.svg"))
icon:echo("NE")
assert(icon:setCursor("PointingHand"))
icon:setClickCallback(function()
  icon:resetSvgTransform()
  icon:resetSvgTint()
  icon:resetCursor()
end)
```

The global functions take the label name first. `setSvgTint` accepts RGB
components from 0 to 255, a six-digit hex string or a name in Lua's
`color_table`. Tint replaces the visible colors and preserves transparency.
`setSvgRotation` takes clockwise degrees. `setSvgShear` takes horizontal
and vertical factors. Both transforms use the label center. The label
clips artwork that extends beyond its edges. Text and click targets stay put.

`resetSvgRotation` and `resetSvgShear` undo one operation.
`resetSvgTransform` clears both while preserving the tint.
`resetSvgTint` restores the SVG's colors. Replacing the background preserves
these settings. Raster images ignore them.

`setLabelCursor` accepts names from `mudlet.cursor`, numbers 0 through 21,
or -1 to reset. `resetLabelCursor` also restores the default.
`setLabelCustomCursor(name, path, x, y)` requests an image with an optional
hotspot in pixels. Use a small PNG and specify both coordinates for
consistent positioning. Cursor shapes and size limits depend on the
browser or WebView. Click-through labels leave the cursor alone.

Images use the same authenticated artwork endpoint as package backgrounds.
The host serves registered artwork, PNGs from trusted startup archives and
generated SVGs in the package directory or one named subdirectory. Both
embedded PNG and generated SVG files are limited to 2 MiB each. Labels
accept up to eight quoted `<img src="..." width="16" height="16">` elements
with absolute local paths. Windows drive paths can use either separator.
Local file URLs are decoded once and resolved through the same approved
artwork list. The renderer ignores remote URLs and scripts. A successful Lua setter records a request. The browser can still
reject an unauthorized path or an image it cannot decode.
