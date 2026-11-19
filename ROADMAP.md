
# Ready to implement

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
