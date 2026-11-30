
# Ready to implement

## Raster products: composite reflectivity, layer reflectivity, echo tops and VIL
- **Goal**: Show the whole-volume raster products that tgftp still publishes. Each is a grid of cells centred on the radar, not a tilt.
  - **Composite reflectivity**: the highest dBZ in any tilt above each spot.
  - **Layer maximum reflectivity**: low, mid and high layers.
  - **Echo tops**.
  - **Vertically integrated liquid**.

  They appear in the toolbar's "More" menu as a new "Whole volume" group, with their variants (range, layer) in the tilt menu. They play in loops, carry annotations and legends, and render in `darxen-render`, the same as radial products.
- **Measurements** (2026-11-30, newest file per directory at KTBW and TTPA, decoded with a throwaway script):

  | Dir | Code | Product | Packet | Grid | Cell | Levels (HW31–46) | HW47–49 | Sites (TDWR) |
  | --- | --- | --- | --- | --- | --- | --- | --- | --- |
  | `p37cr` | 37 | Composite Reflectivity, 124 nmi | `0xBA07` | 464×464 | 1 km (0.54 nmi) | ND, 5…75 dBZ (16) | max dBZ | 210 (49) |
  | `p38cr` | 38 | Composite Reflectivity, 248 nmi | `0xBA07` | 232×232 | 4 km (2.2 nmi) | ND, 5…75 dBZ (16) | max dBZ | 166 (5) |
  | `p41et` | 41 | Echo Tops | `0xBA07` | 116×116 | 4 km | ND, 0, 5…70 kft (16) | max kft | 211 (49) |
  | `57vil` | 57 | Vertically Integrated Liquid | `0xBA07` | 116×116 | 4 km | ND, 1, 5…70 kg/m² (16) | max kg/m² | 210 (49) |
  | `66lrm` | 66 | Layer Composite Reflectivity, layer 2 max | `0xBA07` | 116×116 | 4 km | ND, 5, 18, 30, 41, 46, 50, 57 dBZ (8), then 8 × `0x8000` blank | max dBZ, bottom kft, top kft (24–33) | 164 (3) |
  | `90lrm` | 90 | Layer Composite Reflectivity, layer 3 max | `0xBA07` | 116×116 | 4 km | as 66 | as 66 (33–60) | 164 (3) |
  | `67apr` | 67 | Layer Composite Reflectivity, AP removed (layer 1) | `0xBA07` | 116×116 | 4 km | as 66 | max dBZ, 0, top kft (0–24) | 162 (1) |

  - **Rows and columns**: the grids are square and centred on the radar, with 1 km cells out to 232 km for 37, and 4 km cells out to 464 km for 38 and to 232 km for the rest. Every row decodes to exactly the grid width.
  - **Product 65** (`00nll`, layer 1 max) exists at 23 sites, but the newest files are from 2022–23. Leave it out of the catalogue.
  - **No `0xBA0F` files** were seen. Decode both codes anyway: the ICD gives them the same layout.
  - **37 and 38** also carry a Graphic Alphanumeric Block (storm attribute pages). Ignore it here; the storm-cell item in Planning uses it.
  - **Legacy vs. digital**: ET (41) and VIL (57) are the legacy 16-level versions of EET (135) and DVL (134), which are digital radial products in the precipitation/derived Planning item. Ship the raster ones now. When EET/DVL land, the toolbar shows one "Echo tops" and one "VIL" entry and prefers the digital product, as the catalogue already does with `high_res`.
- **Raster Data Packet** (`0xBA0F`/`0xBA07`, ICD 2620001Y Figure 3-11), in halfwords:
  - packet code, `0x8000`, `0x00C0`;
  - I start and J start (km/4, display offsets; ignore them);
  - X scale integer, X scale fraction, Y scale integer, Y scale fraction (PUP display scaling, 1/2/4 in the samples; **not** the cell size);
  - number of rows, packing descriptor (2);
  - then each row: a byte count (not including itself), then bytes holding a 4-bit run (high nibble) and a 4-bit level (low nibble).
  - There is no column count. The width is the sum of the runs in a row. A row whose runs don't add up to the first row's width is a decode error.
  - The packet has no length field, which is why `symbology.rs` currently stops a layer at it.
- **Crate / File Targets**:
  - **`crates/darxen_core/src/radar/symbology.rs`**: decode `0xBA0F`/`0xBA07` into a new `RasterGrid { cols, rows, levels: Vec<u8> }` (row-major, row 0 north, column 0 west). Add `Symbology::rasters` alongside `radials`. Keep the existing "an unknown packet ends its layer" behaviour.
  - **`crates/darxen_core/src/radar/product_info.rs`**:
    - Families: `CompositeReflectivity`, `LayerReflectivity`, `EchoTops`, `Vil`.
    - Units: `Kft`, `KgPerM2`.
    - Rows for 37, 38, 41, 57, 66, 67 and 90, with `cell_km` in place of `bin_size_km`. Make it an enum or a `Shape::{Radial { bin_size_km }, Grid { cell_km }}` field, whichever reads better.
    - `MaxField::EchoTops` and `MaxField::Vil`.
    - The layer products' HW48/HW49 as the layer bottom and top, in kft.
    - `ProductFamily::ALL` keeps its digit-key order 1–8. Add the new families after it, in a separate list for the "More" menu, with no digit keys.
  - **`crates/darxen_core/src/radar/raster.rs`**: `RadarRaster` gains a geometry enum:
    ```rust
    pub enum SweepGeometry {
        Polar { num_radials: u32, num_bins: u32, first_bin_km: f32, bin_size_km: f32 },
        Grid { cols: u32, rows: u32, cell_km: f32 },
    }
    ```
    - It replaces the four polar fields. Keep `max_range_km`; for a grid it is half the grid width, `cols × cell_km / 2`, which framing and map LOD use.
    - `level(row, bin)` becomes `level_at_km(east_km, north_km)`, shared by both geometries, for the cursor readout item. Keep a polar-only accessor if tests want it.
    - `RadarMetadata` gains `layer_kft: Option<(u16, u16)>`, and `elevation_deg` is `None` for grids.
    - Value scale: `ValueScale::Thresholds { codes, factor: 1.0 }` as is. `Threshold::decode` already handles `0x8002` (ND) and `0x8000` (blank), so the 8-level products come out with 7 values plus ND.
  - **`crates/darxen_core/src/radar/palette.rs`**:
    - Composite and layer reflectivity use the reflectivity colours.
    - New NWS-style ramps for echo tops (kft) and VIL (kg/m²).
  - **`crates/darxen_core/src/annotation.rs`**:
    - Product line: `CR 124 nmi`, `CR 248 nmi`, `LRM low 0–24 kft (AP removed)`, `LRM mid 24–33 kft`, `LRM high 33–60 kft`, `ET`, `VIL`.
    - No elevation or SAILS label for these.
    - Max value in the product's units.
    - Legend in kft and kg/m², with the 8-level layer legends showing 7 swatches.
  - **`crates/darxen_fetch/src/catalog.rs`**: add pseudo-tilts next to `Tilt::LongRange`, with ids for URIs and the bridge:
    - `Range124` (`124`) and `Range248` (`248`) for CR;
    - `LayerLow` (`ll`), `LayerMid` (`lm`) and `LayerHigh` (`lh`) for the layer products;
    - `Volume` (`v`) for ET and VIL.

    Entries, for WSR-88D and TDWR wherever the directory exists:
    - CR: `p37cr` / `p38cr`, aliases `NCR` / `NCZ`;
    - layers: `67apr` / `66lrm` / `90lrm`, aliases `NLA` / `NML` / `NHL`;
    - ET: `p41et`, alias `NET`;
    - VIL: `57vil`, alias `NVL`.
    - `available_choices` offers TDWR sites CR 124, ET and VIL. The layer products and CR 248 are WSR-88D only (only 1–5 TDWR sites carry them).
  - **`crates/darxen_render/src/radar.wgsl`, `gpu.rs`** and **`app/shaders/radar.frag`**: a grid mode.
    - New uniforms: `u_grid` (0/1), `u_cols`, `u_rows`, `u_cell_km`.
    - In grid mode the shader computes `col = floor(east_km / cell_km + cols / 2)` and `row = floor(-north_km / cell_km + rows / 2)`, with `east_km = d.x / px_per_km` and `north_km = -d.y / px_per_km`.
    - It samples the `cols × rows` texture at the texel centre, with alpha 0 outside the grid.
    - Keep the single exit point in `radar.frag` (flutter/flutter#190809).
    - Grid cells are squares in the radar's azimuthal-equidistant plane. That's the RPG's Cartesian grid to well within a cell at these ranges, so no reprojection is needed.
  - **`app/rust/src/api/radar.rs`**: the frame carries the geometry, as `grid: bool` plus `cols`/`rows`/`cell_km`. Its texture is `cols × rows` for grids.
  - **`app/rust/src/api/products.rs`**:
    - `Family` gains the four families.
    - `TiltInfo` gains a `label: Option<String>`: `124 nmi`, `248 nmi`, `Low 0–24 kft`, `Mid 24–33 kft`, `High 33–60 kft`, or none for `Volume`. It replaces the `long_range` special case, with `225 nmi` for TDWR long range.
  - **`app/lib/widgets/product_toolbar.dart`**:
    - A "Whole volume" group in `moreProductGroups`, with one-line `productDescriptions`. For example:
      - CR: "the strongest echo in any tilt: shows storms the lowest tilt overshoots";
      - ET: "how high the echoes reach: tall tops mean strong updrafts";
      - VIL: "the water and ice in the column: high values mean heavy rain or hail".
    - The tilt menu shows `label` when present, and hides itself when a family has a single `Volume` entry.
  - **`app/lib/widgets/radar_source_controller.dart`**:
    - Switching between a radial family and a grid family picks the grid family's first variant.
    - Switching back to a radial family restores the last radial tilt, the way `longRange` is handled today (`radar_source_controller.dart:422`).
    - The freshness gate is unchanged: raster products update once per volume.
  - **`crates/darxen_render/src/bin/darxen-render.rs`**: grid products work from files and `--live`, e.g. `--product NCR`.
  - **Fixtures**: fetch new `sn.last` samples into `crates/darxen_core/tests/samples/` (`cr-37`, `cr-38`, `et-41`, `vil-57`, `lrm-66`, `lrm-90`, `apr-67`).
    - Pick a site with active weather so the grids aren't empty.
    - Also take a `p94r0` file from the **same volume** as the 37 sample, for the orientation test.
- **Verification / Done Criteria**:
  - `cargo test --workspace`:
    - **Packet decode**: each fixture decodes to the grid in the table above, with the width equal to the height, every row's runs adding up to the width, and `skipped_packets` empty.
    - **Orientation**: for every 37 cell ≥ 30 dBZ within 100 km, the 0.5° BR (94, same volume) has a non-empty bin within 2 km of that point at least 70 % of the time. A grid flipped north–south or east–west fails this badly.
    - **Values**:
      - 66 classifies levels 1–7 to 5, 18, 30, 41, 46, 50 and 57 dBZ, and levels 8–15 as `Empty`;
      - ET level 1 is 0 kft;
      - `layer_kft` is `(24, 33)` for 66.
    - **Annotations**: product lines and legends for each product.
    - **Catalogue**: KTBW offers CR 124/248, the three layers, ET and VIL; TTPA offers CR 124, ET and VIL; 65 isn't listed.
    - **GPU render** (`darxen_render`): a synthetic 4×4 grid with one coloured cell renders that cell in the right quadrant, and nothing outside the grid; the polar render tests still pass.
  - `flutter test`: the "More" menu shows the "Whole volume" group; the tilt menu labels the variants and is hidden for ET and VIL; switching BR 1.3° → CR → BR returns to 1.3°.
  - **CLI**: `darxen-render --live KTBW --product NCR --overlays-dir app/assets/shapefiles -o cr.png` lines up with the coastline and with a BR render of the same volume. A 12-frame `--product NET` GIF plays.
  - **GUI** (`flutter run -d linux`):
    - CR, the layers, ET and VIL loop with legends and overlay text;
    - 37's 1 km grid stays crisp when zoomed in;
    - pan and zoom performance matches BR.

# Planning

## Known issues

Misc:
 * loading darxen.org for the first time shows a confusing blank screen before the map loads
 * frame load errors aren't copy/pastable, and the UX is rough. Show a short human-readable message (e.g. "Couldn't reach the radar server, showing cached data") with the technical details (error chain, URI, site/product, transport) behind a "Details" expander, as selectable text with a copy button.
 * site names (and other map labels) can render under the product selector toolbar when they're near the top of the map view. Treat the toolbar (and the other overlay corners) as keep-out regions in label placement, or inset the label area.
 * roads blend in with county lines. Give roads a distinct colour (orange or red) so the two layers read apart, and check the result against the radar palettes.
 * Darxen's Android Auto app doesn't appear in a real car (tested with a Pioneer head unit), only on the Desktop Head Unit. Android Auto lists a templated Car App Library app only if it trusts how the app was installed: Play has to vouch for it, which means an account on the phone owns it in its Play library with a matching signing key. Android Auto's "Unknown sources" developer setting doesn't cover templated apps, and `adb install -i com.android.vending` doesn't help, because Android Auto reads the install's initiating package (`com.android.shell`), not the recorded installer. The DHU skips these checks. Fix: install through a Play internal testing track (see the Play Store item under New features).
 * the car screen can leave its "Darxen car" virtual displays behind: a bug report after several DHU and car sessions listed six of them still alive in SurfaceFlinger. Check that `DarxenCarScreen.release()` runs on every way a session ends (surface destroyed, session destroyed, process kept alive between connections), and release the display when the screen's lifecycle is destroyed.
 * once a remembered radar opens there's no way to opt back in to location: "Use my location" is only on the first-run welcome card, and `G` only recentres an existing fix. After saying no to the browser's prompt (the web asks once per load until the grant is permanent or refused), the user is stuck, and Firefox's site-permissions panel lists location only after the site has asked. Add a "My location" map button: with a fix it recentres (like `G`); without one it calls `request()` (opting back in) and shows the dot; when the browser has blocked the site it says so ("Location is blocked for this site; allow it from the address bar").

## New features

TODO:
 * unbounded frame history: database-backed archive beyond the 60-frame cache and the server's 251-slot ring, so long loops are possible (e.g. render a multi-day hurricane passage). Thin out or skip trivial clear-air / empty scans. Probably needs a historical source (NCEI / AWS Level III archive) for backfill. GUI: scale the loop window and scrub back to earlier storms.
 * favourite radar sites: star sites in the radar chooser, with a Favourites section above Recent, and favourites shown with a star on their map pips
 * cursor readout (GRLevel3 status bar): azimuth/range from the radar, value under the cursor (`RadarRaster::value_of`), beam height, lat/lon
 * settings screen with persisted preferences (overlay `AnnotationConfig`, map layers, default site/product), replacing the temporary dart-define and keyboard toggles
 * in-app animation export: write the trimmed loop range to GIF from the GUI (save dialog, or the share sheet on mobile), reusing `darxen_render::animation` through the bridge
 * radar smoothing with marching squares (+ gui toggle)
 * (maybe) volume-only loop toggle: hide SAILS supplemental cuts for an evenly spaced loop (key, toolbar control, CLI `--no-sails`), with the frame count meaning visible frames. Decide after trying the SAILS labels.
 * precipitation and derived radial products (GRLevel3's RAINFALL / DERIVED menus): DSP 138, DAA 170, DTA 172, DPR 176 (generic packet 28), DVL 134, EET 135, DHR 32, plus the 16-level OHP/THP/STP (78/79/80). Each needs a palette and legend, and accumulations need an "inches" unit setting. Add them as a third group under "More".
   - The 2026-11-30 tgftp check found more of these, all radial (packet 16 unless noted):
     - OHA 169 (`169oh`, `0xAF1F`), the one-hour accumulation;
     - DUA 173 (`173u1`/`173u3`), user-selectable accumulation;
     - DOD 174 and DSD 175, the one-hour and storm-total difference accumulations;
     - HHC 177, hybrid hydrometeor classification;
     - 197 (`197rr`, AWIPS id `NRR`), a Build 19 rain-rate product: confirm its name and units in the ICD.
   - Several (138, 174, 175, 78–80) were weeks or months old at KTBW. They only update when it rains, so the freshness gate must not hide them as "stale".
   - EET 135 and DVL 134 replace the raster ET 41 and VIL 57 from the raster spec; show one entry each, preferring the digital product.
 * storm cells, tracks and detections: symbol overlays drawn on any product, each toggled as a map layer. Decode the graphic packets these products use:
   - 58 STI storm tracks (`58sti`): packets 2 (special symbol), 15 (storm ID), 23/24 (past and forecast track positions);
   - 59 HI hail index (`p59hi`): packet 19 (hail positions, with POH/POSH);
   - 141 MD mesocyclones (`141md`): packets 20 (point features), 8 (text), 23/24 (tracks);
   - 61 TVS tornado vortex signatures (`61tvs`): packets 12 and 26 when a TVS is present; the sample had no symbology block, only GAB/TAB.

   Clicking a cell shows its attributes from the products' Graphic Alphanumeric / Tabular Alphanumeric Blocks, and from the storm attribute pages in the 37/38 GAB. These come once per volume, so they line up with each frame in the loop. GRLevel3 draws these as cell icons with forecast-track tick marks.
 * melting layer overlay (166 ML, `166m0`…`166mb`, sub-0.5° `166mx`–`z` at four sites): contour packets `0x0802` (colour) and `0x0E03` (linked contour vectors), four contours per tilt (the melting layer's bottom and top, at the beam centre and edges). Draw them as rings over the matching tilt of any product: they show where the beam crosses the bright band, which explains odd CC/ZDR/HCA rings.
 * VAD wind profile (48 VWP, `48vwp`): packets 10 (axes), 8 (labels) and 4 (wind barbs) form a time-height chart of wind barbs, not a map. Show it as a side panel or popup per site, drawn from decoded barbs (height, direction, speed, RMS) rather than the packet's own layout.
 * radar status and outage messages: 75 FTM free text (`75ftm`, plain text such as "KTBW WILL BE OFFLINE FOR MAINTENANCE UNTIL APPROXIMATELY 1600Z") and 2 GSM general status (`p2gsm`: VCP, operating mode, alarms). When a site has no recent scans, show its newest FTM (if recent) in the "No recent scans" note and the site tooltip, instead of leaving the user guessing.
 * the remaining products on tgftp, for completeness; low priority:
   - 113 CFC clutter filter control (`113f*`, 16-level radial, a technical product);
   - 81 DPA digital precipitation array (packet 17, a 131×131 HRAP grid; would need a third shader geometry);
   - 82 SPD supplemental precipitation data, 62 SS storm structure and 74 RCM radar coded message (stand-alone tabular/alphanumeric, which our block parser doesn't read yet);
   - 152 RSL Archive III status (generic packet 28).
   - Skip: `00hml` (hydrologic XML, not radar), `00nnn`, `00rr2` (no radar sites), `00nll` (product 65, stale since 2023) and super-res `00n*b/g` (stale, already left out).
 * support for warning/watch polygons
 * support for displaying multiple products within a single viewport (side by side and quad layouts)
 * support for compositing multiple radar frames from nearby sites (including a nationwide collage view)
 * darxen android app build
 * Android Auto: weather radar on the car display, safely and compliantly. Android Auto only lets third-party apps use approved categories and templates (the Car App Library), with a limited set of interactions and no custom drawing while the car is moving. So find out whether a radar map qualifies (e.g. under the weather or navigation/POI categories, or with a map template, or as a parked-only experience), and design within the driver-distraction rules: glanceable, auto-updating, no fiddly controls, nothing animated that demands attention. Depends on the Android build.
 * publish the Android app on the Play Store, starting with an internal testing track, which is also what gets Android Auto to list Darxen in a real car (see Known issues). Needs a Play developer account, an upload/release signing key kept out of the repo, a release build (`flutter build appbundle`), the store listing (art assets below) and the data-safety and content-rating forms. Add two build flavours: a base phone app without the Car App Library service, permissions and `automotive_app_desc` metadata, and one with Android Auto, so the base app can go through review on its own first and the car app (which has its own driver-distraction review) can follow on its own track. Document building, signing and uploading each flavour in `app/README.md`.
 * art assets: app icons (Android adaptive, iOS, desktop), Play Store feature graphic and screenshots. Render real storms in-app for these, using notable events pulled from the Level III archive (NCEI / AWS), which shares the historical source with unbounded frame history.
 * darxen.org homepage: what Darxen is, screenshots, download links (Play Store, desktop builds), and the source link. Reuse the art assets.
 * open-source license notices in shipped builds (see `THIRD-PARTY.md`):
   - an About / Licenses screen in the app (`showLicensePage`), with the Noto Sans Mono OFL and the public-domain data credits added through `LicenseRegistry.addLicense`, and the Rust crate licenses generated by `cargo-about`;
   - `darxen-render --licenses`, since the binary embeds the font;
   - a `cargo-deny` license check in CI.
 * time-scaled playback for composite views (multiple sites, or several products from one site): a `FrameTiming` implementation where each frame's duration is proportional to the real gap between scans, with long gaps (outages, cadence changes) condensed to a frame or two. Single-site, single-product views stay on `UniformTiming`. Do this alongside compositing.
 * more animation export formats behind the `AnimationEncoder` trait: APNG (full colour), WebP, MP4 (via ffmpeg, for multi-day loops)
 * city names and radar site pips in CLI (`darxen-render`) output, reusing the app's label placement (sites before cities) and the bundled font from the metadata overlay
