# Performance: how to measure, and the baseline

How to profile Darxen, what it measured on 2026-12-21, before any
optimisation, and what changed [after the first fixes](#after-the-first-fixes-2026-12-23).
Findings that look wrong are on the roadmap (`ROADMAP.md`, *Performance*).

## Switching it on

Profiling is off by default. Off, every hook costs one `bool` read (Dart) or
one relaxed atomic load (Rust), and nothing is allocated.

| How | What it switches on |
| --- | --- |
| `DARXEN_PROFILE=1` in the environment (desktop) | Dart and Rust |
| `--dart-define=DARXEN_PROFILE=true` (any platform, the web too) | Dart, which then switches Rust on |
| `DARXEN_PROFILE=1` for `darxen-render` | its Rust spans; a table on stderr and a trace in `DARXEN_PROFILE_OUT` (default `darxen-render-trace.json`) |

With it on, the app records:

* **Spans and moments** from Dart (`lib/src/perf.dart`: `Perf.span`,
  `Perf.instant`, `Perf.once`) and Rust (`crates/darxen_perf`:
  `darxen_perf::span`), on one clock (microseconds since the Unix epoch),
  merged into one trace. Rust's events are pulled over the bridge when the
  trace is written (`api/perf.rs`).
* **Frame timings** from the engine (`FrameTiming`): build (UI thread) and
  raster (raster thread) per frame.
* **Samples** every 250 ms: CPU % of the whole process (100 = one core;
  Linux/Android, from `/proc/self/stat`), resident memory, thread count.
* **Every request** to a data server, as a `net` span with its URL, bytes and
  status: Rust's HTTPS, FTP and AWS transports, the NWS API and archive
  fetches, and Dart's own `http` clients (warnings, site status, the web's
  radar files and Level II volumes).

Getting the trace out:

* **Desktop:** Ctrl+Shift+P writes it to `~/.cache/darxen/perf/trace-<time>.json`
  (or `DARXEN_PROFILE_OUT`).
* **Headless startup:** `DARXEN_PROFILE=1 DARXEN_PROFILE_EXIT_AFTER=20
  DARXEN_PROFILE_OUT=/tmp/startup.json build/linux/x64/auto/profile/bundle/darxen`
  writes it 20 s after launch and quits.
* **Web:** build with `--dart-define=DARXEN_PROFILE=true` and run
  `copy(darxenPerfExport())` in the browser console.
* **Scenarios:** `tools/perf.sh` (below).

A trace is a [Chrome trace](https://ui.perfetto.dev) (open it in Perfetto:
one track per Dart/Rust thread, frames on their own tracks, counters for CPU
and memory) with a `summary` beside the events. Compare runs with
`tools/perf_compare.py A.json [B.json]`.

## Event names

| Category | Names | Where |
| --- | --- | --- |
| `startup` | `main.start`, `rust.init`, `run_app`, `live.first_update`, `live.first_frames`, `first_frame_rasterized`, `radar.first_uploaded`, `map.first_asset_parsed`, `map.first_overlay_projected`, `map.first_cities`, `radar.first_paint` | milestones, each once |
| `net` | `GET`, `LIST`, `RETR` (args `via`: `https`, `ftp`, `aws`, `nws-api`, `iem`, `archive`, `dart`) | one request |
| `fetch` | `sync` (a cache sync: listed? downloaded?), `remote.lock` (one request waiting for its server's connection; `priority`: `newest` or `backfill`), `monitor.poll`, `monitor.emit_cached`, `fetch_latest` | Rust, per watched source thread (`darxen-monitor <site>/<product>`) |
| `decode` | `ffi` (Dart: the bridge call), `parse_radar_file` (Rust, whole), `read`, `parse`, `raster`, `texels` | one frame |
| `gpu` | `upload` | `ui.Image`s and shader for one frame |
| `map` | `asset_load`, `shapefile_ffi`, `parse_shapefile`, `project_ffi`, `project_cities`, `project_lines` (`tolerance_km`; Rust's part of `project_ffi`, with its grid) | overlays |
| `catalog` | `available_products` | |
| `mem` | `trim` | free memory given back to the system once decoding stops (Linux) |
| `storm`, `volume` | `parse`, `parse_storm_scene`; `build_ffi`, `build_volume` | |
| `radar` | `paint_new_sweep` | a sweep painted for the first time |
| `ui` | `select_site`, `select_product`, `previous_product`, `set_hd`, `set_smooth`, `toggle_storms`, `toggle_3d`, `source_active` | user actions |
| `phase` | one per scenario step | `perf_scenarios_test.dart` |
| `frame` | `build`, `raster` | engine timings |

The gap between `decode/ffi` (Dart, call to result) and
`decode/parse_radar_file` (Rust, inside) is the bridge: queueing for a
worker thread and copying the result.

## Scenarios

`app/integration_test/perf_scenarios_test.dart` drives the real app (real
network and cache, a profile build) through these steps, each a `phase`:

| Phase | What happens | `ready_ms` is |
| --- | --- | --- |
| `startup` | the app opens `PERF_SITE` (KTBW), reflectivity | to the first radar paint; `loop_ready_ms` to all 12 frames decoded |
| `idle` | 3 s, nothing | |
| `pan_2d` | a drag, one move per frame, 120 frames | |
| `zoom_2d` | zoom 1× → 6× → 1×, one step per frame | |
| `loop_2d` | the loop plays for 6 s | |
| `product.velocity_cold`, `product.cc_cold` | a product not shown yet | to the new picture |
| `product.reflectivity_hot`, `…_hot2` | back to the previous product (kept warm) | |
| `hd.off`, `hd.on` | super-resolution off, then on | |
| `smooth.toggle`, `smooth.toggle_back` | smoothing on and off | |
| `storms.on_cold`, `storms.off`, `storms.on_hot`, `storms.off2`, `storms.pan` | storm overlay | to the first scene |
| `3d.on`, `3d.rotate`, `3d.loop`, `3d.off` | the 3D view | to the first volume or echo tops |
| `site.second`, `site.second_pan`, `site.back` | another radar (`PERF_SITE2`, KMLB), then back | to the new picture |
| `idle_end` | 3 s, nothing | |

```bash
tools/perf.sh baseline            # warm cache: whatever ~/.cache/darxen holds
tools/perf.sh baseline-cold --cold  # an empty cache: everything fetched
tools/perf_compare.py app/build/perf/baseline.json app/build/perf/after.json
```

On an Android phone (`adb devices` for its serial), screen on and unlocked:

```bash
tools/perf.sh pixel-cold --cold --android <serial>  # uninstalls Darxen first
tools/perf.sh pixel-warm --android <serial>         # the cache the last run left
adb -s <serial> uninstall org.darxen.darxen         # when done
```

It takes the place of the Darxen installed there and stays afterwards (opened
by hand, it runs the scenarios again). Then install the real app again.

Network conditions and the weather at the radars change between runs:
compare runs made close together, and repeat a run before trusting a small
difference.

`--cold` points `XDG_CACHE_HOME` at an empty directory, so the GPU driver's
shader cache and fontconfig's cache start cold too, not only the radar data.

### Limits of the scenarios

* The test harness redraws continuously while the app is idle (`idle`,
  `idle_end`: 93 frames in 3 s in the baseline, 188 now that a frame takes
  under 16 ms): `LiveTestWidgetsFlutterBinding` asks for another frame after
  every one. The app itself redraws once a second, for the countdown. So a scenario's CPU % carries about one
  core of harness redrawing, and its frame counts in quiet phases mean
  little. Per-frame costs (build and raster ms) are still the app's. Measure
  idle with the app itself (`DARXEN_PROFILE_EXIT_AFTER`, after a fresh
  `flutter build linux --profile`).
* `ready_ms` is from the action to the first paint of a new sweep (or a
  storm scene, or a 3D volume); `loop_ready_ms` to every frame of the
  12-frame loop decoded. A hot switch shows its kept frames at once.
* Live data: the weather and the servers differ between runs.
* HD starts off on a phone, so `hd.off` has nothing to switch and waits out
  its 30 s: leave it out with `--dart-define=PERF_SKIP=hd.off`.
* `3d.*` shows echo tops, the default, not the Level II volume.

## Baseline, 2026-12-21

Linux desktop, profile build, Impeller (OpenGL ES), NVIDIA GTX 1080, a
1280×720 window. Commit `cfe039a` plus this instrumentation. KTBW base
reflectivity at startup, HD on (super-resolution, 1840×720 textures),
KMLB as the second site. Runs: `baseline-warm` (the normal cache), and
`baseline-cold` (`--cold`). The traces are not checked in
(`app/build/perf/`); rerun `tools/perf.sh` to get them.

### 1. Startup

The app on its own (three launches, warm cache, `DARXEN_PROFILE_EXIT_AFTER`)
and in the scenarios; ms after `main` starts:

| Milestone | App, 3 launches | Scenario, warm | Scenario, cold | Web (KATX, 2 loads) |
| --- | --- | --- | --- | --- |
| Rust and bridge loaded (`rust.init`) | 3–6 | 3 | 3 | 78–98 (`run_app`) |
| Cached window reaches Dart (`live.first_update`) | 74–81 | 29 | 29 (empty) | 616–808 |
| First frame drawn (no radar yet) | 102–188 | 41 | 127 | 573–669 |
| First frames listed (`live.first_frames`) | 74–81 | 29 | 541 (downloaded) | 616–808 |
| First radar texture uploaded | 297–325 | 306 | 650 | 789–981 |
| First map asset parsed | 357–429 | 348 | 695 | 994–1149 |
| First overlay projected | 407–463 | 386 | 729 | 1049–1221 |
| **First radar painted** | **844–889** | **801** | **1157** | **2006–2204** |
| Whole 12-frame loop decoded | – | 803 | 1535 | – |

The critical path, read off one launch's trace:

1. 0–5 ms: `RustLib.init` (3–6 ms), `runApp`.
2. ~10 ms: the monitor thread lists the cache (`monitor.emit_cached`, 1–9
   ms); the window reaches Dart at 30–80 ms. The network poll starts in
   parallel and does not block the first picture on a warm start (cold: the
   first frame arrives at ~540 ms, after three sequential AWS listing
   queries, 250 + 49 + 48 ms, and a 160 ms download).
3. ~100 ms: **all 12 cached frames are decoded at once** (10 bridge worker
   threads). Each takes 26 ms of Rust (`parse_radar_file`: bzip2 and
   parsing 22 ms, texels 3 ms), but 72–126 ms at the Dart end of the call
   (`decode/ffi`, p50), up to 250 ms: they queue behind each other.
4. ~170–360 ms: **12 texture uploads at once** (`gpu/upload`), 130–190 ms
   each, where one alone takes ~10 ms.
5. ~360 ms: only now, with the shown frame uploaded, does the view start
   the map (`SiteMapResource.load` needs the frame's site position): asset
   loads (20–100 ms), parsing in Rust (5–30 ms), projection (`project_ffi`
   p50 133–168 ms, 270 ms for counties), and the Dart line index
   (`overlay_index`, 100–200 ms per layer, on the UI isolate) and city
   labels (`city_layer`, 40–240 ms). `site_map` takes ~480 ms in all.
6. ~800–950 ms: first radar paint. The first frame with it builds in up to
   110 ms (the UI isolate finishing the map work).

So the first picture waits on the map, which waits on the first decode,
which shares the CPU with eleven decodes and eleven uploads nobody needs
yet. On the web the same path takes 2.0–2.2 s: there the map is slower
still (`asset_load` up to 1.1 s, `city_layer` 1.2 s, `site_map` 1.2 s), and
a decode costs 120–150 ms at the Dart end for 5–9 ms of Rust work.

### 2. Frame times

Per frame, ms. "Slower thread" is the larger of build and raster, what
limits the frame rate; over 16.7 ms misses 60 Hz.

| Phase (warm) | Frames | Slower thread p50 / p90 | Build p90 | Raster p50 / p90 | Over 16.7 / 33 ms |
| --- | --- | --- | --- | --- | --- |
| `idle` (harness redraws) | 94 | 32 / 34 | 0.4 | 32 / 34 | 94 / 21 |
| `pan_2d` | 57 in 2.3 s | 39 / 48 | 1.7 | 39 / 48 | 57 / 48 |
| `zoom_2d` (1× → 6× → 1×) | 123 | 17 / 22 | 1.3 | 17 / 23 | 62 / 4 |
| `loop_2d` | 208 in 6 s | 28 / 31 | 1.6 | 28 / 31 | 208 / 4 |
| `smooth.toggle` | 53 | 28 / 29 | 0.4 | 28 / 29 | 53 / 1 |
| `storms.pan` | 61 | 35 / 45 | 1.7 | 35 / 45 | 61 / 47 |
| `3d.rotate` | 67 | 33 / 35 | 0.8 | 33 / 34 | 67 / 23 |
| `3d.loop` | 157 | 33 / 37 | 2.8 | 33 / 37 | 157 / 70 |
| `site.second_pan` (KMLB) | 55 | 41 / 48 | 1.8 | 41 / 48 | 55 / 47 |

* **Every frame misses 60 Hz, on the raster thread.** Build stays under
  3 ms. Raster is ~28 ms for an unchanged view (loop, idle) and ~40–48 ms
  while panning: panning reaches about 25 frames a second. Zoomed in, raster
  halves (17 ms), so its cost follows what is in view, which points at the
  map's line layers (`drawRawPoints` of the whole hemisphere's segments per
  layer; Impeller tessellates strokes on the raster thread, and has no
  raster cache, so unchanged layers are drawn again every frame).
* **Idle:** the app redraws once a second (the "Next update" countdown,
  `NextUpdateLine`), and each of those frames costs the full ~32 ms of
  raster. CPU idles at ~5 % of a core (three launches, 10–25 s after start),
  RSS 540–590 MB.
* The 3D view rasters at 33 ms whether rotating or not.
* Smoothing costs nothing measurable (28 ms raster either way).

CPU (scenario, including the harness's ~1 core): 125–140 % in interactive
phases; 245–370 % for a few hundred ms at startup and site switches
(decodes and projections on all cores).

Memory: RSS 540–590 MB after startup, 650–700 MB with storms and 3D, up to
734 MB (warm) and 879 MB (cold run) after the second site, and 650–770 MB
at the end. It does not return to the startup level. The web page held
160 MB of JS heap at startup (the wasm memory is not counted).

### 3. Transitions

ms from the action to the new picture (`ready`) and to the whole loop
decoded (`loop`).

| Transition | Warm: ready / loop | Cold: ready / loop | Notes |
| --- | --- | --- | --- |
| Product, not shown yet (velocity) | 157 / 158 | 450 / 1238 | warm: cached files, a decode; cold: listing + download |
| Product, not shown yet (CC) | 101 / 103 | 492 / 1424 | |
| Back to the previous product (`` ` ``) | 18–82 / 20–83 | 24–35 / 26–37 | the warm controller: no decode |
| HD off | 61 / 63 | 442 / 1253 | another product (N0Q) |
| HD on | 18 / 20 | 21 / 23 | back to the warm one |
| Smoothing on / off | one frame | | a uniform: free |
| Storms on, first time | 18 (first scene) | 387 | all four products: 1–4 s (below) |
| Storms on again | 0 | 0 | scenes kept, but re-parsed (below) |
| 3D on (Level II volume) | 2273 | 3330 | 6–6.5 MB download (Dart `http`, ~1.6–2.6 s) + 370–400 ms decode in Rust |
| Another site (KMLB) | 600 / 601 | 994 / 1513 | the map is projected again (~480 ms) |
| Back to the first site | 611 / 614 | 615 / 655 | its map again: nothing kept |

Stutter: a site switch draws 5–6 frames in ~600 ms, with slower-thread p90
100–120 ms (the map work on the UI isolate and the raster of a new map).
Product, HD and smoothing switches stay at the usual 28–40 ms raster.

Hot switches are fast because one previous product is kept warm (its
watch and decoded frames). A cold switch's first picture is close to one
download plus one decode, but the rest of its loop waits on the shared
connection (section 4).

### 4. Data loading and fetching

| | Warm run | Cold run |
| --- | --- | --- |
| Requests (whole run, ~1.5 min) | 48 | 140 |
| Downloaded | 7.4 MB | 14.2 MB |
| HTTPS (tgftp) / AWS / Dart `http` | 29 / 14 / 5 | 87 / 47 / 6 |
| Request ms p50 / p90 / max | 80 / 337 / 1594 | 73 / 190 / 2649 |
| Most requests in flight at once | 3 | 3 |
| The same URL twice | none | none |
| Errors | 0 | 0 |
| Decodes at once (most) | 10 | 10 |
| Cache syncs at once (most) | 4 | 4 |

* **No duplicate requests**, and polling is sane: each watched product lists
  its server directory once per poll (cadence from its scan times), the
  cache is used (warm switches fetch nothing, or one listing), and requests
  to tgftp stay serial (one connection) as the server asks.
* **But every source shares one connection, under one lock** (`RadarCache`
  holds its remote in a `Mutex` for the whole sync, listing and downloads).
  Syncs of different sources wait for each other (`fetch/remote.lock`: p90
  0.7 s warm, 2.1 s cold, up to 3.0 s), even when one is for the AWS bucket
  and the other for tgftp. Turning storms on starts four syncs (58, 59, 61,
  141) that run one after another: the fourth finished 4.4 s after the
  toggle in one run. In an earlier run, switching HD off waited 2.2 s
  for CC's 12-file backfill to release the lock, so the new product's first
  picture took 2.7 s instead of ~0.4 s.
* Decode work is parallel (10 threads), and too much so at startup (above).
* Storm scenes are parsed again on every toggle: `storm/parse` ran 96–190
  times in a run, 48 times for one "storms on" with nothing new (each of
  the four watches restarts and reports its files one at a time, and each
  report changes every volume's file list).
* Rust decode per frame: `parse_radar_file` p50 26 ms (HD reflectivity,
  bzip2 dominated); `darxen-render` decodes the same files in 15 ms each
  on one thread (`render/frame` p50 23 ms, GIF encoding 35 ms a frame).

## After the first fixes, 2026-12-23

The first three findings below are fixed: map lines are drawn as meshes, the
map loads from the moment a site is chosen while decodes queue with the
shown frame first, and a server's connection is held for one request rather
than a whole sync. How: `ROADMAPPED.md`, *Performance: map lines, startup and
the connection lock*. Same machine, window and scenarios as the baseline;
`after-warm` is the finished code, `after-cold` was measured just before grid
indexing was sliced.

Slower of build and raster per frame, p50 / p90 ms, warm:

| Phase | Before | After | Over 16.7 ms |
| --- | --- | --- | --- |
| `pan_2d` | 39 / 48 (57 frames) | 10 / 12 (167 frames) | 57 → 0 |
| `zoom_2d` | 17 / 22 | 9 / 12 | 62 → 1 (44 ms) |
| `loop_2d` | 28 / 31 | 5 / 11 | 208 → 0 |
| `storms.pan` | 35 / 45 | 11 / 12 | 61 → 0 |
| `site.second_pan` | 41 / 48 | 11 / 14 | 55 → 1 |
| `3d.rotate` | 33 / 35 | 16 / 17 | 67 → 17 of 139 |

One layer at a time (panning at full range, raster p50): all layers 43 → 11
ms, the four line layers alone 43 → 5 ms. The GPU's clock follows its load, so
light frames vary between about 5 and 12 ms from run to run.

| ms | Warm: before → after | Cold: before → after |
| --- | --- | --- |
| First radar painted | 801 → 333 | 1157 → 594 |
| Another site, new picture | 600 → 249 | 994 → 502 |
| Back to the first site | 611 → 244 | 615 → 251 |
| HD off, new picture | 61 → 35 | 442 → 188 |
| `remote.lock` p90 / max | 727 / 985 → 236 / 291 | 2053 / 3018 → 255 / 438 |

* The app on its own reached the first radar paint in 342 and 389 ms (844–889
  before, though with another product). A third launch waited for the network,
  2.1 s, as it should: its newest cached 3-hour precipitation frame was too
  old to show.
* On a cold start the whole loop took a little longer (1535 → 1702 ms) in the
  one run compared: backfill now gives way to other sources' newest scans.
* Sources still wait their turn at tgftp, one request at a time as the
  server asks. A wait is now for a request or two, not a dozen files.
* 3D on took 3.8 s warm (2.3 before) and 3.9 s cold (3.3). That is the Level
  II download on the UI isolate, which takes that long with nothing else
  going on: see the roadmap.
* CPU over a whole run: 145 → 103 % warm. Peak RSS: 734 → 697 MB warm, 879 →
  822 MB cold. It did not come back down until the fixes below.
* The web build was checked by eye only, not timed.

## Map levels on demand, and memory, 2026-12-23

Two more findings fixed (`ROADMAPPED.md`, *Performance: map levels on demand,
and memory*). `after-*` are the runs of the section above, `map-*` the ones
with these changes; one run each.

| | Warm: before → after | Cold: before → after |
| --- | --- | --- |
| Another site, new picture (ms) | 249 → 116 | 502 → 413 |
| Back to the first site (ms) | 244 → 79 | 251 → 88 |
| Longest build while switching (ms) | 38 → 17 | 44 → 11 |
| First radar ready (ms) | 347 → 314 | 628 → 615 |
| Peak RSS (MB) | 697 → 478 | 822 → 594 |
| RSS at the end (MB) | 646 → 364 | 821 → 492 |

* Memory now comes back down after each burst of loading (337 MB idle after
  startup, 594 before). The app on its own settles at ~350 MB, ~490 before.
* Six short runs of the site switch gave 108–131 ms to another site and
  66–121 ms back, without the limit of two heaps. Three with it: 112–149
  and 79–105.
* Startup gained little: the first picture now waits for the city layer
  (`city_layer` ~275 ms), which is on the roadmap.
* 3D on varies with its download (3.8 s, now 5.5 s, warm): also on the
  roadmap.
* The memory figures are Linux's. Android and the web gain from the freed
  texels and the levels on demand, but have not been measured.

## Map layers as they arrive, 2026-12-23

The radar and the radar sites no longer wait for the map, and each map layer
shows when it is ready (`ROADMAPPED.md`, *Performance: map layers appear as
they arrive*). There is no `site_map` span any more; `map.first_cities` is a
new milestone.

The web's first visit (the national map, nothing cached), two runs each in
headless Chromium with software rendering, on a connection limited to 30
Mbit/s and 40 ms, from the local server, which compresses nothing:

| On screen after (s) | Before | After |
| --- | --- | --- |
| Welcome card | 4.7, 4.8 | 5.0, 5.1 |
| Radar sites | 10.7, 10.7 | 5.0, 5.1 |
| State lines | 10.7, 10.7 | 6.2, 6.2 |
| Map fully downloaded | 10.0, 10.0 | 12.0, 12.1 |

* The ~5 s before the welcome card are the app itself (CanvasKit, the Dart
  code, the fonts, the bridge), and still a blank page.
* The last row is the counties, which the national map doesn't show: layers
  now download in order of need rather than all at once.

Linux, `map-*` against `layers-*`:

* Cold start, first radar ready: 615 → 528 ms (one run each).
* Warm start: 314 → 314, 268 and 343 ms, so no change beyond the noise. The
  cities follow 50–85 ms after the radar.
* Another site 116 → 110 and 114 ms, and back 79 → 72, 71 and 80 ms: as
  before. (`layers-warm` had to download the second site's frames.)

## On a phone, 2026-12-23

A Pixel 6 (Android 17, 1080 × 2400, 90 Hz, so 11 ms a frame) on Wi-Fi, one
run each, HD off (the phone's default): `pixel-cold` and `pixel-warm`.

| ms | Cold | Warm |
| --- | --- | --- |
| First radar ready | 1591 | 195 |
| Whole loop | 2873 | 268 |
| Velocity, new picture | 3886 | 64 |
| Correlation coefficient, new picture | 5244 | 125 |
| Another site, new picture | 578 | 152 |
| Back to the first site | 135 | 123 |

| Frames | Build p50 / p90 / max (ms) | Raster p50 (ms) | Over 16 ms |
| --- | --- | --- | --- |
| `pan_2d`, warm | 2.3 / 10.6 / 36 | 7.2 | 6 of 176 |
| `loop_2d`, warm | 0.5 / 0.9 / 28 | 8.0 | 12 of 492 |
| `3d.rotate`, cold (no echo tops drawn yet) | 2.4 / 4.0 / 7.7 | 9.3 | 0 of 194 |
| `3d.loop`, warm | p90 16.7 | 40.5 | 117 of 117 |

* With its data cached the phone is as quick as the desktop.
* The bottlenecks are not the desktop's. There, line drawing, parallel decodes
  and the shared lock came first, and are fixed; what is left on the phone is
  its slower CPU building frames (pan, loop steps) and 2.6× the pixels (echo
  tops). The wait behind the notices is in the desktop build too, but HD, on
  by default there, comes from another server and hides it. The web's own
  costs (the bridge copying, uncompressed map files) don't appear here.
* Cold, it waits for the network. 1.2 s of the first 1.6 is the outage
  notices' listing, ahead of the radar's on the one connection. In the warm
  run that listing timed out after 15 s, and the newest scan waited with it.
  The products took longer because tgftp itself was slow (a listing took
  0.1–4.6 s).
* 3D is smooth until the echo tops arrive, then ~22 frames a second.
* Resident memory peaked at 595 and 614 MB, and ended at 495 and 482.

The app itself (a profile build of `main.dart`, KMLB):

* It opens in 380–450 ms (`am start -W`), 741 ms the first time after
  installing.
* Idle, it uses 5 % of one core. After a pan and a loop it goes just as
  quiet, unlike the scenarios.
* It holds 300–320 MB (PSS): ~110 of graphics, 65–90 of native heap.

For a CPU profile on a phone, start the app with `adb shell am start -n
org.darxen.darxen/.MainActivity --ez enable-dart-profiling true`; without it
the VM service answers "Profiler is disabled".

## The radar ahead of the notices, 2026-12-23

`ROADMAPPED.md`, *Performance: the radar first, and several requests at once*.
Checked on Linux with a cold cache at TTPA (a TDWR, so everything comes from
tgftp) through a local proxy that held the nationwide notice listing for 10 s
(`DARXEN_HTTPS_BASE`), one run:

* First radar painted at 1.05 s, and the whole loop at 5.5 s, both while that
  listing was still out. With one request at a time it would have held up
  whatever came after it.
* The notices were asked for 0.1 s after the first scan had arrived.
* At most 3 requests were out at once: the loop's backfill, the listing, and
  the radar's status.
* The proxy opens a new connection per request, so each took ~0.4 s, more
  than the app's own kept-alive ones.

The Pixel 6 again, over Wi-Fi: `pixel-after-cold`, `pixel-after-cold2` and
`pixel-after-warm`, against one run each before.

| ms | Cold: before → after | Warm: before → after |
| --- | --- | --- |
| First radar ready | 1591 → 785, 730 | 195 → 190 |
| Whole loop | 2873 → 1794, 1818 | 268 → 285 |
| Newest scan downloaded | 1561 → 746, 664 | 16841 → 529 |

* The warm run before had the notice listing hang for 15 s; it didn't hang in
  any of these (0.3–0.4 s), so that gain is the hang not mattering, shown by
  the proxy run above, more than a typical one.
* What is left of a cold start is mostly the first listing, ~0.5 s with the
  connection's setup.
* Nothing fell back to FTP, and there were no errors.

## Several downloads at once, 2026-12-24

`ROADMAPPED.md`, *Performance: loops fill faster, and slow connections get
there*. Linux, KTBW, an empty cache, live servers.

Twelve scans through `RadarCache::live`, release build, before and after run
in turn, three times each:

| ms | Before | After |
| --- | --- | --- |
| One loop from tgftp (N0Q) | 1287, 1114, 1112 | 712, 711, 715 |
| One HD loop (N0B) | 1093, 1047, 1075 | 704, 790, 710 |
| Four HD loops together, the last done | 3663, 3402, 3553 | 1065, 1077, 1053 |

A Level II volume in the app with 3D on (`tools/perf.sh`):

| | Size | Time |
| --- | --- | --- |
| Before, Dart `http` (`map-warm`, `map-cold`) | 3.1 MB | 4784, 4263 ms |
| After, Rust (`l2-rust`, one run) | 3.9 MB | 566 ms |
| `curl`, the same volume | 3.9 MB | 394, 398 ms |

No frame took over 8 ms to build around the volume's arrival. Not measured
on a phone yet.

## Across the bridge, 2026-12-24

`ROADMAPPED.md`, *Performance: large lists cross the bridge whole*. The same
calls with flutter_rust_bridge's SSE codec (before) and CST+DCO (after), from
Dart, release Rust: Linux under `flutter test`, the web in headless Chromium.
Medians of 6–25 calls, ms:

| | Linux: before → after | Web: before → after |
| --- | --- | --- |
| Decode one HD frame (5.3 MB texture) | 28 → 16 | 50 → 30 |
| 12 HD frames at once | 109 → 42 | 165 → 85 |
| `counties.shp` into Rust (7 MB) | 19 → 10 | 39 → 10 |
| Project the county lines, in full | 85 → 78 | 127 → 121 |
| Project the cities, with DCO | 24 → 73 | 34 → 94 |
| Project the cities, still SSE (as shipped) | 24 → 22 | 34 → 30 |

* A call that does nothing takes 0.4 ms on the web, so crossing to a worker
  is cheap. The 15–30× measured on 2026-12-21 was mostly calls waiting for
  each other and for the rest of the startup.
* So the web's start is no faster beyond the noise: the first radar is painted
  as soon as before.
* SSE written in bulk instead of a number at a time (by editing the generated
  code) got one HD frame to 20 and 31 ms, but 12 at once only to 106 and 143.
* Not measured on a phone.

## Panning and loop steps on a phone, 2026-12-24

`ROADMAPPED.md`, *Performance: smooth panning, and lighter loop steps*. The
Pixel 6 again, two runs each way with `PERF_SKIP=3d,smooth,hd`. A 90 Hz frame
has 11 ms; times are of building on the UI thread. "Missed" is how many
frames' worth of time the slow ones ran over by.

| | Before | After |
| --- | --- | --- |
| `pan_2d`, missed | 20, 21 of ~170 | 0, 1 of ~190 |
| `pan_2d`, slowest frame (ms) | 35, 18 | 8, 14 |
| `site.second_pan`, missed | 20, 29 | 0, 1 |
| `zoom_2d`, missed | 10, 2 | 4, 4 |
| `loop_2d`, median step (ms) | 16.8, 16.2 | 10.9, 10.1 |
| `loop_2d`, steps over 11 ms, of 18 | 16, 16 | 8, 4 |
| `storms.on_hot`, volumes parsed | 23, 48 | 0, 0 |

Runs: `pan-before-1`, `-2`; `fix-ahead-1`, `-2`, which also skipped `storms`
(that row is from `final-1`, `-2`: the same storm code).

What each part of the map tiles is worth, missed frames in two runs:

| | `pan_2d` | `zoom_2d` |
| --- | --- | --- |
| One mesh, built again at each new grid cell | 20, 16 | 7, 5 |
| One mesh with a margin of a quarter of the view | 17, 17 | 7, 4 |
| Tiles as they come into view | 4, 6 | 5, 7 |
| The same, in tiles of 128 px | 4, 2 | 7, 4 |
| Tiles built ahead, without the first mesh | 0, 0 | 12, 13 |
| Tiles built ahead (what it does) | 0, 1 | 4, 4 |

* The margin only gathered the work into fewer, longer frames (up to 47 ms).
  Tiles as they come into view had one such frame, on leaving the first mesh.
* The first, second and fifth rows also kept labels placed
  across frames while panning. With tiles built ahead that made no difference
  (1, 1 missed with it; 2, 1 without), so it is gone.
* Building ahead happens after a frame is handed over, so these times leave
  it out: up to 2.5 ms a frame, or one tile.
* The GPU's side is unchanged: ~8 ms a frame, whatever was repainted. So the
  countdown's own layer saves UI work only.

## Findings on the roadmap

`ROADMAP.md`, *Performance*, has an item for each of these not fixed yet:

1. *Fixed:* raster cost, every frame over 16.7 ms, panning at ~25 fps.
2. *Fixed:* the startup critical path: map work
   waited on the first decode, and all 12 decodes and uploads ran at once.
3. *Fixed:* one lock for every source: backfills held up the next switch.
4. *Fixed:* storm scenes re-parsed on every toggle.
5. *Fixed:* memory grew with sites and the 3D view and did not come back.
6. *Fixed:* map projection and line indexing on every site switch, partly on
   the UI isolate, and nothing kept for a site seen before.
7. *Fixed:* on the web, bridge calls cost 15–30× the Rust work, and the
   shapefiles were sent uncompressed.
8. *Settled by 1:* the idle repaint each second costs a full frame, now ~5 ms
   of raster rather than ~32.
9. On a phone: 3D echo tops draw at full resolution, and a loop step still
   takes about a frame. *Fixed:* panning dropped frames, and the radar waited
   behind the outage notices at startup.
