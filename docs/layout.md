# Responsive Geyser layouts

Use the console surface for layout calculations. Its size excludes docked
panels. Display zoom and high-density screens can change how many physical
pixels each CSS pixel occupies.

```lua
assert(setAdaptiveLayout("navigation", true))
local status = Geyser.Label:new{name="travelStatus", x=8, y=8, width=150, height=32}
status:echo("Ready to travel")
local function layout()
  local info = getMainWindowInfo()
  local width, height = status:getSizeHint()
  local target = info.pointer == "coarse" and 48 or 24
  status:resize(math.min(width + 20, math.max(1, info.width - 16)), math.max(height, target))
end
registerAnonymousEventHandler("sysWindowResizeEvent", layout)
registerAnonymousEventHandler("sysMainWindowClassChanged", layout)
layout()
```

The graphical client reports its actual window size even if no package
calls `setAdaptiveLayout`. Each owner can withdraw its declaration with
`setAdaptiveLayout(owner, false)`. Declarations last until the profile closes.
Startup scripts and terminal sessions see a 1024 by 768 virtual surface.
The browser supplies measurements after it connects.

`getMainWindowInfo()` returns a fresh table. Width and height use the
same units as `getMainWindowSize()`. The CSS pixel scale is 1. The
`devicePixelRatio` field reports the physical to CSS pixel ratio.
`pointer` is `coarse` or `fine`, and `hover` indicates hover support.

| Field | compact | medium | expanded |
| --- | --- | --- | --- |
| widthClass | below 600 | 600–839 | 840 and above |
| heightClass | below 480 | 480–899 | 900 and above |

Square and taller surfaces report `portrait`. Wider surfaces report
`landscape`. When a class, orientation or device property changes,
`sysMainWindowClassChanged` follows `sysWindowResizeEvent`. Both handlers
see the new measurements. Live games and replay windows share this behavior.

## Requesting a game surface size

```lua
function handleWindowResizeEvent()
  local width, height = getMainWindowSize()
  moveWindow("travelStatus", math.max(0, width - 180), height - 56)
end

local accepted, reason = setMainWindowSize(720, 510)
if not accepted then echo(reason .. "\n") end
```

The desktop client queues the latest request and waits for the first WebView
measurement. It adjusts the enclosing window, allowing for panels and controls.
A true result means the request was accepted. The final size depends on the
window manager, monitor work area, minimum window size and responsive layout.
Maximized, minimized and fullscreen windows stay in their current state.
A private child-process pipe carries the requests. The game page receives
no native window permissions.

A standalone browser returns `nil, reason`. In a terminal the call changes
the virtual layout immediately, leaving the terminal and network grid alone.
Use integer dimensions from 1 through 16,384 pixels on each axis.
Mist bounds the requested surface before dispatching resize events so
scripts use the same pixel range in terminal and desktop layouts. This
is a client policy. Mudlet's headless host measures the font and checks
for 1 through 65,535 columns and rows, so it can accept wider surfaces.

Define `handleWindowResizeEvent()` to run after the surface dimensions change
and before `sysWindowResizeEvent`. The event receives the name, width, height
and `"main"`. Grid or device changes can also trigger the event while the
dimensions stay constant. A failing hook is logged and event handlers still run.
Avoid making a second resize request in the hook. The terminal rejects nested
size changes.

## Measuring widgets and artwork

- `getWindowGeometry(name)` returns x, y, width and height from the widget
  model, relative to its parent. The main window starts at 0, 0.
- `getLabelSizeHint(name)` estimates the unwrapped content dimensions using
  the fixed-pitch font metrics from `calcFontSize`, Unicode column widths,
  a single font size and explicit line breaks. Mixed styles, proportional
  fonts, padding and embedded images can change the rendered size.
- `getImageSize(path)` probes local PNG, GIF, JPEG, WebP, BMP and ICO
  metadata. SVGs use positive numeric or px dimensions, falling back to
  the viewBox. Files are limited to 16 MiB. Relative paths resolve from
  the working directory. This query does not grant browser access to a file.

## Rearranging tabs

In a built-in `Geyser.TabWindow` or `Adjustable.TabWindow`, drag a header
with the left mouse button and release over another header in the same
bar. The pressed tab becomes active and moves to the destination slot.
The pages and their contents stay intact.

Drop the header well above or below the bar to detach the tab into a floating
frame. Close the frame to put it back. Scripts can call
`deck:detachTab(name, x, y)` and `deck:attachTab(name)`. Detached tabs are not
remembered: `deck:save()` keeps only the order and the active tab.

Call `deck:save()` to remember the order and active tab. After creating
the same named window and its tabs on a subsequent launch, call
`deck:load()`. Missing tabs are skipped and new ones go at the end.
Dragging alone does not write to disk.

Both methods accept an optional slot and a directory ending in a path
separator. For example, `deck:save(1)` and `deck:load(1)` share
`AdjustableTabWindow/TabWindowTabs1.lua` in the profile. Windows with
different names can use the same file. Use trusted layout files only.
The save operation reads existing settings with Lua's `table.load`
before updating the window's entry.
