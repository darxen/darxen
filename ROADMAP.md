
# Ready to implement

## Interstates in red, with a dark casing

**Goal.** Roads and county lines are both thin grey lines today (`0x80A8A8A8` solid vs `0x99B3B3B3` dashed), so they read as one mesh. Draw the highway layer in red with a thin dark outline ("casing") so it reads apart from counties and stays visible over any radar palette.

**Background.**
- `highways.shp` comes from NOAA `hways`. All 3,070 of its segments have `CLASS` "Urban Interstate" or "Rural Interstate", so the layer is interstates only. It needs one style and no road classes.
- Orange sits on 40–45 dBZ (`#FD9500`, `#E5BC00`), the commonest storm colours. Red only collides with 50–60 dBZ (`#FD0000`, `#D40000`, `#BC0000`), with strong outbound velocity, and with the top of the spectrum width ramp. A red line drawn there needs the dark casing to stay visible. The cities and site labels already use the same dark outline colour.
- GRLevel3 draws interstates in dark red too, so users coming from it will expect red roads.

**Crate / file targets.**
- `app/lib/widgets/radar_viewport.dart`, `standardMapOverlays`:
  - highways: `color: Color(0xE6D02828)`, `strokeWidth: 1.25`, `casing: Color(0x99101418)`, `casingWidth: 1.0`, with `minPxPerKm` unchanged;
  - move highways above counties. The order becomes rivers → counties → highways → states, so an interstate that runs along a county line isn't hidden under the dashes.
- `app/lib/widgets/overlay_painter.dart`:
  - `OverlayStyle` gains `final Color? casing` and `final double casingWidth` (default 0). Include both in `==` and `hashCode`.
  - In `paint`, when `casing != null`, first stroke the same segments with the casing colour at width `strokeWidth + 2 * casingWidth`, using the same cap rule, then stroke the line itself. Reuse one `segmentsFor` result for both passes.
- `crates/darxen_render/src/map.rs`:
  - `LineStyle` gains `casing: Option<([u8; 4], f32)>` (colour and width per side), `None` for the other layers.
  - Update `STANDARD_LAYERS` to the same colours, widths and order as the Dart stack. The doc comment already says the two must match.
- `crates/darxen_render/src/gpu.rs`: for a style with a casing, draw the layer's vertex buffer twice. The first pass is a casing bind group (`line_style` with the casing colour and `half_width_px = width_px / 2 + casing_width`); the second is the normal style. Dashed layers don't use a casing, so the dash cache is unaffected.
- `crates/darxen_render/tests/*`, `crates/darxen_core/tests/overlay_test.rs`: update any `LineStyle { .. }` literals for the new field.

**Verification.**
- `app/test/map_layers_test.dart`:
  - the standard stack's order is rivers, counties, highways, states;
  - the highway style has a casing and the county style doesn't;
  - existing visibility tests still pass, e.g. `drawnAt(0.45)` still draws highways.
- A Dart widget/painter test that records the canvas calls: a cased layer issues two `drawRawPoints` calls (casing first and wider), and an uncased layer issues one.
- `darxen_render` test: render one horizontal cased line across a solid `#D40000` quad (or a raster filled with a 55 dBZ level). The pixel at the line's centre is the road red, and the pixels just above and below are darker than both the road and the background.
- Visual check with `darxen-render --live KTBW --overlays-dir app/assets/shapefiles` for N0Q, N0U and NET (or a stored sample with a 50+ dBZ core over I-4/I-75), and in the app at a county-level zoom. Interstates read as red lines apart from the grey county dashes, and stay traceable through red cores and outbound velocity.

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
