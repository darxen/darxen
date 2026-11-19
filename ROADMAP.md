
# Ready to implement

## Loop control bar: transport, scrubbing, speed, frame count and trim range
- **Goal**: An on-screen bar docked under the map controls the loop: play, pause and step; scrubbing on a timeline with one slot per frame; speed; loop length (backfilling older scans for live sources); and start/end trim handles that limit which frames play. It works with a mouse and with touch. Builds on *Radar loop animation* (`RadarLoopPlayer`, `SweepCache`, keyboard shortcuts) and the metadata overlay (`AnnotationConfig` time format).
- **Crate / File Targets**:
  - `app/lib/widgets/radar_loop.dart`: add trim state and the trim keys to `RadarLoopPlayer` / `RadarLoopShortcuts`.
  - `app/lib/widgets/loop_control_bar.dart` (new): `LoopControlBar`, `LoopTimeline` (a `CustomPainter` plus gesture handling), `SpeedMenu`, `FrameCountMenu`, `LiveBadge`.
  - `app/lib/widgets/live_radar.dart` and `app/lib/main.dart`: lay out a `Column` of the viewport (`Expanded`) above the bar.
  - `app/lib/widgets/radar_info_overlay.dart`: the frame label shows the trim range.
  - `app/test/loop_control_bar_test.dart` and `app/test/radar_loop_trim_test.dart` (new).
  - `app/integration_test/radar_loop_test.dart`: extend it.
  - No Rust changes.
- **Technical Design**:
  - **Trim state** (`RadarLoopPlayer`):
    - `trimStart` and `trimEnd` are **frame identities** (paths), not indices, so live updates that shift indices don't move them. `null` means *open*: the oldest frame for the start, the newest for the end.
    - An open end is the default and keeps following new frames: a live scan that arrives joins the playing range. Dragging the end handle back to the newest slot opens it again, and likewise for the start handle and the oldest slot.
    - A pinned start whose frame drops out of the window becomes open. A pinned end that drops out (only possible after shrinking the frame count) also becomes open.
    - Getters `rangeStartIndex` and `rangeEndIndex` resolve the range against the current window. The invariant `start ≤ end` holds: moving one handle past the other pushes the other along.
    - **Playback** wraps within `[start, end]`, and `last_dwell` applies to the frame at `end`, so a trimmed loop still pauses on its last frame. If play starts while the current frame is outside the range, it jumps to `start`.
    - **Stepping and scrubbing** may visit any frame, including ones outside the range. Only playback is confined.
    - **Preloading** gives the range priority: frames in `[start, end]` are obtained first, newest first, then the rest. Under the `SweepCache` budget, frames outside the range are evicted first.
    - `setFrameCount` never removes frames inside a pinned range when it can avoid it. Shrinking below the range size clamps the range, starting from the oldest side.
  - **Trim keys** (added to `RadarLoopShortcuts`): `I` sets the start to the current frame, `O` sets the end, and `X` clears both (open/open). These follow video-editor conventions.
  - **Frame label**: `▶ 7/12 · 1×` gains the range when it's trimmed: `▶ 7/12 [4–9] · 1×`.
  - **`LoopControlBar`** (docked; height 56 dp; background `0xFF181C20` with a 1 px top divider):
    - It sits in a `Column` under the viewport, so it never covers radar or fights pan/zoom gestures, and the overlay corners don't move.
    - It's hidden, taking no space, when the window has fewer than 2 frames.
    - Left to right:
      1. **Transport**, as `IconButton`s with 48 dp hit targets and tooltips that include the shortcut: oldest (Home), step back (←), play/pause (Space, and it shows a small spinner badge while `buffering`), step forward (→), newest (End).
      2. **`LoopTimeline`** (`Expanded`).
      3. **`SpeedMenu`**: a `PopupMenuButton` labelled `1×`, with 0.25× / 0.5× / 1× / 2× / 4×.
      4. **`FrameCountMenu`**: labelled `12 frames · 58 min` (the span is the newest scan time minus the oldest), with 6, 12, 24, 36, 48 and 60. Values above `max_frames_per_product` are disabled. For a directory source, values above the number of files are disabled.
      5. **`LiveBadge`**, for live sources only: `LIVE` in red while following the newest frame with an open end, grey otherwise. Tapping it selects the newest frame, opens the trim end, and resumes following.
    - Every control reads from and calls `RadarLoopPlayer`. The keyboard and the bar stay in sync because they share that state.
  - **`LoopTimeline`**:
    - **Uniform slots**: the width is divided equally among the frames, oldest on the left.
    - Each slot is a 4 dp-tall segment with a 2 dp gap, with a state colour:
      - loaded: `0xFF8A9199`;
      - loading: `0xFF3A4048` with a subtle pulse;
      - failed: the error colour;
      - outside the trim range: drawn at 35 % opacity.
    - The current frame gets a 12 dp playhead knob above its slot.
    - **Gap marks**: a small `≈` break symbol between two slots whose scan-time gap is greater than 2× the window's median gap.
    - **Labels**: the oldest and newest scan times at the two ends, in 10.5 sp mono, using the overlay's `AnnotationConfig.time`:
      - `Utc`: `19:17Z`;
      - `Local`: `2:17 PM`;
      - `Both`: UTC only here (no room), with the full time in the tooltip.
      Use a Dart formatter, `formatScanClock(epoch, TimeDisplay)`, unit-tested against the Rust `annotate` output for the same instant.
    - **Trim handles**: bracket-shaped handles `[` and `]` at the range edges. Each has a 24 × 40 dp hit area, larger than the visual, for touch. Dragging snaps to slot boundaries, and double-tapping a handle opens it.
    - **Scrubbing**: a press or drag anywhere else on the track pauses playback and selects the slot under the pointer. The frames are preloaded, so the selection is immediate. A slot that isn't loaded yet shows the previous sweep, the same hold rule as playback. Releasing stays paused. Gesture arbitration: a horizontal drag that starts within a handle's hit area moves the handle; anywhere else it scrubs.
    - **Hover** (mouse only): a tooltip over the hovered slot shows the full scan time in the configured format (e.g. `19:17:42Z  2:17:42 PM EST`), plus `loading…` if the frame isn't ready.
    - **Accessibility**: a `Semantics` slider (`value: "frame 7 of 12, 19:17Z"`) with increase/decrease mapped to step forward and back.
  - **Narrow widths** (< 520 dp, i.e. phones): the bar keeps play/pause, the timeline and an overflow `⋯` menu that holds step, speed, frame count and clearing the trim. The timeline then needs at least 160 dp.
- **Verification / Done Criteria**:
  - `flutter analyze` is clean and `flutter test` passes.
  - `radar_loop_trim_test.dart` (pure player logic, with a fake `SweepCache` and `pump` time) covers:
    - open/open playback across the whole window;
    - `I`/`O` pinning a range, with playback wrapping inside it and dwelling on `end`;
    - a live update adding a frame: it joins an open end, but not a pinned one;
    - a pinned start dropping out of the window and becoming open;
    - handles crossing each other and pushing;
    - play starting outside the range jumping to `start`;
    - `X` clearing;
    - preload order putting range frames first.
  - `loop_control_bar_test.dart` (widget tests on a mock player) covers:
    - tapping the transport buttons (play icon toggling, step pausing);
    - dragging across the timeline selecting the expected frame indices;
    - dragging a handle snapping and updating `trimStart`;
    - double-tapping a handle opening it;
    - the speed and frame-count menus calling the player, with disabled entries above the cap;
    - the `LIVE` badge state and tap behaviour;
    - the hover tooltip text for each `TimeDisplay`;
    - the bar hidden with 1 frame;
    - the narrow-width layout switching to the overflow menu at 400 dp.
  - `formatScanClock` agrees with the Rust `annotate` VT line for a fixed instant in each `TimeDisplay`. This test uses FFI, so it goes in the integration tests.
  - `flutter test integration_test/radar_loop_test.dart -d linux` loads a 3-frame mock or fixture loop. Dragging across the timeline changes the drawn sweep within one frame per slot, and the bar's height is removed from the viewport, not overlaid on it.
  - GUI: run `flutter run -d linux --dart-define=RADAR_FILE=live://KTBW/N0Q` and check that:
    - play/pause works and scrubbing is smooth;
    - grow the frame count to 24: the slots appear as loading and fill in as the backfill completes;
    - trim to the middle 6 frames and play: it loops only those, with the dwell;
    - `LIVE` returns to following;
    - pan/zoom still works during playback;
    - the window resized below 520 px shows the compact layout.


## Unlimited map extent with level-of-detail
- **Goal**: Map layers (states, counties, rivers, highways, cities) are no longer clipped at the radar's range. The map fills the whole viewport at any zoom, and you can zoom out to a nationwide view, with smooth frame rates kept by level-of-detail geometry and per-layer zoom thresholds. Replaces the Known issue "expand map visibility radius". It's the base map for the radar site picker.
- **Crate / File Targets**:
  - `crates/darxen_core/src/overlay/projection.rs`: add an unlimited extent, plus `unproject` (shared with the site picker spec).
  - `crates/darxen_core/src/overlay/lines.rs`: polyline simplification and multi-level projection.
  - `crates/darxen_core/src/overlay/cities.rs`: unlimited projection.
  - `app/rust/src/api/overlay.rs`: LOD projection API.
  - `app/lib/widgets/overlay_painter.dart`: one `SegmentGrid` per LOD level, and per-layer zoom thresholds.
  - `app/lib/widgets/city_painter.dart`: a population cut-off for wide views.
  - `app/lib/widgets/map_sources.dart`: per-layer thresholds in `standardMapOverlays`.
  - `app/lib/widgets/radar_viewport.dart`: a lower `minScale`.
  - `app/lib/widgets/radar_view.dart`: `SiteMapResource.matches` no longer compares range.
  - `crates/darxen_render/src/gpu.rs`, `crates/darxen_render/src/lib.rs`: the CLI culls to the frame's visible area.
  - Tests in each crate.
- **Technical Design**:
  - **Projection extent**:
    - `RadarProjection::new(lat, lon, extent: MapExtent)`, where `enum MapExtent { Range(f64), Hemisphere }`. Replace `max_range_km` with `extent` everywhere.
    - `Hemisphere` keeps everything within a central angle of 90° (about 10,000 km) of the site. Beyond that, the azimuthal equidistant projection smears toward the antipode. This only matters for remote sites such as PGUA (Guam) viewing CONUS, and is documented.
    - Culling helpers (`may_intersect`, `segment_in_range`) treat `Hemisphere` as a radius of `EARTH_RADIUS_KM × π/2`.
  - **Inverse projection**:
    - `RadarProjection::unproject(dx_km, dy_km) -> (lon_deg, lat_deg)`, the closed-form spherical inverse:
      - `c = ρ / R`, `θ = atan2(dx, dy)`;
      - `lat = asin(sin φ0 cos c + cos φ0 sin c cos θ)`;
      - `lon = λ0 + atan2(sin θ sin c cos φ0, cos c − sin φ0 sin lat)`, normalized to [−180, 180].
    - At `ρ = 0` it returns the site.
    - Implemented here so both this spec and the site picker use it.
  - **Level of detail** (`lines.rs`):
    - `ParsedLayer::project_lod(&self, projection, tolerances_km: &[f64]) -> Vec<LineSegments>` projects each shape part's polyline once, then for each tolerance runs Douglas–Peucker on the **projected** polyline (tolerance 0 = no simplification) before splitting into segments.
    - The default tolerances are `[0.0, 1.0, 4.0, 16.0]` km. Each is about 0.5 px at the zoom where that level takes over (see below), so simplification is invisible.
    - Measure and log the point count and projection time per layer and level in a test. The target for all standard layers at `Hemisphere` from KTBW is < 400 ms (release) and < 25 MB of segments in total.
  - **Bridge**: `ShapefileSource::project_lines_lod(site_lat, site_lon, tolerances_km: Vec<f64>) -> Vec<Float32List>` and `project_cities(site_lat, site_lon)` with no range argument. Old range-limited entry points that are no longer used get deleted, not kept alongside.
  - **Flutter painting**:
    - `ProjectedOverlay` keeps one `SegmentGrid` per LOD level, with `cellKm = 20 × 4^level`, so wide views visit few cells.
    - At paint time it picks the coarsest level whose tolerance is ≤ 0.5 px (`tolerance_km × pxPerKm ≤ 0.5`).
    - `OverlayStyle` gains `minPxPerKm` (default 0), below which the layer isn't drawn. Standard values:
      - states: 0, always drawn;
      - counties: 0.15;
      - rivers and highways: 0.3.
      A whole-CONUS view therefore draws only states, plus cities above the population cut-off.
    - Dash octaves keep working per level.
    - `minimumPopulationForZoom` becomes px-per-km based: below 0.15 px/km, only cities over 1,000,000 are shown; the existing thresholds apply above that.
  - **Viewport**:
    - `RadarViewport.minScale` defaults to the scale at which 6000 km spans the shorter side, computed from the frame's range: `minScale = maxRangeKm × 2 / 6000`, about 0.15 for a 460 km product.
    - The radar shader already discards outside the range circle, so only the map extends.
  - **Site map resource**: `SiteMapResource.matches` drops the range comparison, because the map no longer depends on range. Switching between products of different range at the same site keeps the projected map.
  - **CLI**:
    - `prepare_site(lat, lon, extent: MapExtent, overlays)` and `PreparedSite::matches` compare only the site.
    - `darxen-render` passes `MapExtent::Range(r)`, where `r` is the distance from the radar to the farthest frame corner for the current `View`, plus 5 %. A zoomed-out PNG (`--zoom 0.2`) therefore shows the wide map, and a normal render does no extra work.
    - A per-render LOD level is picked by the same 0.5 px rule.
- **Verification / Done Criteria**:
  - `cargo test -p darxen_core`:
    - `unproject(project(p)) ≈ p` within 1e-6° for random points up to 9,000 km from sites at 0°, 27°N, 61°N and 13°N 145°E (Guam), and for `ρ = 0`.
    - `Hemisphere` keeps a segment 3,000 km away and drops one past 90°.
    - Douglas–Peucker never moves a point by more than its tolerance; level 0 equals the old full-detail output.
    - Existing projection tests still pass with `MapExtent::Range`.
    - The LOD benchmark test (ignored by default, run with `--ignored`) prints counts and times against the stated targets.
  - `cargo test -p darxen_render`:
    - The site-match test passes with differing ranges.
    - A render at `--zoom 0.2` has map pixels outside the old 460 km circle.
    - A default render is byte-identical to the current output, since the cull radius covers the old circle, and LOD level 0 is chosen at zoom 1 on 1024 px.
  - `flutter test`:
    - The LOD level selection picks the expected level per `pxPerKm`.
    - `minPxPerKm` hides counties when zoomed out.
    - The city cut-off at wide zoom.
    - `SiteMapResource.matches` ignores range.
  - `flutter test integration_test -d linux`: the existing map layer tests pass. A zoom-out to `minScale` paints state lines across the whole canvas, and paint time stays under 8 ms on the Linux CI machine (record the measured number).
  - GUI: from KTBW, zoom out until the Gulf coast to the Great Lakes is visible. States are drawn everywhere and counties appear as you zoom in. No stutter while panning at any zoom, and no visible simplification artefacts at level transitions.

## Radar site picker: site pips, click to switch sites
- **Goal**: Every WSR-88D and TDWR site is drawn on the map as a labelled pip, more prominent than cities. Hovering shows the site's name. Clicking a site switches the view to it: the map is re-projected around the new site and recentered, its frames are fetched, and the new site is monitored. Builds on *Unlimited map extent* (the wide base map and `RadarProjection::unproject`).
- **Crate / File Targets**:
  - `crates/darxen_mapprep/src/bin/radar-sites.rs` (new): converts NCEI's `nexrad-stations.txt` to CSV.
  - `crates/darxen_core/data/radar_sites.csv` (new, checked in).
  - `crates/darxen_core/src/sites.rs` (new top-level module).
  - `crates/darxen_core/src/annotation.rs` / `radar/raster.rs`: take `site_icao` from the site table.
  - `crates/darxen_fetch/src/source.rs`: product equivalents across networks.
  - `app/rust/src/api/sites.rs` (new), then regenerate the bindings.
  - `app/lib/widgets/site_layer.dart` (new): `SiteLayer`, `SitePainter`, `placeSites`, `SiteStyle`.
  - `app/lib/widgets/city_painter.dart`: `placeCities` accepts already-occupied label rects.
  - `app/lib/widgets/radar_view.dart`: the site layer is drawn above cities.
  - `app/lib/widgets/radar_viewport.dart`: tap/hover hit-testing and `animateTo`.
  - `app/lib/widgets/live_radar.dart` / `app/lib/main.dart`: `RadarSourceController` handles site switching.
  - `app/test/site_layer_test.dart`, `app/test/site_switch_test.dart` (new).
- **Technical Design**:
  - **Site data**:
    - Source: NCEI HOMR `nexrad-stations.txt` (fixed-width, header row; `https://www.ncei.noaa.gov/access/homr/file/nexrad-stations.txt`). Fetch it manually, and record the URL and the fetch date in the CSV header comment.
    - `radar-sites <stations.txt> > crates/darxen_core/data/radar_sites.csv` finds the column positions from the header and dashes rows, so it doesn't hard-code offsets. It keeps `STNTYPE` `NEXRAD` and `TDWR` and writes `icao,network,name,state,lat,lon,elevation_ft`, sorted by ICAO.
    - Optional `--check-tgftp` lists `DS.p94r0` and `DS.180z0` (2 `LIST`s through `FtpRemote`) and drops sites with no `SI.<id>` directory, such as test and decommissioned sites. Their count is printed.
    - Compare the output with legacy `../darxen-c/src/darxen/Sites.xml` (157 WSR-88D sites) in a test-time check: every legacy site is present (or listed as removed), and coordinates are within 0.01°.
  - **`darxen_core::sites`**:
    - `RadarSite { icao, network: Network, name, state, lat_deg, lon_deg, elevation_ft }`, parsed once from `include_str!` into a `LazyLock<Vec<RadarSite>>`. `Network` is the one from `product_info`.
    - API: `all() -> &'static [RadarSite]`, `by_icao(&str)` (case-insensitive; also accepts the 3-letter id for `K` sites), and `nearest(lat, lon, max_km) -> Option<(&RadarSite, f64)>` (haversine).
    - `RadarMetadata.site_icao` becomes `sites::nearest(pdb_lat, pdb_lon, 3.0)` → its ICAO, falling back to today's K/T prefix rule. That fixes non-CONUS ICAOs (TJUA, PHKI, PGUA) without the bridge's `site_icao` override, which stays as an explicit override.
  - **Product equivalents** (`darxen_fetch::ProductSpec::for_network(&self, Network) -> ProductSpec`):
    - WSR-88D → TDWR: `p94r0`/`153r0`/`p19r0` → `180z0`, and `p99v0`/`154v0`/`p27v0` → `182v0`.
    - TDWR → WSR-88D: `180z0`/`186z0` → `p94r0`, and `182v0` → `p99v0`.
    - Anything else falls back to that network's default reflectivity product. Keep it as a table next to `ALIASES`.
  - **Bridge `api/sites.rs`**:
    - `#[frb(sync)] radar_sites() -> Vec<RadarSiteInfo>`, called once and cached in Dart.
    - `#[frb(sync)] project_sites(site_lat, site_lon) -> Float32List`: `[dx, dy]` per site in `radar_sites()` order, with `Hemisphere` culling as `NaN`.
    - `#[frb(sync)] unproject(site_lat, site_lon, x_km, y_km) -> (f64, f64)`.
    - `#[frb(sync)] nearest_site(lat, lon, max_km) -> Option<u32>` (index).
    - `#[frb(sync)] live_uri_for_site(icao, current_product) -> String`, which applies `for_network`.
  - **Drawing** (`SiteLayer`/`SitePainter`, a layer above cities in `RadarView`'s stack; it shares `RadarGeometry`):
    - **WSR-88D**: a 7 dp square pip in `0xFF00D8FF` (cyan) with a 1.5 dp `0xFF101418` outline, and a bold 12.5 sp label in the same cyan with a 2 px black shadow, 5 dp right of the pip.
    - **TDWR**: a 7 dp diamond in `0xFF7FE0C8` with a matching label, so the two networks are easy to tell apart.
    - **Current site**: a 10 dp white ring around its pip and a white label.
    - **Hovered site**: a brighter label with an underline.
    - Sites are drawn at every zoom, with no cut-off.
    - **Label placement**: `placeSites` places the current site first, then the others by distance from the screen centre. A label that would overlap one already placed is dropped, but its pip still draws and stays clickable.
    - `placeCities(…, occupied: _RectGrid)` is then seeded with the site label rects *and* pip rects, so city labels avoid sites. That makes sites strictly more prominent.
    - `S` toggles the site layer (`RadarInfoShortcuts`).
  - **Hit-testing (click → lat/lon → site)**:
    - In `RadarViewport`, a tap and a mouse hover both go through `RadarGeometry.screenToKm` → `unproject` (bridge) → lat/lon.
    - That's matched with `nearest_site(lat, lon, maxKm)`, where `maxKm = 16 px / pxPerKm`. A tap inside a placed label's rect also selects that label's site.
    - The tap goes through `GestureDetector.onTapUp`. The existing double-tap reset delays single taps by `kDoubleTapTimeout`, which is acceptable.
    - Hovering over a site shows a pointer cursor (`SystemMouseCursors.click`) and a tooltip: `KTLX · Oklahoma City, OK · WSR-88D`, with the cursor's lat/lon on a second line (`35.33°N 97.28°W`).
    - Tapping the current site does nothing.
  - **Switching** (`RadarSourceController`, a `ChangeNotifier` owning the current `LiveRadarController`/`RadarLoopPlayer` pair; `main.dart` builds the view from it):
    1. `selectSite(icao)` builds the new URI with `live_uri_for_site(icao, currentProduct)`. File and `mock://` sources switch to live too.
    2. It creates the new controller and player. They keep the frame count and speed, the trim is cleared, and playback stays playing if it was.
    3. The **old picture stays on screen** until the new source's first frame is ready. Meanwhile the overlay's bottom-right block shows `Switching to KTLX…`. Cached frames usually make this immediate.
    4. When the first frame is ready, the old controller is disposed, which stops its watch and releases the FTP connection if idle. The `SweepCache` is cleared and the new site's map is projected (`SiteMapResource` misses on the site).
    5. **Recenter animation**: the view jumps so the new site sits at the screen position it had in the old projection, at the same zoom (forward-project the new site in the old geometry, then set the translation). It then animates to centered over 300 ms via a new `RadarViewport.animateTo(Matrix4)`, which reuses the reset animation.
    6. If the new source fails with no frames (e.g. a site is down), the error shows in the overlay with the new site selected. Clicking another site, or the old one, switches again.
- **Verification / Done Criteria**:
  - `cargo test -p darxen_core`:
    - The CSV parses, with ≥ 150 WSR-88D and ≥ 40 TDWR sites, unique ICAOs, and coordinates in range.
    - `by_icao("ktbw")`, `by_icao("TBW")` and `by_icao("TTPA")` all resolve.
    - `nearest` near Tampa returns KTBW or TTPA, depending on the point.
    - Every legacy `Sites.xml` site is present within 0.01°, or listed in the test's removed list.
    - The fixture metadata gives `KTBW`/`TTPA`.
  - `cargo test -p darxen_fetch`: `for_network` round-trips the reflectivity and velocity pairs and falls back for unmapped products.
  - `cargo run -p darxen_mapprep --bin radar-sites -- <stations.txt>` reproduces the checked-in CSV byte for byte.
  - `cargo clippy --workspace --all-targets` is clean, `flutter_rust_bridge_codegen generate` succeeds, and `flutter test` passes:
    - `site_layer_test.dart`: placement order puts the current site first; overlapping labels are dropped but the pips are kept; city labels avoid site rects; a tap at a pip's screen position resolves to that site through `screenToKm` + `unproject` (with a fake bridge); a tap 30 px away resolves to nothing; `S` toggles the layer.
    - `site_switch_test.dart` (fakes for the controller factory): the old frame stays shown until the new first frame; the old controller is disposed afterwards; frame count and speed carry over and the trim is cleared; the `Switching to…` text shows; a failed switch shows the error; the recenter animation ends with the new site at the canvas centre.
  - `flutter test integration_test -d linux` with the real FFI: tap KTLX's pip from a KTBW mock view and confirm `selectSite('KTLX')` is requested. A `unproject` round trip through the bridge matches Rust within 1e-6°.
  - GUI: with `flutter run -d linux --dart-define=RADAR_FILE=live://KTBW/N0Q`, check that:
    - zoomed out, neighbouring sites (KTLH, KJAX, KMLB, KAMX, KBYX, TTPA, TMCO) show as cyan pips with labels that win over city labels;
    - hovering shows the tooltip with lat/lon;
    - clicking KJAX recenters smoothly, shows `Switching to KJAX…` only briefly, and starts updating;
    - clicking TTPA switches the product to TR0;
    - clicking back to KTBW returns to N0Q.



# Planning

## Known issues

Misc:

## New features

TODO:
 * time-scaled playback for composite views (multiple sites, or several products from one site): a `FrameTiming` implementation where each frame's duration is proportional to the real gap between scans, with long gaps (outages, cadence changes) condensed to a frame or two. Single-site, single-product views stay on `UniformTiming`. Do this alongside compositing.
 * more animation export formats behind the `AnimationEncoder` trait: APNG (full colour), WebP, MP4 (via ffmpeg, for multi-day loops)
 * unbounded frame history: database-backed archive beyond the 60-frame cache and the server's 251-slot ring, so long loops are possible (e.g. render a multi-day hurricane passage). Thin out or skip trivial clear-air / empty scans. Probably needs a historical source (NCEI / AWS Level III archive) for backfill. GUI: scale the loop window and scrub back to earlier storms.
 * city names and radar site pips in CLI (`darxen-render`) output, reusing the app's label placement (sites before cities) and the bundled font from the metadata overlay
 * site search: type an ICAO or city name to jump to a radar site (keyboard and mobile alternative to clicking pips), plus a favourites/recent list
 * cursor readout (GRLevel3 status bar): azimuth/range from the radar, value under the cursor (`RadarRaster::value_of`), beam height, lat/lon
 * settings screen with persisted preferences (overlay `AnnotationConfig`, map layers, default site/product), replacing the temporary dart-define and keyboard toggles
 * in-app animation export: write the trimmed loop range to GIF from the GUI (save dialog, or the share sheet on mobile), reusing `darxen_render::animation` through the bridge
 * radar smoothing with marching squares (+ gui toggle)
 * GUI controls for selecting other radial products
 * support for raster products
 * support for storm tracks
 * support for warning/watch polygons
 * support for displaying multiple products within a single viewport (side by side and quad layouts)
 * support for compositing multiple radar frames from nearby sites (including a nationwide collage view)
 * darxen.org website build and publish (cloudflare free static hosting)
 * darxen android app build
