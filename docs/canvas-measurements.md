# Canvas 2D map timings

21 December 2026 · Mist `8c5a93f` · Linux x86-64 · headless Chromium 161.0.8219.4

The largest of 233 Mudlet DAT inputs had 57 rooms in 9 areas and occupied
23,301 bytes. The selected file had SHA-256 prefix `87014c93a43cfde4`.
Each view used the live client snapshot at 100% zoom on an 800 × 600
sidebar canvas at device pixel ratio 1. Both views had zero map labels.

| Centre room | Rooms in snapshot | Mean paint (ms) | Median paint (ms) | p95 paint (ms) | Mean with readback (ms) | p95 with readback (ms) |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 14 (saved) | 5 | 0.226 | 0.2 | 0.4 | 0.587 | 1.2 |
| 14 | 5 | 0.167 | 0.2 | 0.3 | 0.432 | 0.6 |
| 14 | 5 | 0.431 | 0.3 | 1.5 | 0.845 | 2.5 |
| 1 | 8 | 0.236 | 0.1 | 0.6 | 0.583 | 2.5 |
| 1 | 8 | 0.143 | 0.1 | 0.3 | 0.404 | 0.6 |
| 1 | 8 | 0.181 | 0.1 | 0.3 | 0.503 | 0.9 |

Each row represents a fresh browser with 50 warm-up calls followed by
500 timed calls. Paint covers `paintMap` on the same snapshot. The second
interval starts at the same point and includes `getImageData(0, 0, 1, 1)`
after painting. Timings exclude loading, snapshot generation and screen
presentation. Other builds ran on the host during measurement.

## Large maps with several floors

23 December 2026 · Mist `2a26184`, release build · Linux x86-64 (WSL2) ·
headless Chromium at 1280 × 800 · synthetic maps from `ui/map-bench.mjs`

| Measure | 200 rooms | 48,000 rooms (6 areas, 5 floors) | 28,800 rooms (1 area, 2 floors) |
| --- | ---: | ---: | ---: |
| 40 lines sent 5 ms apart, all shown | 274 ms | 273 ms | 269 ms |
| Walk one room, median | 138 ms | 138 ms | 139 ms |
| Walk one room and change it, median | 138 ms | 136 ms | 137 ms |
| First `getPath` | 0 ms | 48 ms | 22 ms |
| `getPath` after a new exit | 0 ms | 30 ms | 20 ms |
| `saveMap` | 0 ms | 13 ms | 9 ms |
| `loadMap` | 1 ms | 153 ms | 102 ms |
| Longest wait for a line around an autosave | 126 ms | 135 ms | 135 ms |
| Open the room atlas and draw it | 39 ms | 79 ms | 97 ms |
| Atlas 2D zoom, worst frame | 17 ms | 17 ms | 17 ms |

Walking takes the same time on every size because the client sends page
updates at most every 80 ms. The autosaved maps were 7.1 MB and 4.3 MB.

The atlas shows at most 8,192 rooms of an area: those with the lowest IDs,
plus the player's room and the focused room. It says "partial area" when it
leaves any out.

The 3D atlas was timed on emulated WebGL, so its figures are upper bounds.
With 48,000 rooms, switching to 3D took 156 to 702 ms, the median zoom
frame 16.7 ms and the worst 433 ms. With 28,800 rooms, switching took 3.7
to 6.2 s. A real graphics card has not been measured.

Each column is one run, made beside the others on the same computer. The
script reports timings and has no pass or fail limit. To repeat it:

```sh
CHROMIUM=... MUD_CLIENT=<release mist-client> node ui/map-bench.mjs [areas side floors] [3d]
```
