# Named temporary triggers

Use `tempComplexRegexTrigger` for a trigger that needs several alternatives,
ordered conditions, global matching or highlighting. The following example
pairs an item name with a later price. The first complete pair expires the
trigger.

```lua
local function price()
  echo(multimatches[1][2] .. " costs " .. multimatches[2][2] .. "\n")
end
local function add(pattern)
  return assert(tempComplexRegexTrigger("price", pattern, price,
    1, 0, 0, 0, 0, "#66ddff", "transparent", 0, 0, 3, 1))
end
add("^Item: (.+)$")
local id = add("^Price: ([0-9]+)$")
feedTriggers("Item: tea\nPrice: 15\n")
```

Each call with the same name creates a new temporary trigger, appending
the pattern to the previous temporary trigger's list. Use the latest ID
or the name with `killTrigger`. The latest callback and options apply to
all patterns. Replacement discards partial matches and children. An invalid
regex leaves the previous trigger intact. Permanent triggers with the same
name remain separate.

## Arguments in order

| Position | Meaning |
| --- | --- |
| 1–3 | Name, pattern and callback function or Lua source |
| 4 | Numeric multiline flag. Zero selects the first matching alternative. Nonzero requires every condition in order and fills `multimatches`. |
| 5–6 | Pass two zeros for regex matching. With two nonnumeric values the pattern itself must specify ANSI colours, for example `ANSI_COLORS_F{001}_B{IGNORE}`. Channels accept 0–255, DEFAULT or IGNORE. |
| 7 | Numeric filter flag. A nonzero value forwards captures to child triggers. |
| 8 | Numeric match-all flag. A nonzero value collects successive regex matches on the same line. |
| 9–10 | Highlight foreground and background. Use a named colour from `color_table`, six-digit hex, or a number or `"transparent"` to leave a channel unchanged. Capturing groups narrow the painted text. |
| 11 | [Local sound file](media.md) or 0 for silence. |
| 12 | Fire length, in extra lines the trigger stays open |
| 13 | Line delta. Zero matches every condition on one line. A positive value allows that many subsequent nonempty lines. |
| 14 | Optional positive expiry count. A callback returning true preserves the remaining count. A callback error consumes a firing. |

The regex engine has the same limitations as `tempRegexTrigger`.
Named temporary triggers last only for the session. A permanent child of a
temporary parent cannot be saved with `--automation` while attached.
