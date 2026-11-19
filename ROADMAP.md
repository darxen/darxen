
# Ready to implement

## Map rendering performance at wide zoom (multi-tier LOD, feature pruning, county dash cutoff)
- **Goal**: Keep map panning and zooming above 60 FPS (< 8 ms per frame) across the entire zoom range, specifically eliminating the < 1 FPS stall when zoomed out to the widest views where rivers, highways and counties are all still visible (`pxPerKm` 0.15–0.8).
- **Crate / File Targets**:
  - `crates/darxen_mapprep/src/main.rs`: prune sub-tolerance micro-features and short dead-end river/highway fragments; report segment counts per layer.
  - `app/assets/shapefiles/*`: regenerate the checked-in pre-simplified assets by running `tools/prepare-map-assets.sh ../shapefiles`.
  - `crates/darxen_core/src/overlay/lines.rs`: add finer intermediate LOD tiers and sub-pixel feature/part pruning in `project_lod`.
  - `app/lib/widgets/overlay_painter.dart`: update `lodTolerancesKm`, add a solid-stroke fallback for dashed layers at low `pxPerKm`, and bound `SegmentGrid` cell sizes across the expanded LOD ladder.
  - `app/lib/widgets/radar_viewport.dart`: tune `standardMapOverlays` `minPxPerKm` thresholds so layers hide before their features collapse below a few pixels.
  - `app/test/map_layers_test.dart` & `app/integration_test/radar_render_test.dart`: add a worst-case benchmark right above the rivers/highways/counties visibility cutoffs.
- **Technical Design**:
  - **Why FPS drops below 1 today**:
    1. `DEFAULT_LOD_TOLERANCES_KM` is `[0.0, 1.0, 4.0, 16.0]` with `maxLodTolerancePx = 0.5`. At `pxPerKm = 0.51` (a ~2,000 km view), `1.0 * 0.51 > 0.5`, so `lodLevelFor` picks **level 0 (zero simplification, ~783k segments)**. Even at `pxPerKm = 0.30` (where rivers and highways hide, spanning ~4,000 km across a desktop window), it only picks level 1 (`1.0 km`).
    2. Douglas–Peucker (`simplify`) always keeps the first and last vertex of every polyline part. Thousands of short rivers, highway spurs and small island rings therefore never drop below 1 segment (2 vertices) at any tolerance, flooding Skia/Impeller with tens of thousands of 1–2 px strokes.
    3. Counties stay visible and **dashed** down to `pxPerKm = 0.15`, where a typical 40 km county is 6 px wide (less than one 4+3 px dash period), forcing `dashSegments` to slice and draw virtually the entire CONUS county grid.
  - **`darxen-mapprep` cleanup & asset regeneration**:
    - Filter out degenerate polyline parts (`< 2` distinct vertices or total arc length `< tolerance`) and tiny closed rings (perimeter `< 4.0 * tolerance`) in `write_lines` and `boundary_arcs`.
    - Run `tools/prepare-map-assets.sh ../shapefiles` to regenerate `app/assets/shapefiles/*.{shp,shx,dbf}` and include the updated assets in the commit.
  - **Expanded LOD ladder & feature pruning (`darxen_core::overlay::lines`)**:
    - Change `DEFAULT_LOD_TOLERANCES_KM` to `[0.0, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0]`. Now simplification engages as soon as `pxPerKm <= 2.0` (around zoom 0.7× on a 1000 px window) and steps smoothly every factor of 2 in zoom.
    - **Sub-pixel part culling in `project_lod`**: when `tolerance > 0.0`, after simplifying a part, if the simplified part has only 2 vertices (`kept.len() == 2`) and the distance between its endpoints is `< tolerance` (i.e. < 0.5 px on screen) — or for a closed ring (`first == last`), its bounding-box diagonal is `< 2.0 * tolerance` — drop the part entirely instead of emitting a sub-pixel dot/sliver.
  - **Layer visibility & dash cutoffs (`radar_viewport.dart` / `overlay_painter.dart`)**:
    - Raise `minPxPerKm` in `standardMapOverlays` to match readable feature sizes:
      - `rivers.shp`: `0.5` (was `0.3`)
      - `highways.shp`: `0.4` (was `0.3`)
      - `counties.shp`: `0.35` (was `0.15`; at 0.35 px/km a 40 km county is ~14 px wide, ~2 dash periods)
      - `states.shp`: `0.0` (always visible)
    - In `ProjectedOverlay.segmentsFor`, only dash a layer when `geometry.pxPerKm >= 0.5` (or octave `>= -1`), falling back to solid lines if a dashed layer is viewed at wider zoom.
    - Size `SegmentGrid` cells per level as `max(20.0, tolerance_km * 40.0)` so the 8-level ladder doesn't create oversized cells at `20 × 4^7`.
- **Verification / Done Criteria**:
  - `tools/prepare-map-assets.sh ../shapefiles` runs cleanly and updates `app/assets/shapefiles/`.
  - `cargo test -p darxen_core` & `cargo test -p darxen_mapprep`:
    - `project_lod` at `tolerance = 4.0` drops open 2-point parts shorter than 4 km and closed rings smaller than 8 km, while keeping long straight segments (e.g. a 100 km straight state border of 2 vertices).
    - The `--ignored` hemisphere LOD benchmark reports total segment counts at each of the 8 levels and stays under 35 MB total across all 8 levels.
  - `flutter_rust_bridge_codegen generate` (if any bridge signature changed), `cargo clippy --workspace --all-targets`, and `flutter test` pass:
    - `lodLevelFor` selects the expected tier across the 8-level ladder.
    - `SegmentGrid` cell sizes stay bounded across all 8 levels.
  - `flutter test integration_test -d linux`:
    - Add a benchmark at the **worst-case all-layers threshold** (`pxPerKm = 0.51`, all 4 layers visible on a 1200×900 canvas) and just above the counties threshold (`pxPerKm = 0.36`): total segments passed to `drawRawPoints` per frame must be `< 30,000`, and median paint time must be `< 4 ms` (> 120 FPS headroom).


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


## Product selector: readable product toolbar, tilts, dual-pol, SRV and SW
- **Goal**: A toolbar above the map switches the product with plain-English names: Reflectivity, Velocity, Storm-relative velocity, Spectrum width, and the dual-pol products. It also switches the elevation tilt, showing the real angle. The three everyday products are one click or one key away, and switching back to the previous product is instant. Adds decoding and palettes for SRV, SW, ZDR, CC, KDP and HCA, and fixes the super-resolution directory names. Builds on the *Radar site picker* (`RadarSourceController`, network-aware products) and the *Loop control bar* (state carried across switches).
- **Crate / File Targets**:
  - `crates/darxen_core/src/radar/product_info.rs`: new kinds, families and rows.
  - `crates/darxen_core/src/radar/raster.rs`: generic 16-level threshold decoding, scale/offset decoding and categorical palettes. Palette builders may move to a new `radar/palette.rs`.
  - `crates/darxen_core/src/annotation.rs`: units, max values and a categorical legend.
  - `crates/darxen_core/tests/fixtures/`: one live sample each of 56, 30, 159, 161, 163, 165 and 153. Capture them with `darxen-render --live … --cache-dir` and copy them from the cache.
  - `crates/darxen_fetch/src/source.rs`: the product catalogue (family × tilt × resolution → directory), the corrected `PRODUCT_CODES` and new aliases.
  - `app/rust/src/api/products.rs` (new). Then regenerate the bindings.
  - `app/lib/widgets/product_toolbar.dart` (new): `ProductToolbar`, `TiltMenu`, `MoreProductsMenu`.
  - `app/lib/widgets/radar_source_controller.dart` (or wherever the site picker put `RadarSourceController`): `selectProduct`, `selectTilt`, and the warm previous product.
  - `app/lib/main.dart`: a `Column` of the toolbar, the viewport and the control bar.
  - `app/test/product_toolbar_test.dart` and `app/test/product_switch_test.dart` (new).
- **Technical Design**:
  - **Families** (`product_info.rs`):
    - `ProductFamily` is one of: `Reflectivity`, `Velocity`, `StormRelativeVelocity`, `SpectrumWidth`, `DifferentialReflectivity`, `CorrelationCoefficient`, `SpecificDifferentialPhase`, `HydrometeorClass`.
    - Each family has a `display_name` ("Reflectivity", "Velocity", "Storm-relative velocity", "Spectrum width", "Differential reflectivity", "Correlation coefficient", "Specific differential phase", "Hydrometeor classification") and a `short` code (BR, BV, SRV, SW, ZDR, CC, KDP, HCA). The toolbar uses the display names, and the overlay keeps the compact labels.
    - `ProductKind` is replaced by `family` plus `Units` (dBZ, m/s, dB, unitless, °/km, category).
  - **New table rows**:
    - 56 SRV and 30 SW are 16- and 8-level radial products.
    - 159 ZDR, 161 CC and 163 KDP are 256-level digital products.
    - 165 HCA is 256-level categorical.
    - Take bin sizes, level counts and the max-value HWs from ICD 2620001 Tables III and V, and check them against the new fixtures. Don't carry over assumed values.
  - **16-level thresholds** (fixes the existing approximations for 19 and 27, and covers 56 and 30): decode PDB HW31–46 as the ICD's data-level threshold codes. The high byte holds flags (bit 0 = no value / ND, bit 1 = RF, and the `<`, `>`, `+`, `−` bits); the low byte holds the value, with the scaling flags applied. The palette and the legend then use real values per level instead of `5n dBZ`. 8-level SW uses the same path.
  - **Scale/offset products** (159/161/163): value = `(N − offset) / scale`, with scale = HW31–32 and offset = HW33–34 as IEEE-754 `f32`, read from the header of every product, never constants. The leading and trailing flag levels (HW36 max data level, and the count from the ICD table) are transparent. `RadarMetadata.value_scale` becomes `enum ValueScale { Linear { min, step }, ScaleOffset { scale, offset, first_data_level, last_data_level }, Categorical }`, and `value_of` follows it.
  - **HCA**: the levels are the ICD class codes (0 ND, 10 BI, 20 GC, 30 IC, 40 DS, 50 WS, 60 RA, 70 HR, 80 BD, 90 GR, 100 HA, 110 LH, 120 GH, 140 UK, 150 RF). Confirm the rest of the table from the ICD past line 5531. Each class has a fixed colour, and every other level is transparent.
  - **Palettes**:
    - SRV uses the velocity palette.
    - SW: a grey-to-orange ramp over 0–20 m/s.
    - ZDR: a diverging ramp over −4…+8 dB, neutral at 0.
    - CC: a ramp over 0.2…1.05, with the 0.8–0.97 band (debris and melting layer) clearly separated.
    - KDP: a ramp over −2…+10 °/km.
    - Colours are set in one palette module, and `darxen-render` shows the same palettes.
  - **Legend**: `Legend` becomes `enum { Ticks(..), Categories(Vec<(level, short, long)>) }`. HCA draws a column of colour swatches with the short codes. The Dart and Rust drawers both handle it.
  - **Max value**: the bottom-left overlay line shows max values only for the products whose PDB carries them, per Table V. Other products show just the label and tilt.
  - **Product catalogue** (`darxen_fetch::catalog`):
    - `ProductChoice { family, tilt: Tilt, high_res: bool }` maps to a `ProductSpec` directory per `Network`:
      - WSR-88D tilts, lowest first: `0`, `a`, `1`, `b`, `2`, `3`, with the directory suffix `r0/ra/r1/rb/r2/r3` (`v…`, `x…`, `c…`, `k…`, `h…`, `rm0…3` for SRV: tilts 0–3 only).
      - High-resolution reflectivity and velocity: `00n0b`, `00nab`, `00n1b`, `00nbb`, `00n2b`, `00n3b` / `00n0g`, `00nag`, `00n1g`. The velocity tilts are only those that exist on the server.
      - SW: `p30sw`, tilt 0 only.
      - TDWR: Reflectivity `180z0..z2` plus a `LongRange` pseudo-tilt `186zl`, and Velocity `182v0..v2`. The other families are unavailable on TDWR.
    - `available_choices(network) -> Vec<ProductChoice>` builds the list for the toolbar.
    - **Bug fix**: `PRODUCT_CODES` maps `00n0b`… to 153 and `00n0g`… to 154 (the `153r0`/`154v0` directories don't exist on tgftp), along with the codes for every new directory.
    - New aliases: `N0B`, `N0G`, `N0S`, `N0X`, `N0C`, `N0K`, `N0H` and `NSW`, with the tilt variants generated from the catalogue. A test proves every catalogue directory parses and maps to its code.
    - `ProductSpec::for_network` (from the site picker) maps a `ProductChoice` instead, so the family and nearest tilt carry over between networks.
  - **Bridge `api/products.rs`**: `available_products(icao) -> Vec<ProductChoiceInfo { family, display_name, short, tilts: Vec<TiltInfo { id, nominal_deg, label }>, high_res_available }>` and `live_uri_for(icao, choice) -> String`. Both are sync.
  - **Toolbar** (`ProductToolbar`, docked above the map, 44 dp, same background as the control bar):
    - **Quick products**: three always-visible segmented chips, "Reflectivity", "Velocity" and "Storm-relative", with the selected one filled.
    - **More products**: a "More ▾" menu grouped as *Dual-pol*: Differential reflectivity (ZDR), Correlation coefficient (CC), Specific differential phase (KDP), Hydrometeor classification (HCA); and *Doppler*: Spectrum width (SW). Each entry has a one-line description for less familiar users, e.g. "CC: how alike the targets are; low values can mean debris or hail". When one of these is selected, it shows as a fourth filled chip until you go back to a quick product.
    - **Tilt menu**: `Tilt 0.5° ▾`. Entries are ordered lowest first and labelled by angle. The angle is the real `elevation_deg` from the newest frame seen for that tilt, cached per site and family; until a tilt has been seen, it shows the nominal angle with `~`. The lowest entry also says "lowest".
    - **HD toggle**: a chip with tooltip "Super-resolution: 0.25 km bins, 0.5° beams". It only appears when the family and tilt have a high-resolution directory, and defaults on for Reflectivity and Velocity.
    - Families and tilts the current network lacks are disabled with a tooltip ("Not available from TDWR sites").
    - Under 520 dp, the toolbar collapses to two dropdowns: product (quick products first) and tilt.
  - **Keys** (added to the existing shortcut wrapper; no clashes with T/L/S/I/O/X/Space/arrows/[ ]/−/+):
    - `1` Reflectivity, `2` Velocity, `3` Storm-relative, `4` Spectrum width, `5` ZDR, `6` CC, `7` KDP, `8` HCA.
    - PageUp / PageDown: tilt up / down.
    - `` ` ``: previous product (family, tilt and HD), like a TV's "last channel".
    - `H`: toggle HD.
  - **Switching** (`RadarSourceController.selectProduct(choice)` / `selectTilt` / `previousProduct`):
    - It keeps the site, the projected map (`SiteMapResource` hits) and the view transform, carries over the frame count and play/pause state, and clears the trim.
    - The old picture stays until the new product's first frame is ready, with `Loading Velocity 0.5°…` in the overlay's bottom-right block.
    - **Warm previous product**: the previously viewed product's controller, monitor and `SweepCache` entries stay alive for 5 minutes after you switch away. Switching back within that time is instant and keeps its loop position. Older warm products are disposed. Both caches share the global sweep budget, with the warm product's frames evicted first. Two watched products cost at most one extra `LIST` per volume scan on the shared connection.
    - **Stale tilts**: some tilt directories (e.g. `ra`/`rb`) only update in certain VCPs. If a product's newest frame is more than 20 minutes older than the newest frame of tilt 0, the overlay shows `No recent scans at this tilt (VCP 35)`, and the tilt menu marks that entry as stale.
  - **CLI**: `--product` accepts the new aliases. `darxen-render` renders every new product with its palette and legend, with no CLI-specific code beyond aliases.
- **Verification / Done Criteria**:
  - `cargo test -p darxen_core`, using each new fixture:
    - 16-level threshold decoding gives the documented values on the 19, 27 and 56 fixtures, compared against levels and values written down by hand from the PDB in the test.
    - Scale/offset decoding uses the header floats. A test asserts that the fixture's scale and offset are read from HW31–34, and that a synthetic header with different floats changes `value_of`.
    - HCA class codes map to the categorical legend.
    - Every `PRODUCTS` row has a palette, and no non-flag level is transparent for a linear product.
    - The annotation lines for each new family are right.
  - `cargo test -p darxen_fetch`:
    - Every catalogue entry's directory parses and has a code.
    - `00n0b` → 153.
    - `available_choices(Tdwr)` contains only Reflectivity (3 tilts and LR) and Velocity (3 tilts).
    - `for_network` keeps the family and picks the nearest tilt.
  - CLI: `darxen-render --live KTBW --product <alias>` writes a PNG for N0X, N0C, N0K, N0H, N0S, NSW and N0B. Check each against the GRLevel3 colour conventions for that product.
  - `cargo clippy --workspace --all-targets` is clean, `flutter_rust_bridge_codegen generate` succeeds, and `flutter test` passes:
    - `product_toolbar_test.dart`: the quick chips select; "More" shows grouped entries with descriptions; a selected "More" product appears as a fourth chip; tilt labels show the real angle once known and `~` before; TDWR disables families; HD only shows where available; the narrow layout collapses to two dropdowns; keys 1–8, PageUp/PageDown, `` ` `` and `H`.
    - `product_switch_test.dart`: the site, map and view are kept; the old picture stays until the first frame; switching back within 5 min reuses the warm controller (no new watch) and keeps its loop position; the warm product is disposed after 5 min and when a third product is chosen; the stale-tilt message shows.
  - GUI: with `flutter run -d linux --dart-define=RADAR_FILE=live://KTBW/N0Q`, check that:
    - `1`/`2`/`3` and `` ` `` flip between reflectivity, velocity and SRV with no reload flash after the first visit;
    - PageUp walks the tilts with real angles in the menu;
    - CC and HCA render with readable legends;
    - switching to TTPA disables the dual-pol chips and keeps Velocity selected if it was.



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
 * SAILS / MESO-SAILS merged lowest-tilt loop (GRLevel3's AVSET/SAILS view): watch `p94r0` together with its supplemental 0.5° cuts (`p94rx/ry/rz`, and the matching velocity/dual-pol `x/y/z` directories) as one time-ordered frame window, giving 2–4× the frame rate in severe weather. Needs a multi-directory monitor in `darxen_fetch` and a toggle on tilt 0. Design soon after the product selector.
 * precipitation and derived radial products (GRLevel3's RAINFALL / DERIVED menus): DSP 138, DAA 170, DTA 172, DPR 176 (generic packet 28), DVL 134, EET 135, DHR 32, plus the 16-level OHP/THP/STP (78/79/80). Each needs a palette and legend, and accumulations need an "inches" unit setting. Add them as a third group under "More".
 * support for raster products
 * support for storm tracks
 * support for warning/watch polygons
 * support for displaying multiple products within a single viewport (side by side and quad layouts)
 * support for compositing multiple radar frames from nearby sites (including a nationwide collage view)
 * darxen.org website build and publish (cloudflare free static hosting)
 * darxen android app build
