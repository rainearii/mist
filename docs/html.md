# Main console insertion and label links

Mudlet's legacy `insertHTML(text)` passes its argument to the same plain
text insertion path as `insertText(text)` in the main console. It takes no
window name and returns no values. Tags and entities remain literal. Use
[console formatting](format.md) to insert styled text.

## Clickable text inside a label

Use quoted targets in a Geyser label to send a game command immediately
or prefill the main command line. This example leaves a trailing space for
the player's message.

```lua
local nav = Geyser.Label:new{name="nav", x=20, y=30, width=260, height=50}
nav:echo([[<a href="send:look">Look</a> · <a href="prompt:say ">Speak</a>]])
nav:setLinkStyle("cyan", "#ff00ff", false)
tempAlias("^forgetlinks$", function() nav:clearVisitedLinks() end)
```

Click a link or focus it and press Enter. The client checks that its target
is still present in the visible label. Links are inactive during password
entry and while disconnected. A `send:`
link follows the ordinary command path, including aliases.

Point at a link, or move to it with Tab, to see what it does: `Send: look` or
`Type: say `. The label's own tooltip comes after that. A target with hidden
characters, such as ones that reverse the text, stays plain text.

- `setLinkStyle(name, normalColor, visitedColor, underline)` accepts CSS
  color names and hex colors. Underlining defaults to true. Visits are
  tracked when a visited color is configured. A label stores up to 128
  visited targets in the running profile.
- `clearVisitedLinks(name)` forgets visits for one label.
- `resetLinkStyle(name)` restores the default style. The corresponding
  Geyser methods omit the label name.

The renderer constructs plain text and styled spans. Only `send:` and
`prompt:` targets are interactive. External URLs and Lua source in anchor
tags stay inert. Put `href` first, use a single space after `a`, and quote
the target without spaces around the equals sign. Each label can contain
up to 64 active targets of 1,024 bytes each in up to 8,192 bytes of markup.

## Text from the game

Labels read HTML, so a line that another player wrote can bring its own link into
your label. Pass such text through `escapeHtml` to show it exactly as it came:

```lua
tempRegexTrigger("^(\\w+) tells you: (.*)$", function()
  nav:echo("<b>" .. escapeHtml(matches[2]) .. "</b>: " .. escapeHtml(matches[3]))
end)
```

`escapeHtml(text)` returns the text with `&`, `<`, `>` and both quotes written as
entities, so it is also safe inside a quoted link target. Mudlet does not have this
function. For a package that should run there too, define it if it is missing:

```lua
escapeHtml = escapeHtml or function(text)
  return (tostring(text):gsub("[&<>\"']", {["&"]="&amp;", ["<"]="&lt;", [">"]="&gt;", ['"']="&quot;", ["'"]="&apos;"}))
end
```
