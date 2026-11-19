
# Ready to implement

## Live site monitoring and frame history
- **Goal**: A `live://` source keeps a rolling window of the newest N scans (default 12) synced in the background. It polls about once per volume scan, follows the NWS server rules, and the Flutter app refreshes itself to the newest frame with a small status chip. This is the data layer that animation, scrubbing and GIF export will build on.
- **Crate / File Targets**:
  - `crates/darxen_fetch/src/monitor.rs` (new): `PollSchedule`, `MonitorConfig`, `MonitorUpdate`, `RadarMonitor`. Re-export them from `src/lib.rs`.
  - `crates/darxen_fetch/src/remote.rs`: add `RadarRemote::release()` (also forwarded by the `Box<R>` impl). `FakeRemote` counts releases (`release_count()`).
  - `crates/darxen_fetch/src/remote/ftp.rs`: implement `release()` by closing the session (same path as `FtpRemote::disconnect`).
  - `crates/darxen_fetch/src/radar_cache.rs`: add `RadarCache::release_remote(&self)`, which takes the remote lock and calls `release()`.
  - `crates/darxen_fetch/tests/monitor_test.rs` (new) and `crates/darxen_fetch/examples/watch.rs` (new).
  - `app/rust/src/api/live.rs` (new) and `app/rust/src/api.rs` (`pub mod live;`). Then regenerate the bindings (`app/lib/src/rust/api/live.dart`).
  - `app/lib/widgets/live_radar.dart` (new): `LiveRadarController`, `LiveRadarViewport`, `LiveStatusChip`.
  - `app/lib/main.dart`: route `live://` sources through `LiveRadarViewport`.
  - `app/test/live_radar_controller_test.dart` (new).
- **Technical Design**:
  - **`PollSchedule`** (pure, no I/O; all fields `pub` with defaults). `next_delay(now, frames: &[CachedFrame], state) -> Duration`, where `state` holds the consecutive error count and whether the window still needs backfill. Rules, in order:
    1. **Backfill.** If the window has fewer than `frame_count` frames, and the last sync downloaded `max_files_per_sync` files (so the server may have more), return 0. The FTP transfer pacing spaces the requests. Stop backfilling once a listed sync downloads fewer than that limit (the server has no more), so a short ring can't cause a busy loop.
    2. **Errors.** After a failed sync, back off `60 s × 2^(errors-1)`, capped at 10 min.
    3. **Cadence.** `cadence` is the median gap between `scan_time`s over the last ≤ 6 frames, clamped to **[1 min, 12 min]**, or 5 min with fewer than 2 frames. Use `scan_time` here: it has second resolution, and `ftp_mtime` is truncated to the minute. TDWR sites such as TTPA scan about once a minute in precipitation mode, so the floor must stay at 1 min.
    4. **Expected arrival.** `expected = newest.ftp_mtime + cadence + 60 s`. The 60 s covers the minute truncation of the mtime. If `expected` is in the future, wait `max(expected - now, cache.min_recheck_interval)`. Polling sooner is pointless because `sync` would skip the listing anyway.
    5. **Overdue.** Once `expected` has passed, poll every 60 s while overdue by less than `2 × cadence`, then every 2 min (the radar is probably down or in maintenance).
    6. **Empty.** With no frames at all, poll every 2 min.
  - **Connection etiquette.** After each poll, if the next delay is ≥ `release_after` (default 3 min, safely below the NWS 5-minute idle limit), call `cache.release_remote()` before sleeping. Fast TDWR cadences therefore keep the connection warm, and slow WSR-88D cadences drop it. `RadarMonitor` also releases the connection when it stops. The shared `FtpRemote` is serialized, so a release by one monitor only makes another reconnect on its next transfer. Never open a second connection.
  - **`RadarMonitor`** (one plain `std::thread` per watched source; no tokio):
    - `start<R: RadarRemote + 'static>(cache: Arc<RadarCache<R>>, source: SourceId, config: MonitorConfig, on_update: impl FnMut(MonitorUpdate) -> ControlFlow<()> + Send + 'static) -> RadarMonitor`.
    - `MonitorConfig { frame_count: usize /* default 12 */, schedule: PollSchedule }`. `frame_count` is capped at `cache.config().max_frames_per_product` (60 today).
    - The thread first emits an update built from `cache.cached_frames()` with no network access, so offline starts and restarts show data at once. Then it loops: `cache.sync(&source, frame_count)` → emit an update → compute `next_delay` → wait on a `Condvar` with `wait_timeout`.
    - `poll_now(&self)` and `set_frame_count(&self, n)` set a flag and notify the `Condvar`. Growing `n` triggers an immediate backfill (rule 1), and shrinking it trims the next update.
    - `stop(self)` and `Drop` set the stop flag, notify, and join the thread.
    - If `on_update` returns `Break` (e.g. the Dart stream closed), the thread exits.
    - `MonitorUpdate { frames: Vec<CachedFrame> /* window, oldest first */, new_frames: usize, listed_at: Option<DateTime<Utc>>, next_check: DateTime<Utc>, offline: bool, errors: Vec<String> }`. `offline` means the sync fell back to cached frames because of a remote error. Emit after every poll, because the status chip shows `next_check`.
  - **Bridge `api/live.rs`:**
    - `#[frb(opaque)] pub struct LiveWatch { monitor: Mutex<Option<RadarMonitor>> }`
    - `LiveWatch::start(uri: String, frame_count: u32, sink: StreamSink<LiveUpdate>) -> Result<LiveWatch, String>`. It parses with `SourceId::parse_live_uri`, uses the existing `live_cache()`, and maps a failed `sink.add` to `ControlFlow::Break`. If FRB 2.13 won't return a value from a function that takes a `StreamSink`, split it into `LiveWatch::new(uri, frame_count)` plus `watch.subscribe(sink)`.
    - Sync methods: `poll_now(&self)`, `set_frame_count(&self, n: u32)`, `stop(&self)`.
    - `pub struct LiveFrameInfo { path: String, scan_time_epoch: i64, seq: u16 }`.
    - `pub struct LiveUpdate { site: String, product: String, frames: Vec<LiveFrameInfo>, new_frames: u32, listed_at_epoch: Option<i64>, next_check_epoch: i64, offline: bool, error: Option<String> }`.
    - Updates carry no decoded data. Dart loads frames with the existing `parse_radar_file(path)` on the cache path.
    - A watch keeps the `RadarCache` it started with, even if `set_radar_cache_dir` swaps the global cache later.
  - **Dart `LiveRadarController extends ChangeNotifier`:**
    - It takes a `Stream<LiveUpdate>` plus `void Function()? onDispose`, so tests can feed a `StreamController` without FFI. A `LiveRadarController.live(uri, {frameCount = 12})` factory wires up `LiveWatch.start`.
    - State: `frames`, `selectedIndex`, `followLatest` (default true), `lastUpdate`, and a getter `selectedPath`.
    - On each update: if `followLatest`, select the last frame. Otherwise re-find the selected frame by path in the new window, and clamp to 0 if it dropped out.
    - `select(i)` sets `followLatest = (i == frames.length - 1)`.
    - `dispose()` stops the watch.
    - It doesn't preload GPU textures (that belongs to the animation spec).
  - **`LiveRadarViewport`**: a `Stack` of `RadarViewport(filePath: controller.selectedPath)` and a top-left `LiveStatusChip`. `RadarViewport` already keeps the pan/zoom transform when `filePath` changes, and `RadarView` keeps the old sweep on screen until the new one is uploaded, so refreshes don't flicker. Before the first frame arrives, show "Loading KTBW N0Q…".
  - **`LiveStatusChip`**: one line of text, `KTBW N0Q · 14:32Z · next 14:38Z`. Times are the UTC scan time of the selected frame and `next_check_epoch`. It shows `· offline (cached)` when `offline` is set, and the error text in the error color when there are no frames. The metadata overlay spec will replace it later.
  - **Known limit**: the history is bounded by the cache's `max_frames_per_product` (60) and by the server's 251-slot ring (about 4 h at 1-min TDWR cadence, about 20 h at 5 min). Longer history is a separate Planning item.
- **Verification / Done Criteria**:
  - `cargo test -p darxen_fetch`: unit tests in `monitor.rs` cover `PollSchedule` with synthetic frames for each rule: backfill (and its termination when the ring is short), error backoff and cap, a 1-min TDWR cadence, a 5-min cadence, a 10-min clear-air cadence, overdue/stale handling, the `min_recheck_interval` floor, and release only when the delay ≥ `release_after`.
  - `tests/monitor_test.rs` uses `FakeRemote` with a fake `Clock` and a long schedule, driving polls with `poll_now()` and receiving updates on an `mpsc` channel. It checks:
    - the cache-only first update;
    - backfill reaching 12 frames from a 20-file ring across at least 2 syncs when `max_files_per_sync = 5`;
    - a new pushed file showing up with `new_frames == 1`;
    - `set_frame_count(4)` trimming the window;
    - going offline → `offline == true` with cached frames kept;
    - `stop()` joining promptly and calling `release()`;
    - `Break` from the callback ending the thread.
  - `cargo test --workspace` and `cargo clippy --workspace --all-targets` are clean.
  - Manual check: `cargo run -p darxen_fetch --example watch -- KTBW N0Q 12` prints the window size, the newest scan time, `next_check` and any errors for each update. Over about 15 min it shows a single `LIST` per new scan and no reconnect storms. The example logs a line for each listing and release. Repeat with `TTPA` (a TDWR) during precipitation if one is available, and confirm the connection stays open between 1-min polls.
  - `flutter_rust_bridge_codegen generate` succeeds. `flutter test` passes, with `live_radar_controller_test.dart` covering follow-latest, pinned selection surviving an update, a pinned frame dropping out of the window, and `dispose` calling `onDispose`.
  - GUI check: `flutter run -d linux --dart-define=RADAR_FILE=live://KTBW/N0Q` shows the newest scan and the status chip, then advances on its own when the next scan arrives, without resetting pan/zoom. After a restart with the network off, it shows the cached frames immediately with `offline (cached)`.



## Radar metadata overlay and colour legend (app + CLI)
- **Goal**: Every radar view shows GRLevel3-style annotations: site and VCP/mode, scan and product times, product label with elevation and max value, a live next-update countdown, and a colour legend. The text is configurable. The text is built once in Rust, so the Flutter app and the `darxen-render` PNGs show the same content. Builds on *Live site monitoring and frame history* (the countdown and offline state come from its `LiveUpdate`, and it replaces that spec's `LiveStatusChip`).
- **Crate / File Targets**:
  - `crates/darxen_core/src/radar/product_info.rs` (new, `pub mod`): the product table.
  - `crates/darxen_core/src/radar/raster.rs`: take the product kind and bin size from the table, and add `RadarRaster::metadata`.
  - `crates/darxen_core/src/annotation.rs` (new top-level module, exported from `lib.rs`): config, text blocks and legend.
  - `crates/darxen_core/tests/annotation_test.rs` (new).
  - `crates/darxen_render/src/annotate.rs` (new) plus the `ab_glyph` dependency.
  - `crates/darxen_render/src/bin/darxen-render.rs`: new flags.
  - `app/rust/src/api/radar.rs`: add `RadarFrame.info`.
  - `app/rust/src/api/annotation.rs` (new). Then regenerate the bindings.
  - `app/lib/widgets/radar_info_overlay.dart` (new): `RadarInfoOverlay`, `RadarLegend`, `NextUpdateLine`.
  - `app/lib/widgets/live_radar.dart`: replace `LiveStatusChip` with `RadarInfoOverlay`.
  - `app/lib/widgets/radar_viewport.dart` (or `main.dart`): put the overlay over non-live files too.
  - `app/assets/fonts/NotoSansMono-Regular.ttf` (new, SIL OFL, with `OFL.txt`) plus `app/pubspec.yaml`.
  - `app/test/radar_info_overlay_test.dart` (new).
- **Technical Design**:
  - **Product table** (`product_info.rs`): `ProductInfo { code: i16, label: &'static str, name: &'static str, kind: ProductKind, bin_size_km: f32, network: Network }`. `ProductKind` (Reflectivity | Velocity) moves here from `raster.rs`. `Network` is Wsr88d | Tdwr.
    - Lookup: `pub fn product_info(code) -> Option<&'static ProductInfo>`.
    - Rows cover exactly the products `raster.rs` supports today: 19 `BR`, 20 `BR`, 27 `BV`, 94 `BR`, 99 `BV`, 153 `HR BR`, 154 `HR BV`, 180 `TBR`, 182 `TBV`, 186 `TBR LR`. Long names come from ICD Table III.
    - `raster.rs::product_kind` is replaced by this lookup, so there is one source of truth (adding a product later means adding one row).
  - **`RadarMetadata`** (in `raster.rs`, `pub metadata: RadarMetadata` on `RadarRaster`, and filled in by `RadarRaster::mock()` too):
    - `site_icao: String`. Derived from the 3-letter AWIPS id: `T` + id when `network == Tdwr`, otherwise `K` + id. When the source is known (live), the bridge and CLI override it with `SourceId::site()`, which fixes non-CONUS sites such as `TJUA`/`PHKI`.
    - `product_code`, `vcp: i16`, `mode: OperationalMode`.
    - `elevation_deg: Option<f32>`: PDB HW30 (`p3`) as `i16 / 10.0`, for the elevation-based products in the table.
    - `volume_scan_epoch: i64`, `generation_epoch: Option<i64>`, `volume_scan_number: u16`, `radar_height_ft: i16`.
    - `max_value: MaxValue`: `Reflectivity(dbz)` from HW47, or `Velocity { inbound, outbound }` from HW47/HW48. Confirm the HW numbers and scaling per product code against ICD Table V in `../icd-rpg-to-class-1-user.txt`. Don't guess, and use `None` for any code where the ICD differs.
    - `value_scale: ValueScale { first_level: u8, min: f32, step: f32, units: Units }`. This is the same `(min, step)` already computed for the palette, now kept. 16-level products keep their approximations and set `approximate: bool`.
    - `RadarRaster::value_of(level) -> Option<f32>` returns `None` for 0 (below threshold) and 1 (range folded).
  - **Annotation config** (`annotation.rs`; all types `Clone + PartialEq`, with defaults):
    - `AnnotationConfig { time: TimeDisplay, velocity_units: VelocityUnits, show_site: bool, show_times: bool, show_product: bool, show_legend: bool }`.
    - `TimeDisplay` is `Utc | Local | Both`, default **Both**. `VelocityUnits` is `Knots` (default) | `MetersPerSecond` | `Mph`. All `show_*` flags default to true.
    - `LocalZone { offset_seconds: i32, abbrev: Option<String> }` is passed per call, not stored in the config. The caller computes the offset at the scan's own instant, so a loop that crosses a DST change labels every frame correctly. Without an abbreviation, the zone shows as `UTC−4`.
  - **Text blocks** (`annotation.rs`): `pub fn annotate(meta: &RadarMetadata, config: &AnnotationConfig, local: Option<&LocalZone>) -> Vec<AnnotationBlock>`, where `AnnotationBlock { corner: Corner, lines: Vec<String> }`. It is pure, with no clock and no I/O.
    - **TopLeft**: `KTBW`, then `VCP 215 · Precip`. Mode labels are `Precip`, `Clear air` and `Maint`.
    - **TopRight**, by `TimeDisplay`:
      - Utc: `VT 19:17:42Z`, `PT 19:18:16Z`, then `2026-11-17`.
      - Local: `VT 2:17:42 PM EST` (and `PT` the same way), with the local date.
      - Both: `VT 19:17:42Z  2:17:42 PM EST` (and `PT` the same way), then `2026-11-17` (the UTC date, plus the local date only when it differs).
      - `PT` is left out when `generation_epoch` is `None`.
    - **BottomLeft**: `BR 0.5° · max 63 dBZ`, or for velocity `BV 0.5° · −64/+58 kt` in the configured units. The elevation is left out when it's `None`.
    - **BottomRight** is not built here. It holds the time-dependent `Next update` line, drawn only by the app (see below).
  - **Legend** (`annotation.rs`): `pub fn legend(meta, config) -> Option<Legend>`, where `Legend { units: String, first_level: u8, last_level: u8, ticks: Vec<LegendTick { level: u8, label: String }> }`.
    - Units are `DBZ` or `KT`/`M/S`/`MPH`.
    - Ticks sit on round values: every 10 dBZ, and every 10 kt / 5 m/s / 10 mph.
    - The range covers levels whose palette alpha is greater than 0. The caller passes the palette, or `legend` takes `&RadarRaster`. Pick whichever keeps the bridge copy small: Dart already has `palette_rgba`.
    - Drawers take colours from the frame's palette. The legend carries no colours.
  - **Bridge**:
    - `RadarFrame` gains `info: FrameInfo`, a mirror of `RadarMetadata` without bytes.
    - `api/annotation.rs`: `#[frb(sync)] pub fn annotate_frame(info: FrameInfo, palette_rgba: Option<Vec<u8>>, config: AnnotationConfigDto, local_offset_seconds: Option<i32>, local_abbrev: Option<String>) -> AnnotationsDto { blocks, legend }`. These are small DTOs with `From` impls, following the `RadarFrame` pattern.
    - Dart caches the result per `(frame, config)` and calls again only when either changes.
  - **Flutter `RadarInfoOverlay`**: a `Stack` of `Positioned` corner blocks.
    - Blocks: translucent black box (`0xB0000000`), 6 px padding, white `NotoSansMono` 12.5 logical px with line height 1.3, and 8 px from the edges.
    - **`RadarLegend`**: drawn on the left, below the top-left block. A `CustomPainter` paints a 14 px wide vertical bar of palette colours from `last_level` (top) to `first_level` (bottom), with tick labels to its right and units above it.
    - Local zone: `DateTime.fromMillisecondsSinceEpoch(epoch * 1000).timeZoneOffset.inSeconds` and `.timeZoneName`.
    - **`NextUpdateLine`** (bottom right, live sources only): `Next update 02:23`, counting down to `LiveUpdate.next_check_epoch` with its own `Timer.periodic(1 s)` so only this widget rebuilds. It shows `Checking…` at ≤ 0, adds a second line `offline (cached)` when `offline` is set, and shows the error text in the error colour when there are no frames. Delete `LiveStatusChip`.
    - **Config, until a settings screen exists**: a `ValueNotifier<AnnotationConfig>` set from `--dart-define=TIME_DISPLAY=both|utc|local`. The `T` key cycles the time display (Both → Utc → Local), and `L` toggles the legend.
  - **CLI** (`darxen_render::annotate`): `pub fn draw_annotations(rgba: &mut [u8], width: u32, height: u32, blocks: &[AnnotationBlock], legend: Option<(&Legend, &[u8] /*palette*/)>, scale: f32)`.
    - It draws on the CPU after `render_rgba` readback, using `ab_glyph` with the same font loaded via `include_bytes!("../../../app/assets/fonts/NotoSansMono-Regular.ttf")` (one copy in the repo). Glyph coverage is alpha-blended over the boxes with straight alpha.
    - It uses the same metrics as the Flutter overlay (constants documented in both files), with `scale = 1.0` matching 1 logical px.
    - New flags: `--no-annotations`, `--no-legend`, `--time utc|local|both` (default both; local uses `chrono::Local`'s offset at the scan's instant), and `--velocity-units kt|mps|mph`.
    - When the input is live, `site_icao` comes from the `SourceId`.
    - The GIF export spec will reuse `draw_annotations` for each frame.
  - **Why Flutter text in the app and not Rust text everywhere**: the app draws radar with a Flutter fragment shader, not wgpu, so text drawn in Rust would have to be uploaded as an image every frame or sent through a platform external texture (which doesn't exist on web). Flutter's text engine also gives proper shaping, fallback fonts, HiDPI and accessibility for free. Sharing the *content* (`annotate`/`legend`) and the font keeps the app and CLI matching without sharing a rasterizer.
- **Verification / Done Criteria**:
  - `cargo test -p darxen_core`:
    - `product_info` covers every code `raster.rs` accepts, and the old `product_kind` tests still pass.
    - `annotation_test.rs` on `tests/fixtures/p94r0-sample.sn` checks the VCP, mode, elevation, VT/PT and max-dBZ lines against values read by hand from the file's PDB (record them in the test). On `tdwr-base-48nmi-sample.last` it checks the `T` prefix and the `TBR` label.
    - Each `TimeDisplay` is tested with a fixed `LocalZone`, including a local date that differs from the UTC date and a zone without an abbreviation.
    - Velocity unit conversion and legend ticks are tested for reflectivity and velocity, with no tick outside the visible level range.
  - `cargo test -p darxen_render`: `draw_annotations` on a blank 400×300 buffer changes pixels only inside the expected corner and legend rectangles, and doesn't panic for blocks wider than the image (they're clipped).
  - Run `cargo run -p darxen_render --bin darxen-render -- sample_data/p94r0-sample.sn --overlays-dir app/assets/shapefiles -o /tmp/annot.png` and check visually: the four corners and the legend are readable and line up with `../grlevel3_screenshots/ktbw_live.png`. With `--no-annotations`, the output is byte-identical to the current output.
  - `cargo clippy --workspace --all-targets` is clean, `flutter_rust_bridge_codegen generate` succeeds, and `flutter test` passes. `radar_info_overlay_test.dart` pumps a mock frame and finds the corner texts; the countdown goes down after `tester.pump(Duration(seconds: 1))`; `T` cycles the formats.
  - GUI: with `flutter run -d linux --dart-define=RADAR_FILE=live://KTBW/N0Q`, the overlay and legend stay fixed while panning and zooming, the countdown ticks, and the overlay updates when a new scan arrives. The `mock://` and file sources show the overlay without a countdown.



# Planning

## Known issues

Misc:
 * expand map visibility radius

## New features

TODO:
 * animating radar interface (and cli interface for animated gifs)
 * unbounded frame history: database-backed archive beyond the 60-frame cache and the server's 251-slot ring, so long loops are possible (e.g. render a multi-day hurricane passage). Thin out or skip trivial clear-air / empty scans. Probably needs a historical source (NCEI / AWS Level III archive) for backfill. GUI: scale the loop window and scrub back to earlier storms.
 * displaying available radar sites on the map as a GUI mechanism for selecting other sites
 * city names in CLI (`darxen-render`) output, reusing the app's city label layout and the bundled font from the metadata overlay
 * cursor readout (GRLevel3 status bar): azimuth/range from the radar, value under the cursor (`RadarRaster::value_of`), beam height, lat/lon
 * settings screen with persisted preferences (overlay `AnnotationConfig`, map layers, default site/product), replacing the temporary dart-define and keyboard toggles
 * GUI controls for scrubbing frames, play, pause, anim speed
 * radar smoothing with marching squares (+ gui toggle)
 * GUI controls for selecting other radial products
 * support for raster products
 * support for storm tracks
 * support for warning/watch polygons
 * support for displaying multiple products within a single viewport (side by side and quad layouts)
 * support for compositing multiple radar frames from nearby sites (including a nationwide collage view)
 * darxen.org website build and publish (cloudflare free static hosting)
 * darxen android app build
