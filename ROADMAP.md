
# Ready to implement

## Radar loop animation (app) and animated GIF export (CLI)
- **Goal**: The app plays the frame window as a smooth loop, with keyboard control. Every frame is preloaded on the GPU, so stepping is instant, and the newest frame is held longer. `darxen-render` writes the same loop, with the same annotations, to an animated GIF. Builds on *Live site monitoring* (the frame window) and *Radar metadata overlay* (per-frame annotations, and the bottom-right block that gets a frame label).
- **Crate / File Targets**:
  - `crates/darxen_core/src/radar.rs`: add `parse_summary(bytes) -> FrameSummary`, a cheap header-only read.
  - `crates/darxen_core/src/animation.rs` (new top-level module): the playback schedule, shared by the app and CLI.
  - `crates/darxen_render/src/animation.rs` (new): `AnimationEncoder` trait and `GifEncoder`. Add the `gif` and `color_quant` dependencies.
  - `crates/darxen_render/src/bin/darxen-render.rs`: multi-frame inputs, and output format chosen by extension.
  - `crates/darxen_render/tests/animation_test.rs` (new).
  - `app/rust/src/api/radar.rs`: add `list_radar_frames(dir)`.
  - `app/lib/widgets/sweep_cache.dart` (new): `SweepCache`.
  - `app/lib/widgets/radar_view.dart`: draw from a `SweepCache` when one is provided.
  - `app/lib/widgets/radar_loop.dart` (new): `RadarLoopPlayer` and `RadarLoopShortcuts`.
  - `app/lib/widgets/live_radar.dart`, `app/lib/main.dart`: directory loops and wiring.
  - `app/test/radar_loop_player_test.dart`, `app/test/sweep_cache_test.dart` (new).
  - `app/integration_test/radar_loop_test.dart` (new).
- **Technical Design**:
  - **Playback schedule** (`darxen_core::animation`, pure):
    - `pub trait FrameTiming { fn durations(&self, scan_times: &[i64]) -> Vec<Duration>; }`. It returns one display duration per frame, oldest first.
    - This spec implements only `UniformTiming { frame: Duration /* default 250 ms */, last_dwell: Duration /* default 1.5 s */ }`, where every frame gets `frame` and the newest gets `last_dwell`.
    - The trait exists so the composite views' time-scaled timing (see Planning) can plug in later without changing the app or CLI.
    - The app and CLI both take their delays from this.
  - **Header-only frame listing**:
    - `darxen_core::radar::parse_summary(bytes) -> Result<FrameSummary, ParseError>` runs `wmo::frame` + `parse_headers` only, with no decompression. `FrameSummary` holds `site_id`, `site_lat`, `site_lon`, `product_code` and `volume_scan_epoch`.
    - The bridge's `list_radar_frames(dir: String) -> Result<Vec<LiveFrameInfo>, String>` (reusing the live struct; `seq = 0`) reads each regular file's first 4 KiB. It skips files that aren't Level III, sorts by scan time, and keeps only the most common `(site, product_code)` group. Skipped files are counted in a returned warning, or logged.
    - This lets `--dart-define=RADAR_FILE=<directory>` play a folder of saved scans, such as `sample_data/` or a downloaded archive.
  - **Flutter `SweepCache`** (owns GPU resources; one per viewport):
    - `Future<RadarSweepResource> obtain(String path)` deduplicates in-flight loads (`parse_radar_file` → `RadarSweepResource.create`).
    - `RadarSweepResource? ready(String path)` is a synchronous lookup.
    - `retainOnly(Iterable<String> paths)` disposes resources outside the window.
    - A byte budget (`radialBytes + 2 KiB` per entry, default 256 MiB) evicts the frames farthest from the current index first. That budget matters: 60 super-resolution 153 frames (720 × 1840 texels) would otherwise use about 320 MB. Evicted frames reload on demand.
    - `dispose()` releases everything.
    - The `SiteMapResource` stays shared, as it is today: `RadarView` already reuses it while site and range match.
  - **`RadarView` changes**:
    - New optional `SweepCache? sweeps` parameter. When it's set, `RadarView` never disposes a sweep, because the cache owns them.
    - When `filePath` changes and `sweeps.ready(path)` is non-null, the sweep swaps in the same frame (`setState` with no `await`).
    - Otherwise it keeps the old sweep on screen until `obtain` completes, as it does today.
    - Without a cache, the current behaviour is unchanged.
  - **`RadarLoopPlayer extends ChangeNotifier`**:
    - Constructed from a `ValueListenable<List<LiveFrameInfo>>`. The `LiveRadarController` frame list is exposed this way, and a static list is used for directories.
    - Also takes a `SweepCache`, a `FrameTiming`, and a `TickerProvider`.
    - State: `index`, `playing`, `speed` (multiplier: 0.25×, 0.5×, 1×, 2×, 4×), `frameCount`.
    - **Preloading**: on every window change it calls `retainOnly(window)` and then `obtain` for each frame, newest first, so the frame shown first is ready first.
    - **Playback**: a `Ticker` accumulates elapsed time and advances when the current frame's duration divided by `speed` has passed. If the next frame isn't ready yet, it holds the current frame (it never skips) and exposes `buffering = true`. Reaching the newest frame applies `last_dwell`, then wraps to the oldest.
    - **Live interplay**: `playing` takes precedence over the controller's `followLatest`. While stopped, the existing follow-latest and pinned-frame rules apply unchanged. A new frame arriving during playback just joins the loop, and a dropped frame at the current index moves playback to the next one.
    - **Window size**: `setFrameCount(n)` calls `LiveWatch.set_frame_count` for live sources, which backfills older scans. For directories it slices the newest `n`. The range is 2–60, default 12.
  - **Keyboard** (`RadarLoopShortcuts`, a `Shortcuts`/`Actions` wrapper around the viewport; on-screen controls are the separate scrubbing spec):
    - Space: play/pause.
    - ← / →: step one frame. This pauses playback.
    - Home / End: oldest / newest frame.
    - `-` / `+` (`=`): speed down / up.
    - `[` / `]`: frame count −1 / +1.
  - **Frame label**: the metadata overlay's bottom-right block gets a first line `▶ 7/12 · 1×`, or `❚❚ 7/12`, or `buffering 5/12` while a frame is loading, above `Next update …`. It's shown whenever the window has more than one frame.
  - **GIF encoding** (`darxen_render::animation`):
    - `pub trait AnimationEncoder { fn add_frame(&mut self, rgba: &[u8], delay: Duration) -> Result<(), RenderError>; fn finish(self: Box<Self>) -> Result<(), RenderError>; }`.
    - `pub fn encoder_for(path: &Path, width, height, palette_sample: &[Vec<u8>]) -> Result<Box<dyn AnimationEncoder>, RenderError>` chooses the encoder by extension. It supports `.gif` only now, and any other extension is an error that lists the supported ones. APNG, WebP and MP4 can be added later behind the same trait.
    - `GifEncoder`:
      - **One global palette**: NeuQuant (`color_quant`, sample factor 10) trained on up to 8 frames spread evenly across the loop (first, last and the newest included). Index 0 is reserved for transparency.
      - **Colour mapping**: nearest colour, with **no dithering**, because dithering puts noise into flat radar colours. Mapped results are cached in a `HashMap<[u8;3], u8>`, since radar frames reuse few colours.
      - **Frame differencing**: from the second frame on, pixels identical to the previous frame's *mapped* index become transparent. Each frame's rectangle is cropped to the bounding box of what changed, with disposal `Keep`, so the static map and annotations cost almost nothing after frame 1.
      - Delays are in centiseconds, rounded, minimum 2 cs (browsers clamp smaller ones). The loop repeats forever.
      - New `RenderError::Encode(String)` variant.
    - **Rendering is two passes**, so memory stays bounded for long loops:
      1. Render the palette sample frames.
      2. Render and encode each frame as a stream.
      Use `prepare_site` once, and prepare it again only when a frame's site or range differs (`SiteMismatch`). Use `prepare_sweep` per frame. Draw annotations per frame with `draw_annotations`, adding a bottom-right frame label `7/12` unless `--no-annotations` is given.
  - **CLI changes**:
    - Inputs, with frames sorted by scan time:
      - several positional files (shell globs work);
      - one positional directory (the same filtering as `list_radar_frames`, using `parse_summary`);
      - `--live SITE --frames N` (`cache.sync(source, N)`, with a warning when fewer than N come back).
    - With more than one frame, an output ending in `.gif` (or omitted: the default name becomes `<site>_<product>_<first>-<last>.gif`) writes an animation.
    - `.png` with several frames is an error that suggests `.gif`, or `--frame-index` to pick one frame.
    - New flags: `--delay MS` (250), `--last-delay MS` (1500), `--speed X`.
    - The summary line reports the frame count, palette size and file size.
- **Verification / Done Criteria**:
  - `cargo test -p darxen_core`:
    - `UniformTiming` gives the expected durations for 0, 1 and N frames. For a single frame, `last_dwell` applies.
    - `parse_summary` matches `parse` on both fixtures, and fails cleanly on truncated input and a non-Level III file.
  - `cargo test -p darxen_render`, `animation_test.rs`:
    - Encode 3 synthetic 64×64 frames, then decode with the `gif` crate's decoder. Check the frame count, delays in centiseconds, infinite looping and a palette of ≤ 256 entries.
    - Frames 2 and 3 cover only the changed bounding box.
    - Composing the decoded frames reproduces each input within a small colour tolerance.
    - An unsupported extension is an error.
    - One GPU test, skipped when there's no adapter, as the existing render tests do: renders the mock sweep twice through the full CLI path.
  - CLI: `cargo run -p darxen_render --bin darxen-render -- --live KTBW --frames 12 --overlays-dir app/assets/shapefiles -o /tmp/ktbw.gif` plays in a browser. Check that:
    - the radar colours have no dithering speckle;
    - the map is stable with no shimmer between frames;
    - the newest frame is held about 1.5 s;
    - the VT time changes per frame.
    Also run it on a directory: `darxen-render sample_data/ -o /tmp/s.gif`.
  - `cargo clippy --workspace --all-targets` is clean, `flutter_rust_bridge_codegen generate` succeeds, and `flutter test` passes:
    - `radar_loop_player_test.dart` uses a fake `SweepCache` and `tester.pump` time to cover: play advancing at 250 ms and dwelling 1.5 s on the newest frame; speed 2× halving delays; holding while a frame isn't ready (`buffering`); arrow-key step pausing playback; a live update during playback; `[`/`]` changing the frame count.
    - `sweep_cache_test.dart` covers deduplicated `obtain`, `retainOnly` disposal and budget eviction order.
  - `flutter test integration_test/radar_loop_test.dart -d linux` loads a 3-frame mock or fixture loop. After preloading, stepping changes the sweep within one frame (no `await` gap), and disposing the viewport releases every cached resource.
  - GUI: with `flutter run -d linux --dart-define=RADAR_FILE=live://KTBW/N0Q`, Space plays a smooth 12-frame loop, `]` grows the window (older scans backfill and join), and pan/zoom during playback stays smooth. With `RADAR_FILE=sample_data`, the directory loops too.



# Planning

## Known issues

Misc:
 * expand map visibility radius

## New features

TODO:
 * time-scaled playback for composite views (multiple sites, or several products from one site): a `FrameTiming` implementation where each frame's duration is proportional to the real gap between scans, with long gaps (outages, cadence changes) condensed to a frame or two. Single-site, single-product views stay on `UniformTiming`. Do this alongside compositing.
 * more animation export formats behind the `AnimationEncoder` trait: APNG (full colour), WebP, MP4 (via ffmpeg, for multi-day loops)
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
