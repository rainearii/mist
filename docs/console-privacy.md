# Lua console reads and OSC 8 visibility

Mist replaces a closed spoiler or a currently hidden OSC 8 label with spaces
in `getCurrentLine`, `getLines` and `getSelection`. A hidden link with
`wholeline` blanks the entire stored row, even a selection outside the link.
The buffer keeps metadata for the latest 256 links. When it evicts a link
that was masked, hidden or could still become hidden, it remembers the ID
(the latest 4096 such IDs, and every ID older than those) and keeps blanking
the cells carrying it. An evicted ordinary link keeps its text; only its
action is gone. Each UTF-16 code unit becomes one space so that
selection offsets, lengths and subsequent edits still line up.
`selectString` searches this same text. Revealing a spoiler makes its text
available on the next read.

`copy` and `cut` apply the rule when filling Mist’s internal clipboard.
A hidden span loses any overlapping local action as well as its text.
`paste`, `pasteWindow` and `appendBuffer` receive that saved copy.
Later changes to the source link’s visibility do not update existing copies.

This limits accidental disclosure through console reads. Trusted triggers
still receive the original input through `line` and their captures. Scripts
can retain or output that input independently. These rules apply to OSC 8
and do not change ANSI concealment, speech controls or recording settings.

## Upstream comparison

At Mudlet `e78d575`, `TLuaInterpreterUI.cpp` reads the buffer line directly
for `getCurrentLine`. In `TConsoleModel.cpp`, `lines`, `selection` and
`selectString` also use the stored text. The clipboard operations in
`Host.cpp` call `TBuffer::copyInto` and `cutInto` in `TBuffer.cpp`, where
the copied substring comes from the raw line. Mist deliberately applies
the visibility rules above to those Lua APIs.
