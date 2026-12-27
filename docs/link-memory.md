# Linked scrollback memory

On Linux, the console test process held 25,824 KiB of resident memory
after 100,000 linked lines, down from 50,188 KiB before the lifetime
change. The fixed version retained 9,000 links at every 10,000-line
checkpoint. RSS stayed level from 50,000 lines through 100,000.

| Lines appended | Old links | Old RSS (KiB) | New links | New RSS (KiB) |
| ---: | ---: | ---: | ---: | ---: |
| 0 | 0 | 9,292 | 0 | 9,472 |
| 10,000 | 10,000 | 20,788 | 9,000 | 23,128 |
| 20,000 | 20,000 | 25,444 | 9,000 | 24,476 |
| 50,000 | 50,000 | 37,516 | 9,000 | 25,824 |
| 100,000 | 65,535 | 50,188 | 9,000 | 25,824 |

Each run used a fresh debug test process and one Lua function per
`echoLink("look north\n", function() return n end, "look")`. The main
buffer has the default 10,000-row limit and trims 1,000 rows each time
the trailing empty row takes it over that limit. The old store saturated
at the 16-bit ID limit while registry handles continued accumulating.
The new per-link counters and callback ownership cost some memory in
the first batch.

The test expires unused registry keys, runs Lua collection and reads
`VmRSS` from `/proc/self/status` after every batch. These are single-run
whole-process figures including allocator retention. The baseline used
the link implementation in `2e8da34` with the same test added.

Run the benchmark alone from the workspace root.

```sh
CARGO_PROFILE_DEV_DEBUG=0 cargo test -p mud-lua --test console linked_scrollback_memory -- --ignored --nocapture
```
