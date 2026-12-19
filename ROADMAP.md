# Ready to implement

 * **HD radar: super-resolution reflectivity and velocity from AWS**

   **Goal.**
   - Bring back super-resolution base products: 0.25 km bins and 0.5° beams, against the standard 1 km and 1°.
   - tgftp stopped carrying them; its `00n0b`/`00n0g` folders hold about 5 sites, nothing newer than 2024–25. So they come from the public AWS bucket `unidata-nexrad-level3`, which Darxen already reads for archive replays.
   - An "HD" switch picks them per product family. It's on by default on desktop and the web, opt-in on the phone. The car has no HD control; it follows the phone's setting.
   - tgftp stays the default source and the fallback.

   **Why AWS** (checked 2026-12-18, KTBW):
   - **Live and fast:** NWS service change notice 21-96 (Feb 2022) put the super-res products on NOAAPort, and Unidata copies NOAAPort into the bucket. The 21:23:19 N0B landed at 21:23:58; tgftp's `p94r0` `sn.last` changed at 21:23:57.
   - **More scans:** one N0B per 0.5° scan, including the supplemental low-level scans, so a new one every 2.5–3 minutes.
   - **Public:** no account, `Access-Control-Allow-Origin: *`, and free to the reader under NOAA's open data program.
   - **Keys** are `<SITE3>_<PRODUCT>_<YYYY>_<MM>_<DD>_<HH>_<MI>_<SS>`, for example `TBW_N0B_2026_12_18_21_23_19`. `SITE3` is the ICAO id without its first letter: TBW, JUA, GUA, ABC.
   - **HD products on the bucket:**
     - reflectivity N0B, NAB, N1B, NBB, N2B and N3B, the same tilts 0/a/1/b/2/3 as dual-pol;
     - velocity N0G, NAG and N1G only.
     - Puerto Rico, Guam, Alaska and Hawaii have them; TDWRs (TPA_TZ0…) have none.
   - **Size:**
     - N0B is about 120 KB in clear air, against 19 KB for `p94r0`;
     - during Hurricane Ian, KTBW N0B files ran about 380 KB;
     - a one-hour HD loop in a big storm is roughly 9 MB. That's why the phone opts in.

   **Files.**
   - `crates/darxen_fetch/src/s3.rs` (new; the S3 listing code moves here from `archive.rs`);
   - `crates/darxen_fetch/src/remote/aws.rs` (new), `remote.rs`, `radar_cache.rs`, `catalog.rs`, `source.rs`;
   - `app/rust/src/api/products.rs`, `app/rust/src/api/web_live.rs`;
   - `app/lib/src/web_live_watch.dart`, `app/lib/src/app_prefs.dart`;
   - `app/lib/widgets/product_toolbar.dart`, plus the live controller that owns product switching;
   - `docs/store/privacy-policy.md`, `web/site/public/privacy.html`;
   - tests.

   **Technical design.**
   1. **S3 listing, shared.** Move `S3Page`, its XML parsing and `list_prefix` (with continuation tokens) from `archive.rs` into `s3.rs`, used by both the archive fetcher and the live remote. Add `start-after` support. No new crate: it's the existing `ureq` client and tag parsing.
   2. **`AwsLevel3Remote`** (`remote/aws.rs`, native only, `impl RadarRemote`). It serves a high-res source as a tgftp-style ring, the way `ArchiveRemote` does for events.
      - **Key prefix:** the source's alias (`00n0b` → `N0B`) and `SITE3` (shared with `archive.rs`, which already strips the first letter).
      - **`list(source, now)`:**
        - list `<SITE3>_<ALIAS>_<YYYY_MM_DD_HH>` for the current UTC hour, and the previous hour while the window needs more frames. Keep everything within the last 2 hours.
        - Steady polls pass `start-after=<newest key seen>`, so each poll costs one small request and returns only new keys.
        - Merge the new keys into the source's remembered keys.
      - **Each key becomes a `RingEntry`:**
        - `seq = (key_epoch_secs / 30) % RING_SIZE`. That's deterministic across polls and restarts, so cached frames keep their slot. Scans are more than 30 s apart, and the 2-hour span stays inside the ring's 251 × 30 s ≈ 2 h 5 min.
        - `mtime` is the object's `LastModified`; `size` is exact.
        - Set `last` to the newest entry, so `newest_slot` picks it by rule 1.
      - **`retrieve(source, seq)`:** GET `AWS_BASE/<key>` for the key that slot had in the last listing (like `ArchiveRemote::listed`). The objects are the same bytes the archive path already decodes, WMO header included. Check that with a live file in a test fixture.
      - **Errors** map to the existing `FetchError` kinds: HTTP failures to `Remote` (Unreachable); an empty listing for two hours to `NoFrames`.
      - **`transport()`:** a new `Transport::Aws`, shown as "AWS" in the frame-error details sheet.
      - `list_sites` isn't supported. The outage index stays on tgftp.
      - `release()` drops the connection, like the HTTPS remote.
   3. **Routing.** In `RadarCache::auto`, the live remote becomes a `RoutedRemote`: high-res sources (`ProductSpec::is_high_res()`, from the catalogue) go to `AwsLevel3Remote`, everything else to `NwsRemote::shared()`. Still one cache, keyed by `SourceId`, so HD and standard frames never mix. Replays are unchanged: `ArchiveRemote` already serves N0B and N0Q for each other.
   4. **Catalogue** (`catalog.rs`).
      - Add or mark the HD entries for:
        - WSR-88D reflectivity tilts 0/a/1/b/2/3 (`00n0b`, `00nab`, `00n1b`, `00nbb`, `00n2b`, `00n3b`, code 153);
        - velocity tilts 0/a/1 (`00n0g`, `00nag`, `00n1g`, code 154).
      - Use the catalogue's existing names for these directories. They're also the cache's folder names, so nothing collides with tgftp's `p94r*`.
      - `available_choices` keeps returning standard choices. A new `hd_variant(choice) -> Option<ProductChoice>` gives the HD twin: same family and tilt, `high_res: true`. It returns `None` for TDWR, velocity tilts 2/3, SRV, dual-pol and whole-volume products.
      - Update the module note that calls super-res stale.
      - The bridge's `products.rs` passes `hd` in `ProductChoiceInfo`'s tilts (a `TiltInfo.hdAvailable`), so Dart doesn't need its own table.
   5. **When HD is used** (Dart):
      - **`HdPolicy.forPlatform()`,** a typed config next to `UpdatePolicy`, with `available` and `defaultOn`:
        - desktop: available, on;
        - web: available, on;
        - phone: available, off;
        - car: available, with no control of its own. It reads the phone's `v1.hd` (shared preferences, which the car already reads for the chosen radar), so HD is set up from the phone app.
      - **Saved choice:** `v1.hd` in `AppPrefs` (on, off, or unset for the policy default). One switch for all families.
      - **Effective product** = the chosen family and tilt, plus HD when the switch is on and `hdAvailable` for that tilt. Otherwise the standard product, silently; the toolbar shows why.
      - A product or tilt change keeps the switch. Switching to a tilt without HD shows the standard product, and switching back returns to HD.
   6. **Toolbar and keys** (the HD chip and `H` key from the product toolbar spec, never built until now):
      - an "HD" toggle chip after the tilt menu, selected when on;
      - disabled, with a tooltip saying why, when the current product has no HD: "HD isn't available for Velocity 2.4°" or "…for TDWR sites";
      - `H` toggles it;
      - in the compact layout under 520 dp, an "HD" item in the product menu;
      - the car gets no HD control and its toolbar doesn't change. Falling back (step 7) shows only the short message there;
      - the overlay's product line already names the product: "Super Res Base Reflectivity" from `product_info`;
      - the chip's tooltip gives the cost: "Super-resolution: ¼ km detail, about 6× the data".
   7. **Falling back.**
      - If the HD watch fails as Unreachable on two polls in a row, or has `NoFrames` after its first listing, the controller switches to the standard product.
      - It keeps `v1.hd` on and shows "HD unavailable, showing standard" in the status line, the way the stale-tilt note shows.
      - It tries HD again on the next product or site switch, or after 15 minutes.
      - The warm-product cache treats HD and standard as two products. Toggling HD back within 5 minutes is instant.
   8. **Web** (`web_live.rs`, `web_live_watch.dart`).
      - HD sources fetch from the bucket directly. It sends CORS headers, which also satisfies app.darxen.org's `Cross-Origin-Embedder-Policy: require-corp`, so there's no proxy.
      - Expose the Rust S3 listing parser and the key→ring mapping through `WebLiveApi`:
        - `parseS3Listing(xml) -> List<RingSlotDto>` with keys;
        - the same `seq` rule as native.
      - `WebLiveWatch` builds bucket URLs for HD sources and tgftp-proxy URLs for the rest.
      - `_Failure.isRemote` covers both, so the fallback in step 7 works the same.
      - Override the base with `--dart-define=DARXEN_AWS_L3_BASE` for tests.
   9. **Privacy.** HD requests go to Amazon's servers (`unidata-nexrad-level3.s3.amazonaws.com`), which see the IP address and the site and product requested. That's the same kind of request tgftp gets: no location, no identifiers. Add it to `docs/store/privacy-policy.md` and `privacy.html` with a new "Last updated" date (`web/site/README.md`). Play's data safety answers don't change.

   **Risk to watch.** The NWS's public notice 26-63 proposes retiring NOAAPort as early as 31 August 2027. Unidata fills the bucket from NOAAPort, so its feed would need a new source. If the bucket stops updating, the fallback in step 7 keeps Darxen working. Add a Known issues line if it happens.

   **Tests.**
   - **Rust, `darxen_fetch`** (fixture XML from a real hour listing plus a `start-after` page):
     - keys become `RingEntry`s with deterministic seqs;
     - two listings across an hour boundary keep their seqs, and the newest is found;
     - a 2-hour span doesn't wrap onto itself;
     - `retrieve` fetches the key that slot had in the last listing;
     - `SITE3`: KTBW→TBW, TJUA→JUA, PGUA→GUA, PHKI→HKI;
     - `RoutedRemote` sends `00n0b` to AWS and `p94r0` to NWS;
     - `hd_variant` covers the tilts above and nothing else, with none for TDWR;
     - the archive fetcher still passes its tests on the shared `s3.rs`;
     - one `#[ignore]` live test lists and decodes the current KTBW N0B.
   - **CLI:** `darxen-render --live KTBW --product N0B` and `--product N0G` write PNGs. Compare with N0Q at the same time: the same echoes, finer.
   - **Dart:**
     - `HdPolicy` per platform;
     - `v1.hd` round trip;
     - the effective product for each case in step 5;
     - the fallback after two failures, the status line text, and the retry after 15 minutes (fake clock);
     - the toolbar chip's states and `H`;
     - the compact menu item;
     - no chip in the car, and the car follows `v1.hd` set on the phone.
   - **Web:** `WebLiveWatch` with a fake client serving S3 XML and frames for an HD source.

   **Verification.**
   - **Desktop (`flutter run -d linux`):** KTBW comes up in HD by default.
     - `H` flips between HD and standard at once (warm product).
     - Velocity 2.4° disables the chip, and TTPA disables it with its tooltip.
     - The error details sheet says "AWS".
   - **Fallback:** block `unidata-nexrad-level3.s3.amazonaws.com`, for example in `/etc/hosts`. Check it falls back to standard with the note, and returns to HD after unblocking and switching products.
   - **Phone:** HD is off until switched on, and stays on after a restart. Compare a loop's data use before and after in Android's per-app data usage.
   - **Web (`tools/build-web.sh`, then the local server):** HD loads in Chrome with cross-origin isolation on, with no console errors.
   - **Car:** in the DHU, no HD control appears. With HD off on the phone the car shows standard; after switching HD on in the phone app, the car shows HD.
   - **Replay:** Ian (2022) with HD on shows N0B frames.

# Planning

## Known issues

Misc:
 * loading darxen.org for the first time shows a confusing blank screen before the map loads
 * site names (and other map labels) can render under the product selector toolbar when they're near the top of the map view. Treat the toolbar (and the other overlay corners) as keep-out regions in label placement, or inset the label area.
 * 
 * a tapped mesocyclone can show nothing useful: seen at KEVX (2026-12-14 21:39Z), a sheet titled "Mesocyclone" whose one line is also just "Mesocyclone".
   - **Cause.** The 141 MD product labels a circulation with its ID only when its strength rank is at least 5: the RPG's display filter (ICD: "Minimum Display Filter Strength Rank", default 5). At 21:45Z, the 6 labelled circulations were exactly the ones ranked 5–7; the 5 ranked 4 had no label. `md_circulations` (`crates/darxen_core/src/storms.rs`) only takes an ID from the text right after a feature, and `md_rows` joins a circulation to its table row by that ID. So a weak circulation loses its rank and storm: it lands in the nearest cell if there's one, and otherwise becomes a "lone" mesocyclone that `mesoFact` (`app/lib/widgets/storm_details.dart`) can't describe. The table itself lists **every** circulation, with its `AZRAN` and `STM ID`.
   - **What the table offers.** The MD table names a storm (`STM ID`) for every circulation, ranked 4 and below included, and gives each one's `AZRAN`. Checked on two KEVX volumes (21:45Z and 21:51Z) by placing each row at its `AZRAN`: every drawn circulation had a row at its position. So the table is enough to link every circulation to its storm and its facts, with or without a label.
   - **Fix.**
     - **Link by position.** Match each unlabelled circulation to the table row at its position: the row's `AZRAN` against the feature's position, within a km or so. Then put it in the storm the row names, as labelled ones already are, so a storm with only weak circulations still says it has one.
     - **Show the row's facts:** strength rank (and `L` for a low core), low-level rotational velocity and ΔV, base and depth (kft), max rotational velocity and its height, TVS flag, motion and MSI.
     - **Show strength on the map.** Darxen draws every mesocyclone in `kStormMesoYellow` (`app/lib/widgets/storm_painter.dart`), only thicker for type 9, so a rank-4 circulation and a rank-9 one look alike. The strength rank is the algorithm's own measure of how strong a circulation is, and rank 5 is where the RPG starts labelling them. A colour step by rank (e.g. one colour below 5, another for 5 and up, a third for the strongest) would show which ones matter at a glance. Check the colours against the storm overlay's others (hail, TVS) and the reflectivity under them.
     - **Show elevated weak ones differently.** A rank < 5 circulation whose base is above the lowest elevation (no `<` on `BASE`, e.g. circulation 714 at 21:51Z: rank 4, base 9 kft) is the least likely to matter near the ground. A lighter symbol, e.g. a broken ring, would keep it from looking like the ones that do.
   - **If a circulation still has nothing to say,** don't make it tappable on its own. The circle sits right next to, or over, the storm cell's attributes and takes the tap instead.

## New features

TODO:
 * recent radar status messages, not just the newest: when a site's notices come in a cluster, show the earlier ones too. Seen at KTBW on 2026-12-14, when three messages came within 3 hours. The first said the radar was down and techs were working on it. The second said the cause was found and parts were ordered, with a wrong date. The third corrected that date: parts expected Dec 15 around 1400Z. The app showed only the correction. `DS.75ftm/SI.<site>/` keeps a ring of older messages: 157 at KTBW, back to 2019. Show the ones from the current cluster, e.g. messages within a day or so of the newest, newest first, below the status line or in its detail view. Their date headers come in mixed formats (`Message Date:  Dec 14 2026 13:53:05`, `MESSAGE DATE:  AUG 4 2020 12:33:00`).
 * archive viewing in the app: replaying past events is only a developer feature today (`--dart-define=DARXEN_ARCHIVE=…`, `darxen-archive fetch`). Give it a UI: an event browser (title, date, radars, a thumbnail from `docs/screenshots`), opening one replays it as live with the clock and speed controls, and a way back to live data. Bring back a label saying that what's shown is an archive, which was hidden on 2026-12-05 so store screenshots look like live data: it was the info box's last line, `Archive · Hurricane Ian landfall` (`archiveTag` in `app/lib/src/replay.dart`, removed with it). A browser could show it as a banner or chip instead. Events would need to be downloaded on demand (or a few bundled) rather than fetched by hand.
 * unbounded frame history: database-backed archive beyond the 60-frame cache and the server's 251-slot ring, so long loops are possible (e.g. render a multi-day hurricane passage). Thin out or skip trivial clear-air / empty scans. Probably needs a historical source (NCEI / AWS Level III archive) for backfill. GUI: scale the loop window and scrub back to earlier storms.
 * favourite radar sites: star sites in the radar chooser, with a Favourites section above Recent, and favourites shown with a star on their map pips
 * cursor readout (status bar): azimuth/range from the radar, value under the cursor (`RadarRaster::value_of`), beam height, lat/lon
 * settings screen with persisted preferences (overlay `AnnotationConfig`, map layers, default site/product), replacing the temporary dart-define and keyboard toggles
 * hide context-redundant labels (a settings toggle, maybe on by default in the live app): drop the date line under the scan time when that date is today in the shown time zone, and the frame position (`12/12` in `loopLabel`, `app/lib/widgets/radar_loop.dart`, and `compactLoopLabel` in `radar_info_overlay.dart`) when it adds nothing, e.g. stopped on the newest frame of an untrimmed loop. The app's clock and loop controls already say these things, so repeating them is clutter. Renders (`darxen-render` PNGs and GIFs, the in-app export) keep them: once a picture is saved or shared, no UI and no "now" is around it, so the date and frame position are part of what it records. Decide it in the app (it knows today's date), not in `darxen_core::annotation`, which stays clock-free.
 * in-app animation export: write the trimmed loop range to GIF from the GUI (save dialog, or the share sheet on mobile), reusing `darxen_render::animation` through the bridge
 * radar smoothing with marching squares (+ gui toggle)
 * (maybe) volume-only loop toggle: hide SAILS supplemental cuts for an evenly spaced loop (key, toolbar control, CLI `--no-sails`), with the frame count meaning visible frames. Decide after trying the SAILS labels.
 * precipitation and derived radial products: DSP 138, DAA 170, DTA 172, DPR 176 (generic packet 28), DVL 134, EET 135, DHR 32, plus the 16-level OHP/THP/STP (78/79/80). Each needs a palette and legend, and accumulations need an "inches" unit setting. Add them as a third group under "More".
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
 * warning notifications: alert the user when a warning (tornado first; severe and flash flood opt-in) is issued for, or updated to cover, their location or a saved place. Decide it on the device, so no location leaves the phone: the worker fetches the national active warnings (`/alerts/active?event=Tornado%20Warning,…`, filtered by event type to keep it small, with no `point=` or `area=`) and tests the location against the polygons with the warning layer's own point-in-polygon. Android needs a periodic background worker for this; the web can only notify while a tab is open (Notifications API), unless we add a push service. Respect battery: poll only when the user opted in, and back off when there's no convective weather nearby. Don't replace official alerting: say so in the settings text, since Wireless Emergency Alerts and NOAA Weather Radio already do this. Android Auto: check whether the Car App Library's notification rules allow a heads-up for a tornado warning at the car's location. Depends on warning polygons, the location service and the settings screen.
 * precise location: ask for `ACCESS_FINE_LOCATION` alongside `ACCESS_COARSE_LOCATION`, so Android 12+'s prompt offers "Precise" or "Approximate" and the user picks. Approximate fixes can be off by a few kilometres, which makes the location dot's error circle large, and matters more for warning notifications. Keep working with an approximate-only grant. Geolocator's `LocationAccuracy` follows the grant; on the web the browser decides. No policy or data-safety change, since location stays on the device either way, but the policy's permission list already says "precise or approximate".
 * support for displaying multiple products within a single viewport (side by side and quad layouts)
 * support for compositing multiple radar frames from nearby sites (including a nationwide collage view)
 * **Map beyond the US: Canada, Mexico and the Caribbean, plus lakes and water.** The base map is US-only today: Census states and counties, and NWS AWIPS cities, highways and rivers (`tools/prepare-map-assets.sh`). Past the border, echoes sit on a blank background, with no coastline, roads or place names. That's why the Play listing leaves out Canada and Mexico, even though Toronto, Montreal, Ottawa, Windsor, Vancouver, Tijuana, Mexicali, Juárez and the Rio Grande cities are all within range of a US radar.
   - **Layers:**
     - Canadian provinces and Mexican states;
     - country borders and coastlines;
     - outlines of the Caribbean islands: Hispaniola (Haiti and the Dominican Republic), the Bahamas, Turks and Caicos, Cuba, the Virgin Islands and the Lesser Antilles, around the San Juan radar and the Florida radars;
     - lakes: the Great Lakes, and large inland lakes such as Okeechobee, Pontchartrain and the Great Salt Lake. Today only their shores where they're state lines show up;
     - Canadian and Mexican cities and major roads.
   - **Source:** Natural Earth (public domain) at 1:10m for the borders, coastlines, lakes and populated places, and possibly its roads layer. Check its detail against the Census 500k files where they meet at the border, and clip the Natural Earth layers to outside the US so the two don't double up. Credit it in `THIRD-PARTY.md`.
   - **Water colour:** a slightly different colour for oceans and lakes. The map draws only lines today (`LineSegments`, `lines.wgsl`), so this needs filled polygons: triangulated in `darxen_mapprep` (e.g. with `earcutr`) and drawn under the radar. Either:
     - fill land on an ocean-coloured background (the app's background becomes the ocean colour, and land polygons are drawn over it); or
     - fill water polygons (oceans and lakes) on today's background.

     Filling land is less geometry offshore, but the US land needs to come from a polygon layer too. Keep the contrast low, so echoes stay the most visible thing, and match `darxen-render`'s `DEFAULT_BACKGROUND`.
   - **Search:** the radar chooser searches US cities and ZIP codes only; add the Canadian and Mexican cities.
   - **Then list in Play:** add Canada and Mexico (and the Bahamas) to the countries once this ships.
 * Android Auto: weather radar on the car display, safely and compliantly. Android Auto only lets third-party apps use approved categories and templates (the Car App Library), with a limited set of interactions and no custom drawing while the car is moving. So find out whether a radar map qualifies (e.g. under the weather or navigation/POI categories, or with a map template, or as a parked-only experience), and design within the driver-distraction rules: glanceable, auto-updating, no fiddly controls, nothing animated that demands attention. Depends on the Android build.
 * **Play Store release path.** Publish the phone app to production. Android Auto follows on testing tracks, then production once it passes the car review. This replaces the old "darxen android app build" line: the Android build exists and runs on phones and the DHU. Steps, in order:
   1. **Play Console setup.**
      - **Account type.** It's a personal account from 2012. The rule that needs 12 testers for 14 days in a closed test only applies to personal accounts created after 13 Nov 2023, so production access isn't gated. A closed test is still worth running.
      - **The app.** Create it as a new app, `org.darxen.darxen`. The package name is permanent once uploaded.
        - The 2012 app, `me.kevinwells.darxen` (last versionCode 11, version 0.4.2, signing key still held), isn't on the store any more: its listing returns 404.
        - Publishing the rewrite as an update to it would keep its history and reviews, but would also keep the personal package name forever and mean importing the 2012 key into Play App Signing (PEPK export).
        - Recommended (not yet confirmed): a new listing under the darxen.org name. Keep the old key safe; it's only needed if the old listing is ever touched again.
      - **Signing.** Enroll in Play App Signing, with the upload key from the release-build spec.
   2. **Release build.** Done (ROADMAPPED: "Android release build"): `phone` and `auto` flavours, versionCodes `N*10` / `N*10+1`, upload-key signing from `android/key.properties`. Left for release day: create the upload key and `key.properties` (app/README.md "Release builds").
      - **Target SDK.** It already targets API 36, which is required for new apps from 31 Aug 2026.
      - **16 KB pages.** The 64-bit native libs are 16 KB-aligned; the 32-bit `armeabi-v7a` `libdarxen_bridge.so` is 4 KB, which Play allows (its 16 KB rule is for 64-bit code).
   3. **Must-haves before testers.**
      - The About screen and license notices: done (ROADMAPPED: "About screen and open-source license notices"). Checked on the phone and the web.
      - Frame-load errors with copyable details: done (ROADMAPPED: "Frame-load errors: a short message, with details to copy"). Checked on the phone in airplane mode.
      - Back gesture and screen edges: done (ROADMAPPED: "Back gesture and screen edges (targetSdk 36)"). Checked on the phone (3-button and gesture navigation, both landscapes) and on the emulator (360×640 dp at the largest font; a tablet size, both orientations).
      - The "My location" button, so testers who said no to location can opt back in: done (ROADMAPPED: "\"My location\" map button: opt back in to location"). Checked on the emulator and on the phone with real location.
   4. **Policy forms.**
      - **Privacy policy URL** (required for every app): `https://darxen.org/privacy`. The "darxen.org: a static site with the privacy policy" spec in Ready to implement covers it. The draft text is `docs/store/privacy-policy.md`. Play's User Data policy wants the policy to name the entity shown as the developer on the store listing. Once the Play Console developer name is set (it can be "Darxen" rather than a personal name), add a line such as "Darxen is published on Google Play by <that name>."
      - **Data safety:** "no data collected or shared", because location isn't sent off the device, precise or not. Warning notifications keep this true: they're checked on the device.
        - Google Play's own crash and ANR reports (Android vitals) don't need declaring.
        - Adding a crash-reporting SDK (Crashlytics, Sentry and the like) would mean declaring "crash logs" and "diagnostics" as collected, and updating the policy.
        - Cloudflare Web Analytics on the websites doesn't affect the app's form.
      - **Content rating:** the IARC questionnaire (no objectionable content).
      - **Target audience:** 13+, not designed for children.
      - **Ads:** none.
      - **App access:** no login.
      - **Government source:** Play's misrepresentation policy wants apps showing government information to name the source and say they aren't affiliated with it, in the store description. Reuse the THIRD-PARTY.md wording: "Data from the National Weather Service (weather.gov). Darxen is not affiliated with or endorsed by NOAA or the NWS."
   5. **Store listing.** The text is in the repo, in `fastlane/metadata/android/en-US/`, so it's reviewed like code and can be uploaded with `fastlane supply` later.
      - **Drafts:** `title.txt`, `short_description.txt`, `full_description.txt`, and `changelogs/10.txt` (phone) and `11.txt` (auto) for the first versionCodes.
      - **Set in Play Console:** contact email, website (`https://darxen.org`) and the privacy URL; `fastlane supply` doesn't carry these.
      - **Screenshots:** they show archived storms without the archive tag, so the description says so ("Screenshots show real past storms…") to keep them from looking like live conditions.
      - **Text:** title (30 chars), short description (80), full description (4000).
      - **Category:** Weather.
      - **Countries:** chosen on 2026-12-10: the United States (with Alaska and Hawaii), Puerto Rico, the U.S. Virgin Islands, the British Virgin Islands, Guam, the Dominican Republic, Haiti, and Turks and Caicos. Play goes by the account's country, not the phone's location, so each territory has to be listed. The Northern Mariana Islands isn't offered in Play's list. Listing worldwide in 2012 brought "doesn't work in my country" reviews. Canada, Mexico and the Bahamas wait for the map item ("Map beyond the US").
      - **Contact:** email and website.
      - **Graphics:** the icon and feature graphic come from the "App icon and Play art" spec in Ready to implement (into `fastlane/metadata/android/en-US/images/`). Play wants a 512×512 icon, a 1024×500 feature graphic, 2–8 phone screenshots (≥1080 px on the short side, so the listing can be featured), and 7" and 10" tablet screenshots.
   6. **Tracks.**
      - **Internal testing.** Both flavours in one release: phone (versionCode 10) and auto (11). Testers get the auto build, since it has the higher versionCode. Internal testing is the quickest way to get Darxen into a real car (Known issues). Android Auto has no dedicated track: the auto bundle goes on the normal (mobile) internal testing track, and adding the Android Auto form factor (step 7) asks for an Android Auto bundle on a testing track. Don't add "Android Automotive OS": that's Android built into cars, needs `android.hardware.type.automotive`, and its dedicated-track choice is permanent.
      - **Closed testing.** The *phone* flavour, run for the 14 days if the account needs it.
      - **Open testing (the public beta).** The *phone* flavour only.
        - Open testing has a blocking car review, so the auto flavour can't go there until it passes. Internal testers keep getting auto (versionCode 11).
        - Anyone can join from the store listing ("Join the beta"), and new builds reach them before production.
        - It needs the full store listing, the policy forms and a Play review, the same as production.
        - Set a tester limit if wanted (at least 1,000), and turn on private feedback, which arrives through the Console.
        - Before opening it: the specs in Ready to implement (step 3).
        - Each release goes internal → open testing → production, promoting the same build each time.
      - **Production.** The *phone* flavour, starting with a staged rollout. Before switching, read the pre-launch report: Play's automatic crawl on real devices, with crashes, ANRs and accessibility findings.
   7. **Android Auto.**
      - **Opt in:** Play Console → Advanced settings → Form factors → Add form factor → Android Auto.
      - **Review rules by track:** the car quality review doesn't apply on internal testing, is non-blocking on closed testing, and blocks open testing and production.
      - **Weather category:** Android Authority reported in Dec 2024 that the weather category was a beta limited to testing tracks. Google's weather-app page no longer says so; check what the Console says when opting in.
      - **Production:** once the car app passes review and production is open to weather apps, ship the auto flavour to production and retire the phone flavour.
      - **Before submitting:** check against the car app quality guidelines (developer.android.com/docs/quality-guidelines/car-app-quality): driver distraction, and no `NAVIGATION_TEMPLATES` alongside `MAP_TEMPLATES`.
   8. **Later.** A CI release job: tag → both AABs → Gradle Play Publisher or `fastlane supply` to the internal track, with a Play service-account key stored as a GitHub secret.
 * **National mosaic (desktop first, maybe web).**
   - **Source:** NOAA's MRMS, which radar.weather.gov also draws from. Use `ReflectivityAtLowestAltitude` or `MergedBaseReflectivityQC`.
   - **Format:** GRIB2 (PNG-packed, template 5.41), 7000×3500 cells at 0.01° over 20–55°N, 130–60°W. About 1.4 MB gzipped, every 2 minutes. It includes Canadian radars.
   - **Coverage:** separate ALASKA, HAWAII, CARIB and GUAM grids.
   - **Where to get it:**
     - live from `mrms.ncep.noaa.gov/2D/…`, which sends no CORS header, so the web app goes through the proxy;
     - from AWS `noaa-mrms-pds`, which sends CORS `*` and has an archive back to October 2020.
   - **Older replays:** Iowa State's N0Q composite (0.005° PNG, 7.3 MB a frame, since 2010) covers archive replays before 2020, such as Moore 2013.
   - **Projection:** resample in Rust into the view's azimuthal equidistant grid, centred on the site or on the national map's centre. Use `RadarProjection::unproject` per cell, then the N0B 8-bit levels, then `radar.frag`'s grid mode. About 2 km cells nationally and 1 km near a site, so textures stay under 4096 px. Resample only when the centre or the zoom's cell size changes.
   - **Not for the phone:** 1.4 MB a frame is too much for a radar-picking preview on the phone, where the site's own data costs less. Decide per platform; desktop is the first fit.
   - **Regional alternative:** combine 4–8 nearby sites from Level III, which needs no new source. It goes with the multi-site compositing idea.
   - **Privacy policy:** name the new host when this ships.
 * **Desktop distribution, later.** After the first desktop release (0.1.1, Linux and Windows):
   - **macOS:** needs an Apple Developer account ($99/year). Velopack signs and notarizes the `.pkg` and the app (`--signAppIdentity`, `--notaryProfile`). Without notarization, Gatekeeper blocks the app. Build on GitHub's macOS runners; `render-art.py` already writes the macOS icons.
   - **Windows signing:** Azure Artifact Signing ($9.99/month, takes individuals in the US; check sign-up is open) removes the SmartScreen warning. `vpk pack --azureTrustedSignFile` signs the installer and the app.
   - **Microsoft Store:** free for individual developers. The Store signs and updates the app itself, so a Store build would turn off Darxen's own updater (`UpdatePolicy.none`).
   - **Linux packages:**
     - AUR, a `darxen-bin` package that repackages the AppImage's contents;
     - Flathub, which expects an open-source app to build from source, offline: vendored crates and a pinned Flutter SDK (see flatpak-flutter / flutpak).

     Both update through the distro's tools, so turn the updater off there too.
 * **Art assets, second pass (with the artist).** The first pass is the "App icon and Play art" spec in Ready to implement: the 2014 Darxen radar disc redrawn as adaptive layers, the 2014 mirrored-"NEXRAD" banner as the feature graphic, SVG masters in `art/`, and `tools/render-art.py` writing every platform's files (the map is in `art/README.md`). The artist edits or replaces the masters and re-runs the script; nothing else in the tree changes.

   What to ask the artist for:
   1. **The icon masters:** `art/icon/foreground.svg`, `monochrome.svg` and `small.svg`, keeping the 108-unit canvas and the 66-unit safe circle. Options range from a cleaner version of the 2014 disc (vector echoes instead of the 2014 raster, a smoother sweep) to a new mark. It must still read at 48 dp, Android Auto's launcher size, and as the 16 px `small.svg`.
   2. **Feature graphic:** `art/feature-graphic/feature-graphic.svg`, 1024×500. The 2014 banner's raster is upscaled about 3.4× and looks soft; a `darxen-render` crop of a real storm (Ian's eye, Mayfield's hook) can be rendered at any size. Keep the main content away from the edges, with no device frames.
   3. **Wordmark or logo:** "Darxen" in a chosen typeface, alone and beside the icon, as outlined SVG. Reused in the feature graphic, the README header, darxen.org and the social images. The mirrored "NEXRAD" is the 2014 one.
   4. **Notification icon:** a white-on-transparent 24 dp silhouette, because Android draws notification icons as a tinted mask. It's for warning notifications, so not needed yet. Usually the monochrome icon, simplified further.
   5. **Social preview images:** about 1200×630 (`og:image` for darxen.org) and 1280×640 (GitHub's social preview). Same recipe as the feature graphic.
   6. **Brand colour or palette:** `#101418` today, used for the web manifest, the adaptive icon background and the launch screen.

   Also left from the first pass: a Linux hicolor icon and `.desktop` file, with Linux packaging.

   **Not needed:**
   - Android Auto uses the launcher icon, and its action-strip buttons are built-in vector icons (`ic_car_*`).
   - Map and storm symbols are drawn in code.

   **Screenshots.**
   - Store phone and tablet screenshots come from the Android app, made by `tools/screenshots.py --views android` (ROADMAPPED: "Store screenshots from the Android app") into `docs/screenshots/play/`.
   - The desktop `-app.png` and `darxen-render` pictures stay for the README and darxen.org.
   - Car (DHU) screenshots aren't part of a Play listing for Android Auto; only Automotive OS asks for them. Take them by hand with the DHU's `screenshot` command, for the README and darxen.org.

   The unbounded frame history item can reuse the `ArchiveSource` for backfill.
 * darxen.org homepage: what Darxen is, screenshots, download links (Play Store, desktop builds), and the source link. Reuse the art assets.
 * time-scaled playback for composite views (multiple sites, or several products from one site): a `FrameTiming` implementation where each frame's duration is proportional to the real gap between scans, with long gaps (outages, cadence changes) condensed to a frame or two. Single-site, single-product views stay on `UniformTiming`. Do this alongside compositing.
 * more animation export formats behind the `AnimationEncoder` trait: APNG (full colour), WebP, MP4 (via ffmpeg, for multi-day loops)
 * city names and radar site pips in CLI (`darxen-render`) output, reusing the app's label placement (sites before cities) and the bundled font from the metadata overlay
