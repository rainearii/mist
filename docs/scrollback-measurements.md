# Scrollback cost at 100,000 lines

Measurements from December 2026. A page of the main console held 400 rows
until 28 December and holds 200 since.

## Release build on Windows, 28 December

Build 164 on Windows 11, with a local game that sends everything at once. Time until
the last line is on the screen, median of three runs.

| Text | Build 159 | Build 164 |
| --- | ---: | ---: |
| 200,000 plain lines | 2.03 s | 0.64 s |
| 20,000 coloured lines | 0.52 s | 0.19 s |

## Debug build, 21 December

Measured on Linux at `2e8da34`, in a shared build
container. These are debug build timings. Other builds were active, so use
them to estimate orders of magnitude and compare shapes, not as release
latency targets.

### Receive and retain

A fresh local Session per workload received 100 complete lines per call
to `receive`, draining `take_display` after each call. Wrapping was off,
capacity 110,000 rows, trim batch 1,000. Each plain line was 80 ASCII x's.
Each coloured line had 64 runs of 16 zero-padded decimal digits with
SGR foreground indices 16 through 79 and a final reset. Both ended in LF.
Identical neighbouring formats exercise sharing. Distinct styles on every
line, trimming and live triggers would be different workloads.

| Rows added | Plain seconds | Plain µs/row | 1,024 coloured characters seconds | Coloured µs/row |
| --- | ---: | ---: | ---: | ---: |
| First 10,000 | 2.08 | 208 | 6.12 | 612 |
| Next 40,000 | 2.83 | 71 | 21.04 | 526 |
| Final 50,000 | 3.13 | 63 | 40.24 | 805 |

### Snapshot and display

For each checkpoint, time 31 calls to `snapshot::lines` plus JSON
serialization. Values are median / p95 milliseconds. Page sizes stayed
constant across checkpoints.

| Page | JSON bytes | 10k | 50k | 100k |
| --- | ---: | ---: | ---: | ---: |
| Plain, 400 rows and spans | 87,601 | 12.7 / 13.3 | 14.6 / 15.4 | 13.3 / 14.5 |
| Coloured, 64 rows and 4,096 spans | 630,913 | 57.2 / 81.6 | 55.7 / 60.8 | 70.6 / 140.7 |

In headless Chromium 161.0.8219.4 at 1180 × 760, replay the final JSON
page on the loopback console. Alternate the first character of every row
and immediately repeat the same page. Time each `renderLog` call including
its scroll layout read with `performance.now()`. Check row count and text,
discard five pairs and measure 21. Network, JSON parsing and compositor
paint are outside these intervals.

| Page at 100k | Replace every row, ms | Repeat unchanged, ms |
| --- | ---: | ---: |
| Plain | 20.0 / 34.0 | 0.6 / 4.6 |
| Coloured | 59.8 / 73.3 | 1.5 / 5.8 |

The final coloured block was slower per line than the middle block.
Neither series shows sustained growth proportional to history length.
No clearly super-linear path emerged in this run. The expensive case is
replacing thousands of styled spans at once. A follow-up should vary span
count at fixed text length and repeat on an idle machine.

## Read-ahead removed

On 28 December 2026 the read-ahead worker described below was taken out.
It started only when a read ended exactly at a line end and held 16 lines,
so real bursts, read 8 KB at a time, never used it. Made to start for them,
it was slower: 20,000 lines of 16 coloured pieces took 0.31 s with it and
0.14 s without on Linux, 0.19 s and 0.15 s on Windows, and with 100
triggers 0.22 s and 0.18 s on Windows. The two sections below are history.

## Release build and read-ahead

Repeated the same 100-line receive calls on Linux at `3cccc14` using
`cargo build --release`, one run per cell. An experiment-only switch
disabled the worker at the eligibility check without changing the input
boundaries. The active case installed a Lua `tempRegexTrigger("^.", ...)`
that incremented a counter. All active runs asserted 100,000 firings.
All runs verified 100,000 completed lines and the trailing empty row.

| Input | Trigger | Read-ahead | Total seconds | µs/row | ns/wire byte |
| --- | --- | --- | ---: | ---: | ---: |
| Plain | Off | On | 0.845 | 8.45 | 104.3 |
| Plain | Off | Off | 0.667 | 6.67 | 82.3 |
| Colour | Off | On | 5.582 | 55.82 | 33.4 |
| Colour | Off | Off | 6.703 | 67.03 | 40.2 |
| Plain | On | On | 0.959 | 9.59 | 118.4 |
| Plain | On | Off | 0.747 | 7.47 | 92.2 |
| Colour | On | On | 4.577 | 45.77 | 27.4 |
| Colour | On | Off | 6.152 | 61.52 | 36.9 |

The denominator includes LF and ANSI escapes, 81 bytes per plain line
and 1,669 per coloured line. Read-ahead took 27–28% longer for short
plain rows and 17–26% less time for long coloured ones here. Coloured
rows cost under half as much per wire byte in each paired comparison.
This did not reach the 10× per-byte profiling threshold. These single
runs are sensitive to scheduling. They cannot establish that adding
a trigger speeds up processing or predict the crossover point.

## Repeated release comparison

On 21 December 2026, repeated the release measurement at `993e409`
and again with the ESC eligibility check. Each cell is the median in
µs per row followed by the minimum and maximum of five runs. Each run
received 100,000 rows, in 100-row calls, with the same Lua counter and
line-count checks as above. The order of the two modes alternated by run.
The forced serial control bypassed the eligibility check in each build.

| Lines | Trigger | Old default | Old serial | New default | New serial |
| --- | --- | ---: | ---: | ---: | ---: |
| Plain | Off | 7.43 (7.01–7.92) | 5.92 (5.35–6.07) | 5.79 (5.32–6.53) | 6.19 (5.23–6.37) |
| Plain | On | 10.34 (9.97–12.30) | 8.06 (7.84–8.95) | 8.21 (7.89–19.00) | 8.07 (7.87–8.85) |
| Colour | Off | 52.33 (47.19–55.21) | 62.34 (58.55–69.09) | 50.51 (47.89–58.52) | 59.18 (58.33–62.98) |
| Colour | On | 48.33 (46.88–55.29) | 64.00 (62.47–65.48) | 46.94 (46.54–54.80) | 62.82 (61.71–69.09) |

Previously, even a short plain burst opened a worker thread and a bounded
channel and transferred one prediction per line. The plain medians were
slower than the serial control with and without a trigger, and the ranges
did not overlap. The new default bypasses all of that machinery when
the burst contains no escape byte. The styled workload retains read-ahead.
These timings measure the combined cost. They do not separate thread
startup from per-line channel and format costs or establish performance
for every possible mixture of text and control sequences.
