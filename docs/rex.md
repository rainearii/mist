# Lua regular expressions

M*st exposes the same module as global `rex` and through
`require("rex_pcre2")`, `require("rex_pcre")`, and `require("rex")`.
`rex.version()` reports the linked PCRE2 version. `rex.config()` returns its
build settings. `rex.flags()` lists the supported option values. Both table
queries accept an existing table to populate.

```lua
local f = rex.flags()
local word = rex.new("(?<name>[a-z]+)", f.CASELESS)
local first, last, group = word:tfind("42 Gold")
assert(first == 4 and last == 7 and group.name == "Gold")
assert(not word:find("42 Gold", 1, f.ANCHORED))
```

* `match`, `find`, `gmatch`, `split`, `count`, and `gsub` accept numeric
  execution options after their compile options. String compile flags are
  `imsxJnU`. The compiled methods `find`, `match`, `tfind`, and `exec` take
  execution options after the starting position. Positions are one-based,
  inclusive byte offsets. Unmatched captures are false.
* `r:patterninfo()` and `r:fullinfo()` return fresh tables with capture
  counts, option masks, size, minimum length and lookbehind information.
* `r:dfa_exec(text, start, flags, slots, workspace)` returns the first
  position, an array of possible end positions, and a result count.
  A zero count signals truncation and -2 signals a partial match.
  Slots hold pairs of offsets (2–131072 slots). Workspace is measured in
  integers (1–65536). Both default to 100. DFA syntax restrictions apply.
* A function in place of the fourth argument of `rex.gsub` receives the
  start, end, and proposed replacement. Return false to skip, true to
  accept, or a string to override. A second return value of true accepts
  subsequent replacements automatically. A number limits subsequent
  automatic replacements to that many matches.

## Text and binary data

M*st matches valid UTF-8 as Unicode text by default. Offsets and captures
must land on code point boundaries in this mode. Invalid UTF-8 patterns
or subjects select byte mode automatically. A compiled pattern can be used
with both kinds of subjects. Its metadata describes the original compilation.
Use `rex.flags().NEVER_UTF` for consistently byte-oriented processing even
if a binary buffer happens to be valid UTF-8. Use `rex.flags().UTF` to reject
invalid UTF-8 instead of trying a byte pattern. Some Unicode-only constructs
cannot be compiled in byte mode.

```lua
local f = rex.flags()
local bytes = string.char(255, 0, 128)
assert(rex.match(bytes, "(...)") == bytes)
assert(rex.count("é", ".") == 1)
assert(rex.count("é", ".", f.NEVER_UTF) == 2)
```

## Optional compilation and character tables

Use `r:jit_compile()` to request PCRE2 just-in-time compilation of a compiled
pattern. The default is `JIT_COMPLETE`. The option also accepts bit masks
containing `JIT_PARTIAL_SOFT` and `JIT_PARTIAL_HARD`. Success returns true
and refreshes `r:patterninfo().JITSIZE`. Unsupported requests return false
and a diagnostic. The pattern remains usable with the interpreter. Pass
`NO_JIT` as an execution option to skip JIT for one search. Binary fallback
patterns created for invalid UTF-8 subjects continue using the interpreter.

`rex.maketables()` captures the current locale's PCRE2 character tables.
Pass the returned userdata as the third argument to `rex.new` or after the
execution options in a module search. Each compiled expression keeps the
tables alive. The locale strings `"C"` and `"POSIX"` select PCRE2's built-in
tables. Unicode properties take precedence over byte character classes in
Unicode mode.

## Differences from Lrexlib 2.9.2

The bindings reject disabling UTF checks and omit arbitrary locale
switching, raw memory buffers,
callout hooks, and restarting partial DFA searches. Compiled expressions are
Lua tables. Diagnostics and version labels differ. Only the options returned
by `rex.flags()` are advertised.

Run `cargo test -p mud-lua --test rex_compat --test library` to exercise
the compatibility cases and bundled Lua scripts.
