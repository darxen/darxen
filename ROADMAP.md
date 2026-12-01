
# Ready to implement

## Warning polygons

**Goal.** Draw active NWS storm-based warnings (tornado, severe thunderstorm, flash flood and the rest below) as outlined polygons over the radar, in the app and in `darxen-render`. Each frame of a loop shows the warnings that were in effect at that frame's scan time, so a looping storm shows its warning being issued, updated (polygons shrink as the storm moves on) and cancelled. Tapping a polygon shows the warning's headline and text.

**Data source (checked 2026-11-30).**
- **Primary: the NWS API**, `https://api.weather.gov/alerts`. It is official, returns GeoJSON, and sends `Access-Control-Allow-Origin: *`, so the web app can fetch it directly without the `/tgftp` proxy. Responses are cached for 5 s.
  - Live: `/alerts/active?status=actual&event=<list>`. Always pass the event filter. Unfiltered, the feed was 1.6 MB of mostly marine and zone-based advisories; filtered to the warning events below, it was a few hundred bytes on a quiet night.
  - History for the loop: `/alerts?start=<oldest frame>&end=<now>&event=<list>` returns every message in the window, including the `Cancel` and update messages. It is paginated (`pagination.next`, 500 per page), so follow `next` until it's absent. A query on 2026-11-29 returned the Panama City tornado warning's issue and cancel messages with polygons.
  - Each message carries `properties.parameters.VTEC` (for example `/O.CAN.KTAE.TO.W.0056.000000T0000Z-261130T0100Z/`), `eventMotionDescription`, `NWSheadline`, and the tags (`tornadoDetection`, `maxHailSize`, `maxWindGust`, `tornadoDamageThreat`, `thunderstormDamageThreat`, `flashFloodDamageThreat`). `geometry` is the warning polygon for storm-based warnings. It is `null` for zone- or county-based products (watches, most advisories), which this item leaves out.
  - The API asks clients for a `User-Agent` that identifies the application. Native clients send `Darxen/<version> (+https://github.com/darxen/darxen)`. Browsers don't let pages set one, so the web app sends nothing extra. Don't put any personal contact detail in it.
- **Fallback and archive: Iowa Environmental Mesonet (IEM)**, `https://mesonet.agron.iastate.edu/geojson/sbw.geojson?ts=<UTC time>`. It returns the storm-based warning polygons in effect at any time, with CORS, `phenomena`/`significance`/`status`/`eventid`/`wfo` and the hail/wind/tornado tags. It is an Iowa State University service, not NWS, so use it only when the NWS API fails, and for frames older than the API's history (the archive loops in the unbounded frame history item). Show the source in the attribution line when it is used.
- **Not used:**
  - `warnings.cod.edu` is an Apache directory of hourly concatenated raw warning text (`2026113000.TOR`, `.SVR`, `.SVS`, `.FFW`, ...). It only goes back about four days and has no CORS. Reading it would mean parsing the `LAT...LON` and VTEC lines out of free text, which the two GeoJSON feeds already do for us.
  - tgftp's `data/raw/wu/`-style directories hold only the latest product per office and per type, so simultaneous warnings from one office overwrite each other.

**Events in scope.**

| Event | VTEC | Outline colour |
| --- | --- | --- |
| Tornado Warning | TO.W | red `#FF2020` |
| Severe Thunderstorm Warning | SV.W | yellow `#FFD700` |
| Flash Flood Warning | FF.W | green `#20E050` |
| Extreme Wind Warning | EW.W | magenta `#FF40FF` |
| Snow Squall Warning | SQ.W | light blue `#60C0FF` |
| Special Marine Warning | MA.W | orange `#FF9020` |

- Flood Warning (FL.W), Flood Advisory (FA.Y) and Special Weather Statement often carry polygons too. Add them later behind a "minor warnings" toggle, with no outline colour assigned in this item.
- A tornado emergency, PDS (`is_pds` in IEM, or "PARTICULARLY DANGEROUS SITUATION" in the description) or a confirmed or observed tornado (`tornadoDetection` "OBSERVED") draws the outline at 3.5 px instead of 2.5 px, with a faint 20 % fill.
- These colours follow the usual radar-app convention. Tornado red sits close to the interstate red from the spec above, but warnings are drawn at twice the width with a dark casing, and always on top.

**Crate / file targets.**
- `crates/darxen_core/src/warnings.rs` (new; add `serde`/`serde_json` to `darxen_core`; both build for wasm32):
  - `Warning { key: WarningKey, phenomenon: Phenomenon, action: VtecAction, issued: DateTime<Utc>, expires: DateTime<Utc>, polygon: Vec<(f64, f64)>, office: String, headline: Option<String>, description: String, motion: Option<StormMotion>, tags: WarningTags }`;
  - `WarningKey { office, phenomenon, significance, etn, year }`, built from the VTEC string. It is the identity across update messages;
  - `Phenomenon` (TO, SV, FF, EW, SQ, MA, plus `Other(String)`), `VtecAction` (NEW, CON, EXT, EXA, EXB, COR, CAN, EXP, UPG);
  - `parse_nws_alerts(json: &str) -> Result<(Vec<Warning>, Option<String> /* next page */), WarningError>`. Skip features with `geometry: null` and events out of scope. A `MultiPolygon` becomes one warning per ring;
  - `parse_iem_sbw(json: &str) -> Result<Vec<Warning>, WarningError>`;
  - `WarningTimeline::from_messages(Vec<Warning>)` and `active_at(t) -> Vec<&Warning>`. For each key, take the newest message sent at or before `t`. A key is active if that message isn't CAN/EXP/UPG and `t < expires`. An update message replaces the polygon, so polygons shrink over the loop as the NWS trims them;
  - `Warning::project(&RadarProjection) -> Vec<(f32, f32)>`, reusing `overlay::projection`.
- `app/rust/src/api/warnings.rs` (new bridge module), following the `web_live.rs` "pure parts in Rust, fetching per platform" split:
  - `WarningSet` (opaque): `ingest_nws(json) -> Option<String>` (next page URL), `ingest_iem(json)`, `prune_before(epoch_secs)`;
  - `active_at(epoch_secs, site_lat, site_lon) -> Vec<WarningShape>`, where `WarningShape { key: String, phenomenon: String, color: u32, width_px: f32, fill_alpha: f32, ring_km: Vec<f32> /* x, y pairs */, headline, expires_epoch }`;
  - `hit_test(epoch_secs, site_lat, site_lon, x_km, y_km) -> Option<WarningDetail>`, where `WarningDetail` adds the description, VTEC string, motion and tags.
- `app/lib/src/warning_feed.dart` (new): fetches with `package:http` on every platform. It's already a dependency, and the API's CORS makes the web path identical:
  - on start, and when the loop window's oldest frame moves earlier, fetch history for `[oldest frame, now]`, following `next`;
  - then poll `/alerts/active` every 60 s while a radar is in view, paused when the app is in the background (the same lifecycle the live watch already uses);
  - on two consecutive NWS failures, switch to IEM for the newest frame time, then retry NWS on the next poll;
  - prune messages that expired before the oldest frame;
  - expose a `ValueListenable<int>` revision so the painter repaints when warnings change.
- `app/lib/widgets/warning_painter.dart` (new): a `CustomPainter` drawn above the map overlays and below the city and site labels. For the current frame's scan time it gets `active_at` and strokes each ring with a 1 px dark casing (`0x99101418`), like the interstates, then the outline, plus the optional fill. Draw order is by severity, with tornado on top.
- `app/lib/widgets/radar_viewport.dart`:
  - add the painter to the stack;
  - a "Warnings" map-layer toggle (keyboard `W`) alongside the existing layer toggles, on by default;
  - a tap or click inside a polygon (when it isn't also hitting a site pip) opens a sheet showing the headline, the event, the issuing office, "expires in N min", the motion and tags, and the full description as selectable text.
- `app/lib/widgets/radar_info_overlay.dart`: when the current frame has active warnings within the view, add a compact line such as "2 tornado · 3 severe" to the info box.
- `crates/darxen_render`:
  - `--warnings <file.json>` draws the warnings active at each frame's time from a saved NWS alerts or IEM GeoJSON file, so tests and loop exports can include them;
  - `--live-warnings` fetches the NWS history for the loop's window with `ureq`, which `darxen_fetch` already uses;
  - draw using the line pipeline with a casing, from the interstate spec.
- Fixtures in `crates/darxen_core/tests/fixtures/warnings/`:
  - `nws_tor_ktae_20261130.json`, the issue (NEW) and cancel (CAN) messages for TO.W.0056 from KTAE, saved from the history query above;
  - a two-page history response;
  - an IEM `sbw.geojson` snapshot;
  - a hand-made SV.W sequence of NEW → CON (smaller polygon) → EXP.

**Verification.**
- `darxen_core` unit tests:
  - parsing gives the VTEC key, the action, the times and the polygon, and skips `geometry: null` features;
  - `active_at` across the NEW/CON/EXP sequence returns the NEW polygon, then the CON polygon, then nothing after expiry or cancel;
  - two warnings with different ETNs are both active;
  - a CAN at `t` hides the warning at `t`;
  - pagination returns the `next` URL;
  - IEM and NWS fixtures for the same event give the same key and polygon;
  - the projected ring for the Panama City polygon around KEVX lies at the expected bearing and range (within 1 km).
- Dart tests with a fake `http.Client`:
  - the feed follows pagination;
  - it falls back to IEM after two failures and returns to NWS afterwards;
  - it pauses polling in the background;
  - it prunes old messages;
  - the painter draws the active rings for the frame time;
  - a tap inside a ring opens the details sheet, and a tap outside doesn't;
  - the `W` toggle hides the layer.
- `darxen_render`: render the TO.W fixture over a blank frame at its issue time, and check that a pixel on the polygon edge is the tornado red. At a time after the cancel, the same pixel shows no warning.
- Manual: during active weather, compare the app's polygons with the NWS website's warning map, and check that loop frames show polygons appearing, shrinking and disappearing at the right scans.
- On the web build, confirm in the browser's network panel that the requests go straight to `api.weather.gov` and succeed.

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
 * watch boxes (tornado and severe thunderstorm watches) and other zone/county-based alerts: the NWS API gives these with `geometry: null` and a list of `affectedZones`/`geocode.SAME` county codes, so they need county shapes keyed by FIPS. Today `counties.shp` is written without its `.dbf`, so keep the GEOID in the map prep. Draw the watch counties with a fill (red for tornado, blue for severe), below the warning polygons. Builds on the warning polygons spec.
 * warning notifications: alert the user when a warning (tornado first; severe and flash flood opt-in) is issued for, or updated to cover, their location or a saved place. Android needs a foreground or background worker that polls the NWS alerts API by point (`/alerts/active?point=lat,lon`) with the warning feed's parsing; the web can only notify while a tab is open (Notifications API), unless we add a push service. Respect battery: poll only when the user opted in, and back off when there's no convective weather nearby. Don't replace official alerting: say so in the settings text, since Wireless Emergency Alerts and NOAA Weather Radio already do this. Android Auto: check whether the Car App Library's notification rules allow a heads-up for a tornado warning at the car's location. Depends on warning polygons, the location service and the settings screen.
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
