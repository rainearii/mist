# Legacy game text

Use these encodings when a game sends DOS text, box drawing characters
or Medievia map tiles. UTF-8 remains the default. Choose **Server encoding**
in the desktop connection manager or pass `--encoding CP437` after the
host and port. The choice controls incoming game text and outgoing commands.

| Name | Example aliases | Character set |
| --- | --- | --- |
| CP437 | IBM437, 437 | Original IBM PC extended characters and box drawing |
| CP667 | Mazovia, 667 | Polish text and box drawing |
| CP737 | 737 | Greek text and box drawing |
| CP869 | IBM869, CP-GR | Greek text including Mudlet's euro sign at byte 0x87 |
| MEDIEVIA | M_MEDIEVIA | Medievia terrain, map symbols and private-use glyphs |

Names are case-insensitive. Mudlet's internal names with the `M_` prefix
also work. Lua reports the canonical name, which is the name used for
Telnet CHARSET matching. For example, a startup script can select Mazovia
before the game sends any text.

```lua
assert(setServerEncoding("Mazovia"))
assert(getServerEncoding() == "CP667")
```

Every byte below 0x80 keeps its ASCII meaning, including terminal controls.
For an undefined byte the client displays the Unicode replacement character
(U+FFFD). These slots are 0x80–0x85 and 0x93–0x94 in CP869, and 0x91 and
0xFF in MEDIEVIA. A command containing U+FFFD or any other unrepresentable
character is rejected in full. A font with the appropriate private-use
glyphs is needed to display Medievia terrain. No Medievia font is bundled.

See [server text and Telnet events](telnet.md) for switching encodings,
reconnects and protocol messages.

## East Asian character width

The console counts characters such as Ω as one or two columns depending
on the profile’s width setting. The default `auto` mode uses two columns
for GBK, gb18030, Big5, Shift_JIS, EUC-JP and EUC-KR. It uses one for
UTF-8 and the remaining encodings. For a UTF-8 game that uses wide
ambiguous characters, a startup script can override this choice.

```lua
assert(setConfig("ambiguousEAsianWidthCharacters", "wide"))
```

Use `narrow` for one column, or `auto` to follow server encoding changes
again. The setting affects future wrapping in all profile consoles and
the estimated text width returned by `getLabelSizeHint`. Existing lines
keep their breaks. Console selection offsets still use UTF-16 units.
Actual glyph widths depend on the font.

## Combined characters

Console wrapping keeps a base letter with its accents and keeps emoji
sequences such as 👩‍🚀 and 🇨🇦 together. If a single character needs two
columns in a one-column console, it gets the whole row. In the interactive
terminal, arrows, Backspace and Delete also operate on whole clusters.
Lua scripts still address the original UTF-16 units, including the formatting
on each unit. The terminal and font determine the actual rendered width.

## Credits

The five tables and aliases are adapted from
[Mudlet's TTextCodec.cpp at e78d575](https://github.com/Mudlet/Mudlet/blob/e78d575/src/TTextCodec.cpp),
copyright © 2020, 2024 Stephen Lyons. The original is licensed under the
GNU GPL version 2 or later. The Rust port uses the [GNU GPL version 3 or
later](../COPYING).

## Inspecting raw bytes from Lua

For a Lua string containing legacy UTF-8, use `utf8.codes(bytes, true)`
to iterate over byte offsets and numeric values, or
`utf8.codepoint(bytes, first, last, true)` to read a byte range. These
lax reads accept surrogate values and extended encodings up to
`0x7fffffff`. Truncated and overlong sequences still raise errors.
Strict reads require Unicode scalar values.

`utf8.char(0xd800)` and `utf8.escape("%xD800")` can construct a surrogate
in a Lua byte string. `utf8.reverse(bytes, true)` reverses byte groups
without validating them. Use `utf8.clean(bytes)` before displaying invalid
text. These functions leave the server encoding unchanged.
