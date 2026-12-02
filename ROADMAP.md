
# Ready to implement

## Storm cells, tracks and detections

**Goal.** Draw the RPG's storm-cell products as symbol overlays above any radar product:

- storm cells with past tracks and 15-minute forecast positions (58 STI);
- hail probability markers (59 HI);
- mesocyclones (141 MD);
- tornado vortex signatures (61 TVS).

Each frame of a loop shows the detections from its own volume. Clicking or tapping a cell opens its attributes, joined across the four products by storm ID.

**What the samples show (KTBW, volume 2026-11-30 19:12:57, all four products from the same volume).**

- **58 STI**, `DS.58sti`, one layer, 52 packets. Per cell:
  - packet 2 (special symbol `"` = current position);
  - packet 15 (storm ID, e.g. `C0`, at the same I/J);
  - packet 23 (past track): packet 2 symbols `!` at each past position, plus a packet 6 linked vector from the current position back through them;
  - packet 24 (forecast track): packet 2 symbols `#` at 15/30/45/60 min, plus a packet 6 vector.
  - New cells have no 23/24.
  - The TAB has 3 pages of the "STORM POSITION/FORECAST" table: current az/ran, movement deg/kts, the forecasts and the error. The GAB has 3 pages of the "STORM ID / AZ/RAN / FCST MVT / ERR/MEAN / DBZM HGT" table.
- **59 HI**, `DS.p59hi`: one packet 19 per cell with `I, J, POH, POSH, max hail size (whole inches)`. There's **no storm ID**: its I/J are exactly the STI packet 15 positions (e.g. (−104, −256) and C0), so join them by position. A value of −999 means beyond the algorithm's range; the TAB says "UNKNOWN". The TAB table has the hail size to 0.01 in, and the GAB has the 0/−20 °C altitudes.
- **141 MD**, `DS.141md`:
  - packet 20 point features (type 9: rank ≥ 5 with a low base; 10: rank ≥ 5 elevated; 11: rank < 5; plus types 1/3, the legacy mesocyclone), with attribute = radius in km/4;
  - a packet 8 text label with the circulation ID (`820`) next to it;
  - packet 23/24 tracks using symbols `$` (past) and `%` (forecast).
  - The TAB table rows are keyed by circulation ID: strength rank, storm ID (`B2`), low-level rotational velocity and delta-V, base, depth, max RV, TVS Y/N, motion and MSI.
- **61 TVS**, `DS.61tvs`: packets 12 (TVS) and 26 (elevated TVS) with I/J when detected. The sample had none: no symbology block at all, and its GAB read "NO TVS/ETVS". So "no symbology block" has to mean "no detections", not an error.
- **Coordinates**: I/J are km/4, with **I east and J north** (positive J = north, checked: C0 at (−103.5, −256) km gives 202°/276 km = 149 nm, matching its TAB row "202/149"). This is the opposite of the raster products' row direction, so an orientation test is required.
- **TAB pages**: lines of `(length, ASCII)` ending in −1, after a copy of the message header and PDB.
- **GAB pages**: packet 8 text and packet 10 vectors laid out as a small table.

**Crate / file targets.**

- `crates/darxen_core/src/radar/symbology.rs`: decode graphic packets instead of skipping them.
  - Add `Symbology::graphics: Vec<GraphicPacket>`. Keep `skipped_packets` for anything still unknown.
  - `GraphicPacket` variants (positions as `(f32, f32)` km, east and north):
    - `SpecialSymbol { at, symbol: char }` (2);
    - `Text { at, color: Option<u16>, text }` (1, 8);
    - `LinkedVector { color: Option<u16>, points }` (6, 9);
    - `UnlinkedVector { color, segments }` (7, 10);
    - `StormId { at, id: [u8; 2] }` (15);
    - `Hail { at, poh: Option<u8>, posh: Option<u8>, max_size_in: Option<u8> }` (19, with −999 mapped to `None`);
    - `PointFeature { at, kind: u16, attribute: i16 }` (20);
    - `Tvs { at, elevated: bool }` (12, 26);
    - `StiCircle { at, radius_px }` (25);
    - `Track { forecast: bool, packets: Vec<GraphicPacket> }` (23, 24, with nested decoding).
  - Packet 19 and 20 may repeat several entries in one packet; read the length.
- `crates/darxen_core/src/radar/alphanumeric.rs` (new):
  - `TabularBlock { pages: Vec<Vec<String>> }`, from the tabular block offset (message HW 59–60, after the symbology offset at HW 55–56);
  - `GraphicBlock { pages: Vec<Vec<GraphicPacket>> }` (graphic block offset at HW 57–58);
  - `Level3Product` gains `tabular: Option<TabularBlock>` and `graphic: Option<GraphicBlock>`.
  - Both are bounds-checked: a truncated or odd block returns `ParseError`, not a panic.
- `crates/darxen_core/src/storms.rs` (new): the joined, product-independent model.
  - `StormCell { id: [u8; 2], at: (f32, f32), past: Vec<(f32, f32)>, forecast: Vec<(f32, f32)> /* 15-min steps */, movement: Option<(deg, kts)>, hail: Option<HailInfo>, mesos: Vec<MesoInfo>, tvs: bool }`;
  - `MesoInfo { circ_id: u16, at, radius_km, rank: Option<u8>, kind, past, forecast }`;
  - `StormScene { volume: DateTime<Utc>, cells: Vec<StormCell>, orphan_mesos: Vec<MesoInfo>, tvs: Vec<TvsInfo> }`.
  - `StormScene::from_products(sti, hi, md, tvs)` accepts any subset:
    - hail is joined to cells by position (within 0.5 km);
    - mesos are joined by the MDA TAB's `STM ID` column (fixed-width rows keyed by circulation ID; when it can't be read, fall back to the nearest cell within 10 km);
    - TVSs are joined to the nearest cell within 10 km.
  - `rows_for(id)` returns, for each product's TAB, the lines whose first token is that storm ID (STI and HI) or whose `STM ID` column is (MD). The details sheet shows these verbatim with the table's header lines, so we don't have to parse every column.
- `crates/darxen_fetch/src/catalog.rs`: `ProductSpec` accepts `58sti`, `p59hi`, `141md` and `61tvs`, all ring directories with `sn.last` like radar products. They are overlays, not product choices, so they aren't in `available_choices`. TDWR sites don't publish them, so hide the layer toggles there.
- Bridge (`app/rust/src/api/storms.rs`, new):
  - `StormSceneDto` with flat lists ready to draw:
    - `cells { id, x_km, y_km, past: Vec<f32>, forecast: Vec<f32>, severity: "none" | "hail" | "severe_hail" | "meso" | "tvs" }`;
    - `mesos { x_km, y_km, radius_km, rank, strong: bool }`;
    - `tvs { x_km, y_km, elevated }`.
  - `storm_details(id) -> StormDetailsDto` returns the structured fields plus the verbatim TAB rows.
  - The native side parses files from the cache; the web side has a pure `parse_storm_scene(sti, hi, md, tvs bytes)`, like `web_live.rs`.
- Fetching: watch the four rings for the selected site with the same live-watch machinery as the radar loop (native `RadarMonitor` and the web watcher), keeping the same window length. Match an overlay to a frame by volume start time (the PDB's volume scan date and time). A SAILS cut belongs to the same volume, so it shows that volume's scene. If nothing matches, use the newest scene up to 10 minutes older than the frame; otherwise show nothing for that frame.
- `app/lib/widgets/storm_painter.dart` (new): drawn above the warning polygons and map lines, below the labels. All symbols have a dark casing like the interstates.
  - **Cells**:
    - a small white circle at the current position, with the ID label at zoom ≥ 1 px/km;
    - past positions as small dots joined by a thin grey line;
    - the forecast as a white line with ticks at each 15-minute point, ending in an arrowhead.
  - **Hail**: a filled triangle above the cell; green when POH ≥ 30 %, yellow when POSH ≥ 30 %, red when POSH ≥ 70 % or the max size is ≥ 2 in.
  - **Mesocyclone**: a yellow circle at its radius (minimum 6 px), thicker for rank ≥ 5 and low-based (type 9). Draw its tracks like the cell's, dimmer.
  - **TVS**: a red inverted triangle; hollow for an elevated TVS.
- `radar_viewport.dart`:
  - layer toggles under a "Storm cells" group in the map-layer controls: Tracks, Hail, Mesocyclones and TVS. All are on by default except Hail markers below 30 % POH.
  - a `K` key toggles the whole group (`S`, `T`, `L`, `G`, `I`, `O`, `X` are taken, and `W` is planned for warnings).
  - A tap or click within 12 px of a cell or meso opens the storm details sheet:
    - the ID, az/range from the radar in nmi;
    - movement;
    - "arrives near <city> in N min", using the forecast track and the cities layer, limited to within 60 min;
    - POH, POSH and max hail;
    - meso rank and depth; TVS;
    - the verbatim TAB rows in monospace, selectable.

**Verification.**

- Fixtures in `crates/darxen_core/tests/fixtures/storms/`: the KTBW 19:12:57 set (`58sti`, `p59hi`, `141md`, `61tvs`, from the 2026-11-30 tgftp pull), plus a TVS product with detections when one turns up (keep looking; until then, a hand-made packet 12 in a unit test).
- `darxen_core` tests:
  - STI: 15 cells; C0's past track has 2 points and its forecast 4; L1 is new and has neither.
  - **Orientation**: every cell's computed az/ran matches its STI TAB row within 1° / 1 nm.
  - HI: 15 packets; C0 and P9 have `None` probabilities (−999).
  - MD: 3 circulations; 820 is type 9 with radius 4 km and storm B2; 556 has a forecast track.
  - TVS: the sample has no symbology block, which gives an empty list.
  - Join: C0 has hail `None`, B2 has meso 820, W5 has mesos 556 and 822.
  - `rows_for("W5")` returns W5's STI, HI and MD rows.
  - Packet fuzz: truncated packets return errors and never panic.
- Dart tests:
  - the painter draws one cell marker per cell and a forecast line only for cells with a forecast;
  - a tap on C0 opens the sheet with its STI row;
  - the `K` key and the per-layer toggles hide and show the layers;
  - loop frames from two volumes show their own scenes;
  - a TDWR site hides the toggles.
- `darxen-render --storms`: draws the scene for each frame's volume.
- Visual check: KTBW with N0Q, comparing the cell positions and tracks with the reflectivity cores. Forecast lines should point along the cores' motion.


# Planning

## Known issues

Misc:
 * loading darxen.org for the first time shows a confusing blank screen before the map loads
 * frame load errors aren't copy/pastable, and the UX is rough. Show a short human-readable message (e.g. "Couldn't reach the radar server, showing cached data") with the technical details (error chain, URI, site/product, transport) behind a "Details" expander, as selectable text with a copy button.
 * site names (and other map labels) can render under the product selector toolbar when they're near the top of the map view. Treat the toolbar (and the other overlay corners) as keep-out regions in label placement, or inset the label area.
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
 * melting layer overlay (166 ML, `166m0`…`166mb`, sub-0.5° `166mx`–`z` at four sites): contour packets `0x0802` (colour) and `0x0E03` (linked contour vectors), four contours per tilt (the melting layer's bottom and top, at the beam centre and edges). Draw them as rings over the matching tilt of any product: they show where the beam crosses the bright band, which explains odd CC/ZDR/HCA rings.
 * VAD wind profile (48 VWP, `48vwp`): packets 10 (axes), 8 (labels) and 4 (wind barbs) form a time-height chart of wind barbs, not a map. Show it as a side panel or popup per site, drawn from decoded barbs (height, direction, speed, RMS) rather than the packet's own layout.
 * the remaining products on tgftp, for completeness; low priority:
   - 113 CFC clutter filter control (`113f*`, 16-level radial, a technical product);
   - 81 DPA digital precipitation array (packet 17, a 131×131 HRAP grid; would need a third shader geometry);
   - 82 SPD supplemental precipitation data, 62 SS storm structure and 74 RCM radar coded message (stand-alone tabular/alphanumeric, which our block parser doesn't read yet);
   - 152 RSL Archive III status (generic packet 28).
   - Skip: `00hml` (hydrologic XML, not radar), `00nnn`, `00rr2` (no radar sites), `00nll` (product 65, stale since 2023) and super-res `00n*b/g` (stale, already left out).
 * watch boxes (tornado and severe thunderstorm watches) and other zone/county-based alerts: the NWS API gives these with `geometry: null` and a list of `affectedZones`/`geocode.SAME` county codes, so they need county shapes keyed by FIPS. Today `counties.shp` is written without its `.dbf`, so keep the GEOID in the map prep. Draw the watch counties with a fill (red for tornado, blue for severe), below the warning polygons. Builds on the warning polygons spec.
 * warning notifications: alert the user when a warning (tornado first; severe and flash flood opt-in) is issued for, or updated to cover, their location or a saved place. Android needs a foreground or background worker that polls the NWS alerts API by point (`/alerts/active?point=lat,lon`) with the warning feed's parsing; the web can only notify while a tab is open (Notifications API), unless we add a push service. Respect battery: poll only when the user opted in, and back off when there's no convective weather nearby. Don't replace official alerting: say so in the settings text, since Wireless Emergency Alerts and NOAA Weather Radio already do this. Android Auto: check whether the Car App Library's notification rules allow a heads-up for a tornado warning at the car's location. Depends on warning polygons, the location service and the settings screen.
 * support for displaying multiple products within a single viewport (side by side and quad layouts)
 * support for compositing multiple radar frames from nearby sites (including a nationwide collage view)
 * darxen android app build
 * Android Auto: weather radar on the car display, safely and compliantly. Android Auto only lets third-party apps use approved categories and templates (the Car App Library), with a limited set of interactions and no custom drawing while the car is moving. So find out whether a radar map qualifies (e.g. under the weather or navigation/POI categories, or with a map template, or as a parked-only experience), and design within the driver-distraction rules: glanceable, auto-updating, no fiddly controls, nothing animated that demands attention. Depends on the Android build.
 * publish the Android app on the Play Store, starting with an internal testing track, which is also what gets Android Auto to list Darxen in a real car (see Known issues). Needs a Play developer account, an upload/release signing key kept out of the repo, a release build (`flutter build appbundle`), the store listing (art assets below) and the data-safety and content-rating forms. Add two build flavours: a base phone app without the Car App Library service, permissions and `automotive_app_desc` metadata, and one with Android Auto, so the base app can go through review on its own first and the car app (which has its own driver-distraction review) can follow on its own track. Document building, signing and uploading each flavour in `app/README.md`.
 * art assets: app icons (Android adaptive, iOS, desktop), Play Store feature graphic and screenshots. Render real storms in-app for these, using the archive events from `shots.toml` presets for `darxen-render`, archive replay for in-app phone and car screenshots. The unbounded frame history item can reuse its `ArchiveSource` for backfill.
 * darxen.org homepage: what Darxen is, screenshots, download links (Play Store, desktop builds), and the source link. Reuse the art assets.
 * open-source license notices in shipped builds (see `THIRD-PARTY.md`):
   - an About / Licenses screen in the app (`showLicensePage`), with the Noto Sans Mono OFL and the public-domain data credits added through `LicenseRegistry.addLicense`, and the Rust crate licenses generated by `cargo-about`;
   - `darxen-render --licenses`, since the binary embeds the font;
   - a `cargo-deny` license check in CI.
 * time-scaled playback for composite views (multiple sites, or several products from one site): a `FrameTiming` implementation where each frame's duration is proportional to the real gap between scans, with long gaps (outages, cadence changes) condensed to a frame or two. Single-site, single-product views stay on `UniformTiming`. Do this alongside compositing.
 * more animation export formats behind the `AnimationEncoder` trait: APNG (full colour), WebP, MP4 (via ffmpeg, for multi-day loops)
 * city names and radar site pips in CLI (`darxen-render`) output, reusing the app's label placement (sites before cities) and the bundled font from the metadata overlay
