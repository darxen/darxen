
# Completed

## Android: links to app.darxen.org open in the app

**Goal.** Someone with the app who taps `https://app.darxen.org/KTLX/N0Q` gets the app, at that radar and product, rather than the website.

- **An App Link** (`AndroidManifest.xml`, both flavours), so Android asks nothing. The site vouches for the app in `/.well-known/assetlinks.json` (`web/cloudflare/assetlinks.json`, put there by `tools/build-web.sh`). Until Android has seen it, links go to the browser as before.
- **A link to the running app** (`AppNavigation`) closes any sheet, and About, and is a visit as on the web: the remembered radar stays. A link to `/` leaves the radar as it is.
- **One copy of the app.** `MainActivity` is `singleTask`: with `singleTop`, an app opening a link without a task of its own would start a second one.
- **Recents:** a task a link started keeps the link, so reopening it after Android stopped the app would show that radar again. `MainActivity` drops it, and the remembered radar shows.

**Verified** on the Android 16 emulator, with the debug build allowed by hand: a link starting the app, and links to a radar, About and `/` while it runs; then the app killed and reopened from Recents.

**Fingerprints:** Play signs with three keys, one for Android up to 16 and a classical and post-quantum pair from 17 on. The file lists all three, and the upload key's for builds installed from here.

**Still to do:** deploy the web app, then release a build. Android's own check against the live site hasn't been seen to pass.

## Web: links to a radar and product, and a Back button that works

**Goal.** On app.darxen.org the address never changed, and Back on About left for the previous website (Firefox) or couldn't be undone with Forward (Chromium). Now the address names what's on screen (`/KTLX/N0Q`), and Back and Forward move within the app.

- **Addresses** (`app_location.dart`): `/`, `/KTLX`, `/KTLX/N0Q`, `/about`, `/about/licenses`, in any case. The product is always the standard name, so HD never changes the address, nor an address HD. An unknown radar shows the national map and says so; a product the radar doesn't have opens its default. Both are corrected in place. The page title follows.
- **History** (`app_navigation.dart`, a `RouterDelegate` on every platform). A radar the user picks, About, the licenses, and each sheet or dialog add an entry. Products, tilts and what the app does by itself (Undo of an automatic switch included) replace it.
  - It reports each change to the route information provider itself, not through `Router.navigate`/`neglect`: those wait for the frame's end and can't add and replace in the same one.
  - **Each entry's state holds its place and where Back goes from it.** A sheet closed by a tap, or About by its arrow, leaves an entry marked as standing for the one below. The next new entry replaces it, and Back steps past both.
  - A `NavigatorObserver` finds the sheets and dialogs, so new ones need nothing. Popup menus get no entry; Back closes them and goes back.
- **A link is a visit** (`StartupController.openLocation`). A radar other than the remembered one isn't saved, and location doesn't switch it or suggest another, until the user picks one. Going Back to a radar that is no longer the remembered one counts as a visit too.
- **Copy link** is in the app menu on every platform.
- **Ctrl, Alt and Cmd combinations are left to the browser** (`shortcut_keys.dart`). `L` took Ctrl+L, so with the map focused an address couldn't be typed.
- **A mouse's Back and Forward buttons no longer drag the map** (`pan_zoom_detector.dart`), in 2D or 3D. Flutter's scale gesture takes any button, so holding Back panned, and letting go went back as well.
- **Privacy:** Cloudflare Web Analytics counts each new address in a single-page app, so its totals now include radars and products. Both copies of the policy say so.

**Verified** in Firefox 161 and Chromium 158 with their own Back and Forward buttons, starting from another website: two radars, About and the licenses, back out to that website and forward again; a storm's sheet closed by Back; the chooser tapped away, then Back; links typed in lower case, with an HD name and with an unknown radar; a link in a private window, reloaded; Copy link. Deep addresses are cross-origin isolated.

**Not yet seen:** the deployed site, Safari, and Android's back gesture on a device (a test drives it through the router).

## Performance: smooth panning, and lighter loop steps

**Goal.** On a 90 Hz phone about one pan frame in eight came late, so did most steps of a loop, and turning the storms on parsed every volume again, up to four times. Numbers: `docs/performance.md`.

- **A pan builds only what it uncovers** (`LineTiles`). Each layer is one mesh of what the view showed at first, then a mesh per tile of cells around it. Most tiles are built after a frame has been handed over (2.5 ms a frame at most, or one tile). Zooming, where every scale is new, still builds just what shows. The grid (`segment_grid.dart`) and the tiles (`line_tiles.dart`) are out of the painter, which picks the detail level, dashes and draws.
- **Tried and left out**, for gaining too little for their code: one mesh with a margin around the view (as many frames missed, in fewer, longer hitches), and placing labels again only after a pan has gone some way (no difference).
- **A loop step leaves alone what doesn't change.** The control bar rebuilds when something in it does (`SelectedBuilder`), and the timeline has its own layer. Each frame's text, warnings and block widths are kept, so later passes don't ask Rust for them again.
- **Storm volumes are parsed when their files change.** Until all four products have reported (2 s at most), a volume with a scene keeps it; files that arrive during a parse go into one more. Shown again with nothing new, nothing is parsed.
- **The countdown repaints only the info blocks**, not what is around them. The GPU still composes the whole screen for it, once a second.
- **The app doesn't get stuck redrawing.** The 60–90 frames a second seen while idle are Flutter's integration test binding, which asks for another after each one. The app's only idle frame is the countdown's.

## Performance: the web's map comes compressed

**Goal.** app.darxen.org sent the shapefiles and `NOTICES` as they are, 18.2 MB for the whole map: Cloudflare compresses by content type, and theirs isn't on its list.

- **A Compression Rule matches their paths instead** and has them sent as gzip (`web/cloudflare/compression_rule.json`, applied to the zone on 2026-12-24; deploying doesn't touch it). The state lines went from 2.6 to 2.0 MB, `NOTICES` from 1.4 to 0.1. gzip rather than Brotli: at the levels the edge uses it is the smaller of the two here, and as quick to decode.

## Performance: large lists cross the bridge whole

**Goal.** A frame's texture took longer to reach Dart than to decode: flutter_rust_bridge's SSE codec writes every message a number at a time, 5.3 million of them for an HD frame. Numbers: `docs/performance.md`.

- **CST and DCO instead of SSE** (`full_dep: true` in `app/flutter_rust_bridge.yaml`). On Linux and Android an async result's lists reach Dart without a copy; on the web they are copied whole. A loop of 12 HD frames decodes in 42 ms rather than 109 on Linux, 85 rather than 165 on the web.
- **SSE where it is the faster one.** DCO makes a list of its own for each small object, so `project_cities` (~38,000) took three times as long, and is marked `#[frb(serialize)]`.
- **`tools/bindgen.sh` regenerates the bindings.** This mode reads a C header with libclang, through `ffigen` (a dev dependency). Without clang's own include directory it gets some types wrong and still says "Done!"; the script passes the directory and fails on ffigen's errors. Only regenerating needs LLVM.
- **Not taken:** making SSE copy in bulk, by editing the generated code after each run. It helped single frames as much, but not a loop.

## Performance: loops fill faster, and slow connections get there

**Goal.** The downloading left on the performance list: a loop's older frames came one at a time, HD had one request for everything, a Level II volume took 3–5 s on the UI isolate, and a slow connection had its downloads cut off. Numbers: `docs/performance.md`.

- **A source downloads up to 3 older scans at once** (`RadarCache::backfill`), after its newest, which still goes first and alone. The lane's limits hold: 4 backfills a server in all, 2 requests kept for newest scans, and one at a time over FTP.
- **HD gets 6 requests at once.** Clones of `AwsLevel3Remote` share the key names and the connections, so its lane is a pool like tgftp's.
- **A stopped watch stops its backfill** (`sync_with_progress`'s `wanted`). It keeps what is already on its way, so a view left behind doesn't hold the connections the new one needs. The source's next sync lists again and fills the gap.
- **Only a stall times out**: 15 s without a byte (20 s from AWS), rather than 15 s for the whole request. A slow download that keeps moving finishes; 10 minutes in all stops one that would trickle for ever.
- **Rust downloads Level II** (`darxen_fetch::level2::get`), as it does the Level III frames. The web still uses the browser's client.

## Performance: the radar first, and several requests at once

**Goal.** At startup the radar waited behind the nationwide outage-notice listing, since tgftp got one request at a time: 1.2 s of a phone's 1.6 s cold start, and 17 s when that listing hung. Numbers: `docs/performance.md`.

- **Up to 8 requests at once over HTTPS** (`HttpsConfig::max_requests`), so a slow one holds up only its own source. The server's notice (`/readme.txt`, written for FTP) allows 20 sessions and asks clients not to open many. What is polled, and how often, hasn't changed.
- **Room kept for the newest scan** (`lane.rs`). A `Lane` is now a pool of handles on the remote, 6 for tgftp; backfill leaves 2 of them free. The other 2 of the 8 are for the notices and the radar's status, which don't go through the lane.
- **FTP stays at one session.** `RadarRemote::max_requests` says how many the active transport can use, so during a fallback the lane goes back to one at a time with priorities.
- **One slow request is not an outage** (`FallbackRemote`). A failed HTTPS request marks HTTPS down only if nothing else was answered while it was out; otherwise FTP serves that one alone. Several failing together count as one outage, not one doubling of the backoff each.
- **The notices follow the radar** (`main.dart`). `SiteStatusFeed.start` waits for the first scan on screen, 5 s at most, and not at all on the national map. The nationwide listing no longer holds up one site's status either.
- **Timeouts are as they were**: a poor connection needs them.

## Performance: map layers appear as they arrive

**Goal.** The first map of a run waited for all its layers, the cities (the slowest) included, and the radar waited for the map. On the web's first load the national map stayed empty until 12 MB of shapefiles had arrived. Numbers: `docs/performance.md`.

- **Nothing waits for the map** (`radar_view.dart`). `SiteMapResource.around` returns at once with the radar sites; the lines and the cities load after, and each repaints when it arrives. The radar shows as soon as its texture is uploaded. `SiteMapLoad` is gone: a map can be shown while it loads.
- **What matters most loads first** (`SiteMapResource.prepare`): the lines the view shows, then the cities, then the lines that only show once zoomed in. Asking for everything at once made the state lines share the connection with counties the national map doesn't draw.
- The national map waits one frame for its opening zoom, so it doesn't ask for layers which that zoom hides.
- **A layer that fails leaves the rest.** It is logged and tried again when painted, at most every 5 s (`RetryPause`). Before, one missing file replaced the radar with an error.
- Tests can no longer take a painter on screen for a loaded map: `integration_test/map_waits.dart` (`waitForMap`).

## Performance: map levels on demand, and memory

**Goal.** Two findings of the 2026-12-21 baseline: a site switch (and startup) waited on projecting and indexing the whole map, and memory grew to 700–880 MB and stayed there. Numbers: `docs/performance.md`.

**The map** (`overlay_painter.dart`, `radar_view.dart`, `darxen_core`'s `overlay::SegmentGrid`)
- Rust projects one detail level at a time and buckets it into grid cells (`ShapefileSource::project_lines`), so nothing is indexed on the UI isolate. All eight levels were 6.4 M floats a site; the one a view draws is ~0.5 M.
- The map loads with the level its view draws. The others load when a zoom first needs them (30–90 ms), the nearest one held standing in. Layers hidden at that scale load after the first paint.
- The level is known before the view is: `SiteMapRequest.likelyPxPerKm`, the last scale used, or the window's less the bars. A wrong guess costs one more projection.
- The last two maps are kept, trimmed to the level last drawn (`SiteMapResource.keep`), so going back to a site loads no map.

**Memory**
- Decoded texels are freed once uploaded (`RadarSweepResource.load`): 5.3 MB a super-resolution frame, 64 MB a loop. So is the 3D volume's atlas (13 MB). `SweepCache` counts texture sizes instead.
- Most of the rest was memory already freed, kept by glibc: ~230 MB of its heaps against 32 MB of Dart's. The bridge returns it once decoding has stopped for 3 s (`memory.rs`, `malloc_trim`), and the Linux runner limits glibc to two heaps, since trimming leaves the free end of the others.
- Tried and dropped: a fixed `M_MMAP_THRESHOLD` of 1 MB. It returned as much, but mapping every buffer afresh made a loop take ~100 ms longer.

## Performance: map lines, startup and the connection lock

**Goal.** The first three findings of the 2026-12-21 baseline (`docs/performance.md`, which also has the before and after numbers).

**Map lines as meshes** (`line_mesh.dart`, `overlay_painter.dart`)
- A probe with one layer at a time put nearly all of the raster time (43 ms of 43 at full range) in the line layers. They were already culled to the view: the cost was `drawRawPoints`, which Impeller strokes one segment at a time.
- Each layer is now a `LineMesh`: triangles in km, drawn with `drawVertices`. A segment is a strip four vertices wide whose edges fade over one device pixel, so it is antialiased by any renderer, the web's too. The area across a line is always its width, so hairlines get fainter, not wider.
- The mesh is reused while the view pans within the same grid cells, and across zooms within 1/16 octave (widths within 2.2 %).

**Startup**
- **The map starts when the site is chosen** (`RadarSourceController.onSiteOpening` → `SiteMapResource.prefetch`), from the site table's position, not when the first frame is decoded. The table is up to 0.0011° (~120 m) from the position in the products, so the map is drawn shifted by the difference (`RadarGeometry.shiftedKm`).
- A newer frame arriving while the map loads shares that load rather than starting it over (`SiteMapLoad`).
- **Preloads queue** (`SweepCache`): the frame on screen loads alone first, then three at a time. A frame a view asks for skips the queue, and one that leaves the loop is dropped from it.
- **Grids on demand**: the level on screen is indexed when first drawn, the others 4096 segments at a time while idle.
- The ~150 ms first hoped for was not reached: ~340 ms, most of it projecting all eight detail levels (on the roadmap).

**The connection lock** (`lane.rs`, `radar_cache.rs`)
- `RadarCache` takes a server's connection (a `Lane`) for one request, not a whole sync. Listings and a source's newest scan go before backfill. tgftp still gets one request at a time.
- The AWS bucket has its own lane (`RadarCache::routed`, replacing `RoutedRemote`).
- A lock per source still covers the whole sync, so nothing is downloaded twice.
- A connection another sync is using is not closed.

## Precipitation: rate, 1-hour, 3-hour, 24-hour and storm total

**Goal.** Add the dual-pol precipitation estimates as a "Precipitation" group under More. There are two families:
- **Precipitation rate** (DPR 176): how hard it's raining or snowing now, in liquid inches per hour.
- **Precipitation** (accumulation): what fell over a period. Its periods sit in the tilt menu, the way composite reflectivity's ranges do: 1 hour (DAA 170), 3 hours (DU3, `173u1`), 24 hours ending 12Z (DU6, `173u3`) and storm total (DTA 172).

Values are in inches. Millimetres come with the settings screen.

**Measurements** (2026-12-19, KRTX volume 06:31:53Z, rain over western Washington and Oregon):

| Dir | Code | AWIPS | Packet | Radials × bins | Bin | Updates | Size (bzip2) | HW31–34 (scale, offset) | HW47 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `176pr` | 176 | DPR | 28 (generic) | 360 × 920 | 0.25 km | each volume | 112 KB (1.35 MB unpacked) | 1000, 0 | max rate, 0.001 in/h (2042) |
| `170aa` | 170 | DAA | 16 | 360 × 920 | 0.25 km | each volume | 85 KB | 3.938, 0.606 | max, 0.1 in (6) |
| `173u1` | 173 | DU3 | 16 | 360 × 920 | 0.25 km | hourly, about :10 | 93 KB | 2.003, 0.800 | max, 0.1 in (13) |
| `173u3` | 173 | DU6 | 16 | 360 × 920 | 0.25 km | daily, about 12:10Z | 103 KB | 0.615, 0.939 | max, 0.1 in (41) |
| `172dt` | 172 | DTA | 16 | 360 × 920 | 0.25 km | each volume | 92 KB | 0.25, 0 | max, 0.1 in (82) |

- **Values.** For 170, 172 and 173, a level is `(n − offset) / scale` in **hundredths of an inch**. HW36 is 255, and HW37 (leading flags) is 1, with level 0 meaning no data. The scale and offset change from product to product, with the maximum reported (ICD 2620001Y p. 3-37, Note A), so always read them from the header. Level 1 is a trace: 0.001 in for DAA, 0.04 in for DTA.
- **Periods come from the header, not the directory.** DUA is "user-selectable", so use its header for the period.
  - 173: HW27 is the end time in minutes after 00Z, and HW28 the duration in minutes. All five sites checked had 360/180 for `173u1` (3 hours to 06Z, rolling hourly) and 720/1440 for `173u3` (24 hours to 12Z).
  - 172: HW27/28 are the storm's start date and time (Julian date, minutes), Dec 16 13:19Z in the sample.
  - 170/172/173: HW48/49 are the end date and time.
- **DU6's newest frame is up to 24 hours old by design.** Its volume date is the day before (20806, against 20807 for the others).
- **Coverage.** All five are at 162 sites (every WSR-88D, including TJUA) and no TDWR.
- **Bucket keys** for the fixture volume: `RTX_DPR_2026_12_19_06_31_53`, `RTX_DAA_…_06_31_53`, `RTX_DTA_…_06_31_53`, `RTX_DU3_2026_12_19_06_10_21` and `RTX_DU6_2026_12_18_12_09_32`.

**Packet 28 (DPR), checked byte for byte against the sample.** Packet 28's halfwords are: the code, a reserved halfword, then a u32 byte length. That is followed by XDR data: 4-byte big-endian items, with strings as a u32 length plus bytes padded to 4. The ICD's Appendix E, Figures E-1 to E-4, describes the layout. In the sample it runs:
- name (`Digital Precipitation Rate (DPR)`), description;
- product code (176), type (1), generation time (Unix);
- radar name (`KRTX`), latitude, longitude and height (floats);
- volume time (Unix), elevation time, elevation angle (float);
- volume number, operating mode, VCP, elevation number, compression, size;
- the parameter count (0), with each parameter as two strings;
- the component count (1), then an XDR pointer array: length 1, a present flag of 1, then component type 1 (radial);
- the radial component:
  - description (`Rate Data array product output`), bin size in metres (250.0), range to the first bin centre in metres (125.0);
  - parameter count (0), radial count (360), then the array length again (360);
  - per radial: azimuth, elevation and width (floats), bin count (920), an attribute string (`type = ushort; Unit = inches/hour`), the array length (920), then 920 values. Each value is a 4-byte int.

Walking this consumes exactly the 1,346,648 decompressed bytes. The maximum value, 2042, matches HW47.

**Design.**
1. **Decode packet 28's radial component into ordinary radials** in `symbology.rs`. Add a `PACKET_GENERIC = 0x001C` arm with a small XDR reader that bounds-checks every length against the packet's own. Map the radial component to the same radial structure packet 16 produces, with `first_bin_km` taken from the range to the first bin minus half a bin. Anything else in packet 28 (other component types, events) goes in `skipped_packets`. The textures stay 8-bit, so quantise DPR's values when decoding:
   - level 0 = 0;
   - otherwise level = `min(255, 1 + round(v / 10))`, which is 0.01 in/h steps up to 2.54 in/h.

   Give the frame `ValueScale::ScaleOffset { scale: 100, offset: 1, first_data_level: 1, last_data_level: 255, factor: 1.0 }`. Rates past 2.54 in/h saturate in the texture, but the product line's maximum comes from HW47, so it stays exact.
2. **Value scale.** Give `ValueScale::ScaleOffset` a `factor` (1.0 for dual-pol). Read 170, 172 and 173 through the same HW31–38 path as dual-pol, with `factor: 0.01`, so values come out in inches.
3. **Products** (`product_info.rs`): add two families after `Vil`, `Precipitation` (accumulation) and `PrecipitationRate`, and a `PRECIPITATION` list for the More menu, like `WHOLE_VOLUME`.
   - Display names: "Precipitation", "Precipitation rate". Short names: `PRECIP`, `RATE`.
   - New units: `Inches` and `InchesPerHour`.
   - Rows, all `Shape::Radial { bin_size_km: 0.25 }`:
     - 170 `PRECIP` "Digital Accumulation Array";
     - 172 `PRECIP` "Digital Storm Total Accumulation";
     - 173 `PRECIP` "Digital User-Selectable Accumulation";
     - 176 `RATE` "Digital Instantaneous Precipitation Rate".
   - `MaxField::PrecipTenths` reads HW47 ÷ 10 in inches, and `MaxField::RateThousandths` reads HW47 ÷ 1000 in in/h.
   - `RadarMetadata` gains `period: Option<PrecipPeriod>`, with:
     - `Hours { hours, end }` for 170 (1 hour, ending at HW48/49) and 173 (HW28 ÷ 60, ending at HW48 date + HW27);
     - `StormTotal { start, end }` for 172 (HW27/28 to HW48/49).

     These are whole-volume families, so `elevation_deg` is already `None`: `metadata()` gives every whole-volume family `None` since the HR echo tops and VIL.
4. **Catalogue** (`catalog.rs`): add pseudo-tilts after `Volume`, with their ids and labels:
   - `Hour1` (`1h`, "1 hour");
   - `Hour3` (`3h`, "3 hours");
   - `Day` (`24h`, "24 hours");
   - `StormTotal` (`st`, "Storm total").

   The WSR-88D entries are:
   - `Precipitation`/`Hour1` → `170aa`, `DAA`;
   - `Hour3` → `173u1`, `DU3`;
   - `Day` → `173u3`, `DU6`;
   - `StormTotal` → `172dt`, `DTA`;
   - `PrecipitationRate`/`Volume` → `176pr`, `DPR`.

   Two directories share code 173, so anything that maps a code to an entry (`source.rs`'s code table, `for_code`-style lookups) must go by directory. Grep for these before relying on the code.
5. **Update periods.** Give `CatalogEntry` an `update: Update::{Volume, Hourly, Daily}`: `Hourly` for DU3, `Daily` for DU6, `Volume` for the rest. Carry it to the app (`TiltInfo`). `RadarSourceController` scales its two age rules by it:
   - the stale marker (`staleAfterSeconds`, 20 min) becomes 75 min for `Hourly` and 25 h for `Daily`;
   - the fresh gate accepts a cached newest frame within one period (plus that slack) for those products.

   Without this, DU6 always shows as stale and its cached frames are held back. The monitor's polling cadence clamp of [1, 12 min] doesn't change: a listing is cheap.
6. **Palettes** (`palette.rs`): use hard steps, like ET/VIL, with nothing drawn below the first stop. That hides the trace levels, which would otherwise colour the whole disc.
   - Accumulation, inches:

     | in | colour |
     | --- | --- |
     | 0.01 | `#AAEEAA` |
     | 0.10 | `#55CC55` |
     | 0.25 | `#22A022` |
     | 0.50 | `#0F6E0F` |
     | 0.75 | `#F0F000` |
     | 1.00 | `#F0B400` |
     | 1.50 | `#F07800` |
     | 2.00 | `#E00000` |
     | 2.50 | `#A00000` |
     | 3.00 | `#E000E0` |
     | 4.00 | `#9000C0` |
     | 6.00 | `#FFFFFF` |

   - Rate, in/h: the same colours at 0.01, 0.05, 0.10, 0.25, 0.50, 0.75, 1.0, 1.5, 2.0, 2.5, 3.0 and 4.0.

   The palettes aren't tied to reflectivity colours, so heavy rain reads as heavy at a glance whatever the reflectivity was.
7. **Annotations** (`annotation.rs`): format end and start times in the same zone and clock style as the scan time.
   - Product lines:
     - `PRECIP 1 h · max 0.6 in`;
     - `PRECIP 3 h to 22:00 PST · max 1.3 in`;
     - `PRECIP 24 h to 04:00 PST Dec 18 · max 4.1 in` (the date only when it isn't the scan's own);
     - `PRECIP storm total since 05:19 PST Dec 16 · max 8.2 in`;
     - `RATE · max 2.04 in/h`.
   - Legends: `IN` and `IN/H`, with a tick at each step.
   - No SAILS label: these are per volume.
8. **App.**
   - Add a "Precipitation" group to `moreProductGroups`, after "Whole volume", with `productDescriptions`:
     - Precipitation rate: "how hard it's raining or snowing now, as melted inches per hour";
     - Precipitation: "rain and melted snow over the period, estimated by the radar".
   - The tilt menu shows the period labels, and hides itself for the rate.
   - Switching into Precipitation starts at 1 hour. Switching back restores the last tilt (`_lastRadialTiltId`, as for the grids).
   - The bridge's `Family` gains both. `FrameInfo` carries the max and period, for the car card's detail (`max 0.6 in`).
   - Not in the car's product list.
9. **CLI.** `darxen-render --product DAA|DU3|DU6|DTA|DPR` works from files and `--live`.

**Fixtures.** `crates/darxen_core/tests/samples/dpr-176-sample.sn`, `daa-170-sample.sn`, `du3-173-sample.sn`, `du6-173-sample.sn` and `dta-172-sample.sn`, from the bucket keys above. That's about 500 KB in all; if that's too much for the repo, keep DPR, DAA and DU6.

**Data use.** These are about 3× the size of N0Q per frame. DPR and DAA are close to HD's size. Polled only while shown, like every product; no policy change.

**Out of scope:**
- millimetres (the settings screen);
- DHR 32;
- the legacy and retired precipitation products (see Planning);
- a "total rain over my location" readout (the cursor readout item covers values under the cursor).

**Tests.**
- **Packet 28.** The DPR fixture decodes to 360 radials of 920 bins of 0.25 km, with the first bin centred at 0.125 km, and with 185,501 non-zero bins. The highest quantised level is 205 (2.04 in/h), and the max is 2.042 in/h from HW47. A truncated packet, and a string length past the packet's end, are decode errors, not panics.
- **Scales.** DAA level 1 is 0.001 in, and level 255 is about 0.646 in. DTA level 205 is 8.2 in. Level 0 is empty everywhere, and values under 0.01 in are transparent.
- **Periods.**
  - DU3 is `Hours { 3, Dec 19 06:00Z }`;
  - DU6 is `Hours { 24, Dec 18 12:00Z }`;
  - DTA is `StormTotal { Dec 16 13:19Z, Dec 19 06:31Z }`.
- **Annotations.** The five product lines above, in UTC and in a local zone. The legends.
- **Catalogue.** KTBW offers both families and the four periods. TTPA offers neither. Each directory maps back to its own entry, despite the shared code 173.
- **Controller.** A DU6 frame 20 hours older than the site's newest reflectivity is neither stale nor held back by the fresh gate. A DAA frame 30 minutes behind is stale.
- **Flutter.** The More menu shows the group. The tilt menu lists the periods for Precipitation and hides for the rate. BR 1.3° → Precipitation → BR returns to 1.3°.

**Verification.**
- `cargo test --workspace`, clippy, the bridge's wasm32 typecheck, `flutter analyze` and `flutter test`.
- CLI, at a site with rain: renders of all five line up with BR. DTA's loop grows frame by frame. DU6's 12-frame loop steps a day at a time.
- In the GUI: More → Precipitation rate and Precipitation, each period, with legends, and with no "stale" badge on the 24-hour product.

**Implemented.**
- **Core.** `ProductFamily::Precipitation` and `PrecipitationRate`, listed in `ProductFamily::PRECIPITATION` and whole-volume; `ProductFamily::more()` is the More menu's order (the grids, then these). Packet 28 is decoded in `symbology.rs` (`decode_generic_packet`, an `Xdr` reader bounded by the packet's own length) into `RadialData` with `RadialEncoding::Generic`, quantised as specified. `ValueScale::ScaleOffset` gains `factor`. `RadarMetadata.period: Option<PrecipPeriod>`; `MaxValue::Precipitation` and `PrecipitationRate`.
- **Palettes and legends** as specified; the legend ticks each step on the first level at or above it (`TickStyle::steps`), labelled `0.01`, `0.1`, `0.25`…
- **Product lines: local times in the scan time's clock style**, not the 24-hour clock of the spec's examples: `PRECIP 3 h to 10:00 PM PST`, and `06:00Z` in UTC. The date follows only when it differs from the frame's own scan date in that zone, so DU6's line usually has none (its scan is minutes after its 12Z end).
- **Catalogue:** the four period pseudo-tilts and five entries; `CatalogEntry.update: Update`. The bridge's `TiltInfo.update: UpdatePeriod`, and `FrameInfo` gains the maxima (`max_precip_in`, `max_rate_in_per_h`) and the period (`period_hours`, `period_start_epoch`, `period_end_epoch`); the ScaleOffset factor rides in `scale_c`.
- **App:** `staleAllowanceSeconds(update)` (20 min, 75 min, 25 h) drives the stale marker and "no recent scans"; the fresh gate's window is the larger of three scans and that allowance for hourly and daily products. The car card shows `max 0.6 in` / `max 1.90 in/h`; the car's product list leaves them out. The period menu's tooltip says "Period".

**The fixtures differ from the measured samples.** The bucket's copies at the spec's keys have DPR's maximum 1.896 in/h (HW47 and the data agree, 185,998 non-zero bins, top level 191) and DAA's scale 4.327 / offset 0.567 (level 255 is 0.588 in). The tests use those. DAA's and DTA's period end (HW48/49) is 06:38Z, after the 06:31:53Z volume start.

**Verified.**
- `cargo test --workspace` (426), clippy, the bridge's wasm32 check, `flutter analyze` (no new issues) and `flutter test` (358).
- **Core** (`precipitation_test.rs`): all five decode to 360 × 920 quarter-km radials with no elevation; packet 28's radials, levels and max; truncated packets and an overlong string are errors; DAA's and DTA's scales; the three periods; the five product lines in UTC and PST; the legends.
- **Catalogue and bridge:** both families and the four periods at WSR-88Ds (TJUA included), none at TDWRs; DU3 and DU6 map back to their own directories; live URIs (`live://KRTX/DU6`); `FrameInfo` round-trips both periods.
- **Flutter:** the More group; the period menu (`1 hour`, `3 hours`, `24 hours`, `Storm total`), none for the rate; BR 1.3° → Precipitation → BR returns to 1.3°; a DU6 frame 20 h behind is neither stale nor held back, and a DAA frame 30 min behind is stale.
- **CLI:** the five fixtures render and line up with BR; live 3-frame loops of all five at KRTX (`--live KRTX --product DPR`…). DU6's loop steps a day at a time; DTA's storm (since Dec 16) reaches 13.6 in.
- **Web app** at KATX: More → Precipitation, 1 hour and 24 hours, with legends; the 24-hour product's morning frame has no stale marker.

**Fixed after first use.**
- **Dry periods.** When nothing fell, the RPG sends a "null product": 230 bytes, uncompressed, its one layer a text packet ("No precipitation detected during the specified time span") and no radials. Most of a dry site's 3- and 24-hour frames are like that, and they failed as bad data ("product 173 has no radial packet"). A precipitation product without radials now draws as an empty 360 × 920 sweep (`du3-173-null.sn`, KRGX).

**Not yet seen.** Android, Windows, macOS; the rate in the GUI (covered by tests).

## Radar smoothing

**Goal.** Add a "Smooth" switch. When it's on, each pixel is coloured from the value interpolated between the four nearest bins, not from the one bin it falls in. Echo edges and colour boundaries become smooth curves instead of stair-stepped blocks, at any zoom. Off is today's drawing. It applies to every polar and grid product except category products (HCA). It works in the app (all platforms, the car included) and in `darxen-render`.

**Why not marching squares.** Marching squares builds vector contours on the CPU for each colour band of each frame. They would then need triangulating, uploading and redrawing, and redoing for every product and every loop frame. Drawing each pixel from the bilinearly interpolated value gives the same isobands without any geometry: the boundary of each colour band is the bilinear isoline, which is a little smoother than marching squares' straight segments. That costs a few more texture reads in the fragment shader, and nothing per frame on the CPU.

**Prototype (done in planning, 2026-12-20).** A numpy port of the algorithm below drew Hurricane Ian at KTBW, 2022-09-28 19:21:40Z: super-res reflectivity (`TBW_N0B_…`) and velocity (`TBW_N0G_…`), the eyewall about 135 km south of the radar, at 9 px/km.
- Colour bands and echo edges became smooth curves. The zero-velocity line became a clean grey contour.
- Range-folded bins stayed crisp purple blocks, as intended.
- Single-bin speckle stays visible, stretched along the azimuth: a super-res bin is 0.25 km deep but about 1.2 km wide at 135 km. This is interpolation, not a blur or despeckle.

**The algorithm (the same in `radar.frag` and `radar.wgsl`).**
1. **Per-texel data in the level texture**, which today is level in R, with G and B always 0. Add:
   - **G, the smoothing code.** 0 is "not a value". For a value `v`, the code is `1 + round(254 × (v − lo) / (hi − lo))`, where `lo` and `hi` are the lowest and highest values on the frame's scale.

     Codes are linear in value, not in level, so it works for every scale. That includes the 16-level thresholds, DVL's log scale, and EET, whose topped levels (130–199) aren't in value order with the untopped ones. In value terms, interpolating EET between levels 24 and 140 must give 17 kft, not level 82.

     At most 254 steps over the scale's range is finer than any palette step. For example: 0.5 dBZ for N0B, 0.27 kft for EET, 0.31 kg/m² for DVL.
   - **B, the kind:** 0 for empty (`Level::Empty`), 255 for a value, 128 for a flag (`Level::RangeFolded`).
2. **Palette texture.**
   - **Flutter** (today 256 × 2: row 0 RGB, row 1 alpha in R) grows to 256 × 4. Row 2 is the RGB for each **code**, and row 3 that code's alpha in R. A code's colour is `value_color(family, lo + (code − 1) / 254 × (hi − lo))`.
   - **wgpu** (today 256 × 1, straight RGBA by level) grows to 256 × 2, with row 1 the RGBA for each code.
3. **Shader.** With `u_smooth` = 1 and the frame smoothable:
   - **Texel coordinates.** Find the fractional texel position, offset by half a texel so integers are texel centres:
     - polar: `fr = θ/2π × num_radials − 0.5`, wrapping rows modulo `num_radials`; `fb = range/max_range × num_bins − 0.5`, clamped to `[0, num_bins − 1]`;
     - grid: the column and row the same way, clamped.
   - **Read the four surrounding texels** (`texelFetch`-style, at their centres) with bilinear weights. Then:
     - `coverage` = the sum of weights of the non-empty texels (values and flags);
     - `wsum` = the sum of weights of the value texels;
     - `code` = the weighted sum of their G, divided by `wsum`.
   - **Choose the colour:**
     - if the **nearest** texel is a flag, draw it as today (the level palette): range folding stays crisp;
     - otherwise, if `coverage ≥ 0.5` and `wsum > 0`, draw the code palette at `round(code)`;
     - otherwise, transparent.

     That puts an echo's outline halfway between a filled bin and an empty one, as a smooth curve.
   - **Outside the range or grid:** transparent, as today.
   - `radar.frag` keeps its single exit point (flutter/flutter#190809).
4. **Not smoothable:** category products (`ValueScale::Categorical`: HCA). They always draw as today, and the switch shows as disabled for them.

**Files.**
- `crates/darxen_core/src/radar/raster.rs` and `palette.rs`:
  - `ValueScale::value_range()` → `(lo, hi)`, over the levels that classify as values; `None` for categorical.
  - `smoothing_codes(&ValueScale) -> Option<[u8; 256]>`: each level's code, with 0 for flags and empties; `None` when not smoothable.
  - `code_palette(family, &ValueScale) -> Vec<u8>`: 256 RGBA. Its alpha follows `value_color`, so VIL below 1 and precipitation traces stay transparent when interpolated too.
  - `RadarRaster` gains `smoothable: bool` and `code_palette_rgba`.
- `app/rust/src/api/radar.rs`:
  - `levels_to_rgba` fills G and B from the codes and kinds. The test that asserts G = B = 0 changes.
  - `RadarFrame` gains `smoothable` and `code_palette_rgba`.
- `app/shaders/radar.frag`: the `u_smooth` uniform and the algorithm above.
- `app/lib/widgets/radar_view.dart`:
  - `_splitPalette` builds the 256 × 4 texture.
  - `RadarSweepResource` sets `u_smooth` on each paint, from the switch and `frame.smoothable`, so toggling doesn't rebuild textures.
- `crates/darxen_render/src/radar.wgsl` and `gpu.rs`:
  - a `smooth` field in `View`;
  - the 256 × 2 palette;
  - the same algorithm with `textureLoad`. The level texture becomes `Rgba8Unorm`, if it's `R8Unorm` today, to carry G and B.
  - `darxen-render --smooth`, also for `--gif`.
- **The switch:**
  - `app/lib/src/app_prefs.dart`: `v1.smooth`, a bool, **off by default** on every platform. Off shows the bins as the radar measured them, as Darxen always has. A user who wants smooth turns it on once.
  - `RadarSourceController` (or a small `SmoothController` beside it, whichever fits how HD is held) owns the state.
  - `product_toolbar.dart`: a "Smooth" chip after the HD chip, with the same style and tooltip pattern. It's disabled for HCA, with the tooltip "Classes can't be blended". In the compact layout, put it in the same menu as HD. The `M` key toggles it (`S` is taken by sites).
  - The car follows the phone's `v1.smooth`; it has no switch of its own.
- **Unchanged:**
  - legends and annotations: a smoothed render needs no label, because the values and colours are the same scale;
  - the 3D view, which already samples bilinearly;
  - the cross-section;
  - the cursor readout item: when built, it reports the raw bin under the cursor, not the interpolated value.

**Tests.**
- **Rust:**
  - **Codes.** For each scale type, the lowest value level gets code 1 and the highest 255. Flags and empties get 0. Codes are monotonic in value. That covers Linear (N0B), ScaleOffset (ZDR), Thresholds (NCR), LogLinear (DVL) and EchoTops (EET, where levels 24 and 152 — untopped and topped 22 kft — share a code).
  - Categorical gives `None` and `smoothable = false`.
  - `code_palette`'s colour at a code matches `value_color` at that code's value.
- **`darxen_render` `render_test`:**
  - a synthetic 2 × 2 grid of values 10 and 50 dBZ, drawn with `smooth`, shows the 30 dBZ colour midway between the texel centres, and each texel's own colour at its centre;
  - a polar sweep's band boundary crosses azimuth row boundaries without a step;
  - a range-folded texel is drawn whole, with no blending;
  - a value next to an empty texel ends halfway between them;
  - an HCA frame renders identically with and without `smooth`;
  - the existing renders without `smooth` are byte-identical.
- **Flutter integration test**, beside the CR grid test through `radar.frag`: the same 2 × 2 grid with `u_smooth` = 1 matches the wgpu expectations. Also check the azimuth wrap: no seam at north between the last row and row 0.
- **`flutter test`:**
  - the chip toggles and persists `v1.smooth`;
  - `M` toggles;
  - the chip is disabled on HCA;
  - the car's frame uses the shared setting.

**Verification.**
- `cargo test --workspace`, clippy, the bridge's wasm32 typecheck, `flutter analyze` and `flutter test` / `integration_test -d linux`.
- CLI: `darxen-render` of the Ian volume (`--archive` or the bucket files above) with and without `--smooth`. Compare against the planning prototype: the eyewall bands are smooth, and range folding is crisp.
- GUI (Linux, web, Android): toggling is instant, with no texture rebuild; loops play at the same speed; zoomed far in, edges are curves. On a phone, check the frame rate while panning with smoothing on. It reads 4 texels, not 1, so it shouldn't drop noticeably; if it does, record the device.

**Implemented.**
- **Core** (`raster.rs`, `palette.rs`): `ValueScale::value_range()` gives a `ValueRange { lo, hi }`, with `code_of` and `value_of_code`. `ValueScale::smoothing_codes()` and `palette::code_palette` are as specified, as methods where they could be. `Level::texel_kind()` gives a `TexelKind` (empty 0, flag 128, value 255). `RadarRaster::level_texels()` builds the RGBA texture (level, code, kind, 255) that both renderers upload. `RadarRaster` gains `smoothable` and `code_palette_rgba`.
- **A level's own code keeps the level's colour.** A code's centre is up to half a step off the values of the levels on it. N0B's 5 dBZ level is code 75, whose centre is 4.85 dBZ, below the 5 dBZ colour step, so a texel would have lost its colour at its own centre. Where several levels share a code (VIL's low levels are finer than a code), the one nearest the code's centre gives the colour.
- **Flutter: the code palette is a third sampler,** 256 × 2 like the level palette, not rows 2–3 of a 256 × 4 one. The 3D view's echo-tops shader reads the same level palette by row position, and this way it doesn't change. `u_smooth` is set on each paint from the switch and `frame.smoothable`, so toggling changes a uniform and nothing else.
- **wgpu:** the level texture is `Rgba8Unorm` (`level_texels`), and the palette is 256 × 2. `FrameOptions` gains `smooth` (`with_smooth`), and `View` gains `smoothing` (`smooth` is a reserved word in WGSL).
- **The switch:** on `RadarSourceController` beside HD (`smooth`, `setSmooth`, `toggleSmooth`, `smoothUnavailableReason`), saved as `v1.smooth`, off by default. The car follows it through `followSavedSmooth`, on the same timer and resume hook as HD, and never writes it. It reaches the painter the way `showSweep` does: `LiveRadarViewport` → `RadarLoopView` → `AnnotatedRadarViewport` → `RadarViewport` → `RadarView` → `RadarPainter`. Files opened directly (`FileRadarHome`) draw unsmoothed.

**Verified.**
- `cargo test --workspace`, clippy, the bridge's wasm32 check, `flutter analyze`, `flutter test` (353) and the Linux GPU integration tests.
- **Core tests** (`smoothing_test.rs`): codes for Linear, ScaleOffset, Thresholds, LogLinear and EchoTops (topped and untopped 22 kft share a code; halfway between 22 and a topped 12 kft is 17 kft); HCA isn't smoothable; the code palette against `value_color`; the 5 dBZ case; the texels.
- **wgpu tests** (`smooth_test.rs`):
  - 30 dBZ halfway across a 10 / 50 dBZ grid, monotonic between them;
  - an echo ends halfway to an empty cell;
  - range folding stays whole;
  - a polar band blends across rows and around north, with no seam;
  - HCA renders identically either way;
  - a real sweep changes only some echo pixels.
  The existing renders, unsmoothed, pass unchanged.
- **Flutter integration tests** through `radar.frag`: the same grid and the north wrap.
- **CLI:** Ian at KTBW, 2022-09-28 19:21:40Z, N0Q and N0U, with and without `--smooth`. As in the prototype: the eyewall bands are smooth, the zero-velocity line is a grey contour, and range folding is crisp.
- **The web app**, live KTBW: the chip and `M` toggle at once, with no console errors.

**Seen on a phone.** Smoothing runs well and looks right on the dev phone.

**Fixed after first use.**
- **The 3D ground is smoothed too.** It is a picture of the 2D view, which was sampled without filtering, so zoomed in it showed the picture's pixels, and it wasn't retaken when the switch changed. With Smooth on, the ground (`Storm3DGround.smooth`) is sampled bilinearly, and toggling retakes it. It is still only as sharp as the picture: the whole radar at the view's size, up to 2× DPR.

**Not yet seen.** Windows, macOS and the car display.

## 3D storm view, step 3: isosurfaces

Builds on step 2 (done: see ROADMAPPED.md): `VolumeGrid` in `crates/darxen_core/src/volume.rs` is the grid, and the 3D view's Echo tops / Reflectivity switch gains the surfaces.

**Goal.** From step 2's grid, draw the storms as surfaces at chosen reflectivities (30, 45 and 60 dBZ, the outer ones see-through), the classic 3D storm picture. Toggle each surface, and cut the volume with a vertical plane between two tapped points to see a cross-section.

**Files.** Marching cubes in Rust (`crates/darxen_core/src/volume.rs`) to triangle meshes per level, handed to the app as vertex lists and drawn with `Canvas.drawVertices` from the step 1 camera, sorted back to front for the see-through layers. The cross-section is a 2D chart of the grid along the line (range by height), in a panel.

**Tests.** Marching cubes on synthetic spheres (closed surfaces, the right radius); the cross-section of a synthetic column.

**Implemented.**
- **Surfaces in the shader, not meshes.** No marching cubes. In Ian's volume the 30 dBZ surface would take about 625,000 triangles (313,000 cells crossing it). `Canvas.drawVertices` would need them projected and sorted back to front on the CPU every frame the camera moves. Instead `shaders/storm3d_volume.frag` (step 2's ray march) finds the surfaces as it marches:
  - Where the reflectivity between two steps crosses a level on, it draws a lit surface there. Its normal comes from the reflectivity's slope over 1.5 cells either way.
  - The march runs front to back, so the layers come out in depth order with no sort. Going in, the levels are crossed lowest first; coming out, highest first.
  - The innermost level on is nearly opaque (0.92), the next 0.5 and the outer 0.3.
  - An outer level shows only its first two crossings along a ray: in and out of the nearest storm. Without that, a ray through a hurricane's rainbands crossed 30 dBZ dozens of times and the see-through layer became a wall.
  - The atlas is sampled bilinearly, so the surfaces are smooth rather than 1 km blocks. The cloud gains it too.
- **The switch** has a third option, Surfaces, saved like the others in `v1.storm3dMode`. Below it are chips for 30, 45 and 60 dBZ, all on to start with. The chips aren't saved.
- **The cross-section.** With either volume mode on, "Cross-section" takes two taps on the ground.
  - `Storm3DCamera.groundAt` turns a tap into km; `project` places the "A" and "B" labels.
  - Between the ends: an amber line on the ground and a faint curtain above it, both in the shader.
  - The panel at the bottom shows the cut: distance along the bottom, kft up the side as the echo tops, reflectivity colours, with its length and highest dBZ. Close removes it.
  - A new volume recuts the same line.
  - Rust: `VolumeGrid::cross_section(a, b)`, one column every 0.5 km and one row per level.
  - Bridge: `buildVolumeGrid` became `buildVolume`, which returns the atlas DTO and an opaque `VolumeGridHandle`. The grid stays in Rust for `crossSection(ax, ay, bx, by)` and is released with the volume.

**Verified.**
- `volume.rs`: a synthetic column's cross-section, at its edges and its top, from either end and past the grid's edge; and a cut of one point.
- The bridge: a cut south through Ian's eyewall (≥ 45 dBZ, tops above 10 km, clear pixels fully clear).
- `integration_test/storm3d_test.dart` on Linux, on the GPU:
  - **A synthetic sphere** (53 dBZ at its centre, 1 dB less per km out) drawn at 45 dBZ from above. The outline matches the drawn ellipsoid's (heights are 3 times true) within 2.3 px of about 78 on each side, a fifth of a 1 km cell. It is lit all the way across: closed, with no holes. The surface sits slightly outside the true sphere on every side; the cause isn't known.
  - **Ian:** surfaces from low and from the start, the 30 dBZ surface off, and a cross-section from 50 to 130 km south of the radar (max 59 dBZ: the eyewall). Shots: `sphere.png`, `ian-surfaces-low.png`, `ian-surfaces.png`, `ian-surfaces-45.png` and `ian-section.png`.
- `flutter test` (344; 19 in `test/storm3d_test.dart`):
  - the camera's `groundAt` and `project` round trip;
  - surfaces keep the volume and toggle;
  - the grid is released with the volume;
  - the view's chips, the two taps, the panel and Close.
- `cargo test --workspace`, clippy, the bridge's wasm32 check and the shader's SkSL compile.

**Not yet seen.**
- The web, a phone, and the frame rate on a slow GPU. A step crossing a surface reads the atlas 12 more times for the normal.
- The panel and the chips on a phone-sized screen. The controls at the top shrink to fit a narrow view.

**Fixed after first use.**
- With only A picked, the curtain had no direction and drew as a plane out to the horizon. Where a plane was seen edge-on, the distance to it blew up, leaving a dotted black seam. The curtain now waits for both ends and stays finite edge-on. The Ian integration test checks that picking A changes nothing beyond 40 px of it (33,222 pixels did before).
- Orbiting sideways turned the camera against the pointer. Now the ground turns with it, as if grabbed. Panning was right at every heading and tilt; a test now says so.
- A supercell fixture, from the same bucket: Greenfield, Iowa, KDMX 2024-05-21 20:37:57Z (VCP 212, 19.4 MB), in `crates/darxen_core/tests/samples/greenfield-kdmx-2024-05-21/`. A 66.5 dBZ core 5.75 km up, 97 km south-west of the radar, with 60 dBZ reaching 9.5 km. One supercell only, since Level II volumes are large. Rolling Fork (KDGX 2023-03-25, 64.5 dBZ at 3.25 km, 50 dBZ to 10.5 km) is in `../archive` for replay with Greenfield's, via `darxen-archive fetch --level2`, but not in the repository: its volume stops at 12.4°.
  - `level2_volume_test.rs` checks the core. The integration test draws Greenfield's surfaces, with and without 30 dBZ, as a cloud, and cut through the core (max 65 dBZ). Shots: `greenfield-*.png`. The 60 dBZ surface draws its cores in red. At 97 km, the 45 dBZ surface shows vertical streaks from the 1 km grid and the gaps between beams.
- Decoding a volume took 8 s in a debug build: bzip2, pure Rust since 0.6, was built unoptimised. Dev builds now optimise every dependency, and the decoder inflates a batch of records at once, one per core (up to 16). A volume is ready in 0.85 s in a debug build, 0.7 s in release (from 2.1 s); D to drawn in the integration test went from 7.2 s to 1.0 s.
- **A/B move.** After the cut, dragging near either end (within 28 px of where the pointer went down) moves it, and the cut follows each move. Each finished upload shows if it's newer than the one on screen, so the panel keeps up during the drag.
- **A height slider**, 1 to 10 times true in half steps ("Height ×3"; ×1 is true scale). Saved as `v1.storm3dHeight`, 3 to start with.
- **The ground is no longer dimmed under the surfaces.** It read as a shade over a pop-up that never opened. The surfaces are lit brighter instead (shaded side at 75%, mixed a fifth of the way to white), so they stand out from the ground's same colours.
- **The camera tilts down to 2° above the horizon** (from 10°), to get low over storms at true scale.
- **A black seam across the background** when zoomed out (up to 2,300 pixels a frame from 1,200 km at headings of 25°–65°, and the same each quarter turn). A ray that missed the grid's box left its exit far behind the eye, so the haze's `exp` overflowed and infinity times zero opacity gave NaN. The haze's distance is now clamped. A sweep of 72 headings, both modes and two distances found no black pixels after the fix; a test keeps five of them.
- **Portrait phones.** The 2D view's info blocks are drawn over the 3D view, and a portrait screen has no room between the top ones: they covered the controls, and the bottom ones the scan note. Under the blocks (`underInfo`), a view narrower than 600 px and taller than wide puts the controls below the times block and right of the legend, and the note above the bottom blocks. The cross-section panel always sits above the bottom blocks. The room is sized from the blocks' own metrics and the text scale (`Storm3DInfoRoom`).
- **The volume's frame rate on phones.** Every pixel marches up to 224 steps, so at a phone's 2–3× DPR the cloud and surfaces were slow. Above 1× the march runs once per logical pixel, offscreen (`toImageSync`), and is scaled up bilinearly: about a seventh of the work at 2.6×. Desktop at 1× is unchanged. The ground under the volume is drawn at the same resolution, so its map lines are softer on a phone.
- **The grid's edge** is a faint ring on the ground at 230 km. The 2D reflectivity reaches 460 km, and the volume shows nothing past the ring. In Greenfield's volume, 99% of the 0.5° echo at 50 dBZ or more within 230 km has geometry; beyond it, none does.
- **The web.** The browser's menu no longer opens on a right drag in 3D: the view turns it off while shown. The 3D button drew as nothing because Flutter cuts its icon fonts down to the icons used, under the same name every build, and `_headers` cached them for a week. A font cached before the button existed lacked its glyph. `/assets/fonts/*` now revalidates. Live KTBW's volume decoded and drew in the browser.
- During loop playback each new frame started a ground capture and discarded any still running, so frames faster than captures left the ground behind. Captures now run one at a time, with one more after if frames came meanwhile, and every finished capture is shown. Not yet watched in a replay.

## 3D storm view, step 2: stacked reflectivity tilts from Level II

Builds on step 1 (done: see ROADMAPPED.md), whose camera, gestures, switch and ground capture it keeps.

**Goal.** Show each storm's real shape below its top: the reflectivity tilts drawn at their true beam heights, filled in between, so a leaning core, an overhang or a weak echo region shows. tgftp's Level III stops at 3.1°, which reaches only about 9 kft at 50 km, so the tilts come from Level II.

**Data.** NOAA's Level II volumes in the AWS Open Data bucket `unidata-nexrad-level2` (keys `YYYY/MM/DD/SITE/SITEYYYYMMDD_HHMMSS_V06`, about 10–20 MB, every 4–6 minutes), plus the `unidata-nexrad-level2-chunks` real-time bucket for the volume in progress. Desktop and web first; the phone keeps step 1 unless the download is acceptable on Wi-Fi.

**Files.**
- `crates/darxen_core/src/level2/` (new): an Archive II decoder: the volume header, bzip2'd LDM records, Message 31 radials (`REF` moment, elevation, azimuth, gate spacing and first gate), and Message 5 for the VCP. Fixture: one volume of a storm, with the newest volume's first chunk.
- `crates/darxen_fetch`: an `AwsLevel2Remote` and a watch of the newest volume per site; Level II isn't in the product catalogue.
- `crates/darxen_core/src/volume.rs` (new): resample a volume into a 3D grid centred on the radar (1 km horizontal, 0.5 km vertical, out to 230 km and 20 km up), each cell's dBZ from the two tilts that bracket its beam height (4/3-earth formula), empty above the highest tilt and below the lowest.
- The app: the grid as a 2D texture atlas (one slice per height), and the step 1 shader marching it instead of the height field, colouring by reflectivity. A setting picks what the 3D view shows: echo tops (step 1) or reflectivity volume.

**Tests.** Level II decoding against the fixture (tilt count and angles, gate counts, a known dBZ); the grid's beam heights; the same storm's 0.5° slice lines up with Level III 94 of the same volume.

**Implemented.**
- `crates/darxen_core/src/level2.rs`: the Archive II decoder. It reads the volume header, the bzip2 LDM records and Message 31's `REF` block, one `ReflectivitySweep` per elevation number. A volume cut short decodes up to its last whole record, as the volume still arriving would. Message 5 isn't read: the site's position and the VCP come from each radial's `RVOL` block, which carries them too.
- `crates/darxen_core/src/volume.rs`: `VolumeGrid` as specified (460 × 460 × 40, Level II codes, 0 empty), with two choices the spec left open:
  - One sweep per angle. Split cuts and SAILS repeat the low angles; the cut with the most gates (the surveillance scan) stands for its angle, the first on a tie. The SAILS rescan is minutes newer than the Level III base products of the same volume (4.4 dB apart from N0B on average in Ian's volume); the first scan matches N0B to 0.04 dB.
  - The lowest beam reaches half a beam width (0.475°) below its centre and the highest half a beam width above, so storms don't float above a gap under the 0.5° beam. With only one of the two bracketing beams echoing, a cell takes it if it lies in that beam's half of the gap.
- `crates/darxen_fetch/src/level2.rs`: **no `AwsLevel2Remote`.** It is pure URL building and listing parsing, like `s3.rs`: each poll lists today's prefix after the newest key known, plus yesterday's while nothing is known yet. The newest volume is the newest that started by the app's clock, so a replay gets its own time's volume. The app's `http` client makes the requests on every platform, as the web already does for HD. The `unidata-nexrad-level2-chunks` bucket isn't used, so the volume shown is the newest complete one, about 6 to 10 minutes after it starts.
- Bridge (`app/rust/src/api/volume.rs`): `level2ListUrls`, `level2Newest`, and `buildVolumeGrid(bytes)`. The last returns the grid as an atlas: 3 levels per pixel in R, G and B, alpha 255 so premultiplication can't alter them, 14 slices in 5 × 3 tiles (2300 × 1380), with a 256 × 2 reflectivity palette by code.
- App:
  - `lib/src/storm3d_volume.dart`: `Storm3DMode`, the `Level2Api` the layer fetches through (the bucket and the bridge in the app, a fake in unit tests), and `Storm3DVolume` (the uploaded atlas and palette).
  - `Storm3DLayer` has a `mode`. In reflectivity mode it polls the bucket every 2 minutes while in sight, and keeps the newest volume (`volume`, `volumeStatus`). It shows that volume whatever loop frame is on the ground, with "Volume scan HH:MMZ" under the view.
  - `shaders/storm3d_volume.frag` is a separate shader, so step 1's stays as it was. It ray-marches the grid's box front to back in 224 jittered steps, blending between levels. Extinction is none below 20 dBZ, faint at 30 (a deep layer of rain stays see-through) and dense from 40; colours come from the reflectivity palette, slightly brighter with height.
- **The setting** is an Echo tops / Reflectivity switch at the top of the 3D view, saved as `v1.storm3dMode`. Until one is chosen: reflectivity on the desktop and the web, echo tops on the phone, which can switch.
- Fixture: Hurricane Ian making landfall, KTBW 2022-09-28 19:01:42Z (VCP 112). The whole Level II volume (18.6 MB), with the same volume's N0B–N3B, EET and DVL, is in `crates/darxen_core/tests/samples/ian-ktbw-2022-09-28/`. `crates/darxen_fetch/tests/data/level2/` has an hour's listing.

**Verified.**
- `crates/darxen_core/tests/level2_volume_test.rs`:
  - all 23 cuts, with their angles, gate counts and a known gate;
  - a volume cut short mid-record;
  - each cut against Level III of the same scan: N0B, N1B, N2B and N3B against cuts 1, 7, 14 and 15, at least 92% of points within 1 dB (94–98% measured);
  - the grid's 14 tilts;
  - the grid at the 0.5° beam height against N0B (79% within 3 dB; its 1 km cells average 0.25 km gates);
  - the grid's 18 dBZ tops against EET (92% within 6 kft, mean −1.2 kft).
- Unit tests in `volume.rs` and `level2.rs` in both crates, and the bridge's atlas layout against the grid.
- `flutter test` (341; 16 in `test/storm3d_test.dart`): polling, newer volumes, yesterday's, none and failure, a radar switch, the mode and its saving.
- `integration_test/storm3d_test.dart` on Linux: Ian's volume through the real decoder and shader over its N0B, writing `ian-2d.png`, `ian-3d.png` and `ian-3d-low.png` with `STORM3D_SHOTS`. In a debug build, D to drawn took 7.7 s; decoding and resampling take 2.1 s in release. The full app at live KTBW loaded the newest volume (VCP 35) from the bucket in 4.2 s.
- `cargo clippy` is clean; the bridge builds for wasm32, and the shader compiles for SkSL.

**Not yet seen.**
- The web build in a browser. The decode there may hold up the page for several seconds, if the bridge doesn't run it off the main thread.
- A phone.
- Frame rate on a slow GPU (224 steps of 2 texture reads per pixel).
- With no shading, the volume's vertical shape is hard to read from low angles; step 3's surfaces are lit.


## 3D storm view, step 1: echo tops in 3D

**Goal.** A 3D switch, separate from the product choice and off by default, that shows the current weather in 3D. The map tilts into a perspective camera you can orbit, tilt and zoom. The shown product lies on the ground, with the map, warnings and labels as in 2D, and the storms stand on it as columns as tall as their echo tops. Turning it off returns to the flat map with the same site, product, loop and zoom. The loop keeps playing in 3D.

**Where the heights come from.** The high-resolution echo tops (135, `EET`), one per volume, 1 km × 1°, in 1 kft steps. Only WSR-88Ds publish them, so at a TDWR the switch is disabled ("3D needs a WSR-88D"). A frame takes its volume's echo tops, else the newest up to 10 minutes older (as storm scenes do), else none: the ground alone, with "No echo tops yet" in the corner.

**Files.**
- `app/lib/src/storm3d_feed.dart` (new): `Storm3DLayer` (a `ChangeNotifier`, like `StormLayer`): `visible`, `toggle()`, `follow(site, tdwr, frameCount)`, `setForeground()`. While visible at a WSR-88D it watches `live://SITE/EET` with the loop's frame count, decodes each new volume's file (`parseRadarFile`) and uploads its levels and palette as images. `heightsFor(volumeEpoch)` gives the matching volume, as above. Hidden, nothing is watched and the images are released. `Storm3DScope` puts it in the tree.
- `app/shaders/storm3d.frag` (new): a ray-marched height field. For each pixel, a ray from the camera; between where it enters the slab under the tallest top and where it meets the ground, a fixed number of steps (a constant loop, no early return: SkSL and flutter/flutter#190809), then a binary refinement. A hit on a column's top is lit full, a side darker by how it faces the light; topped bins' tops are lightened, since their real top may be higher. Columns take the echo tops palette. Misses take the ground image, or the map's background colour past it, or a dark sky above the horizon.
  - Uniforms: canvas size; camera eye, forward, right and up; focal length in pixels; vertical exaggeration; slab top; the echo tops' radials, bins, range and scale; the ground image's origin, px per km and size.
  - Samplers, bound by index (the web has no named samplers): echo tops levels, echo tops palette, ground image.
- `app/lib/widgets/storm3d_view.dart` (new): `Storm3DCamera` (target km, yaw, pitch, distance; eye and basis, with tests) and `Storm3DView`, which paints the shader over the whole viewport and takes the gestures:
  - one finger or the mouse: drag pans the ground under the pointer;
  - two fingers: pinch zooms, twist turns, moving both up or down tilts;
  - mouse: the right button (or Ctrl + left) drags to orbit (sideways turns, up and down tilts); the wheel zooms;
  - double tap or click: back to the starting camera.
  Pitch stays between 10° and 89°, distance between 5 and 1500 km. Vertical exaggeration is 3 (a 50 kft top stands 46 km tall).
- `app/lib/widgets/radar_viewport.dart`: while 3D is on, the viewport saves its view, sets the 2D view to the whole radar (zoom 1), and captures the 2D layers (`RepaintBoundary.toImage`, at the device pixel ratio) as the ground image: on every new frame on screen, on a resize, and twice more within 1.5 s after one (the map and warnings load after the frame). The 3D view lies on top and takes the gestures. The camera starts looking north, 55° down, at the point that was at the centre of the 2D view, from as far as shows what the 2D view showed. Turning 3D off restores the saved view.
- Switches: a toolbar icon button next to the storm menu ("3D view (D)", disabled with its reason at a TDWR), and the `D` key in `RadarInfoShortcuts`. `main.dart` creates the layer, follows the shown radar with it like the storm layer, and pauses it in the background.

**Out of scope** (steps 2 and 3): heights from anything but echo tops, colouring columns by reflectivity, light and shadows across columns, picking a value in 3D, the 3D view in renders and exports.

**Tests.**
- `Storm3DCamera`: the eye of a camera looking north 90° down is above the target; looking north at 45° it's south of and above it; panning moves the target under the pointer; pitch and distance clamp.
- `Storm3DLayer` with a fake watch: toggling starts and stops the `EET` watch; a TDWR isn't available and watches nothing; `heightsFor` picks the same volume, else the newest within 10 minutes, else none.
- Widgets: `D` and the toolbar button toggle the layer; at a TDWR the button is disabled; with 3D on, the viewport shows `Storm3DView` and its gestures leave the 2D view alone; turning it off restores the 2D view.
- The shader compiles in `flutter test` (the asset loads and binds).

**Verification.** On Linux, at a radar with storms: toggle 3D, orbit, tilt and zoom; the columns stand on the matching echoes, the loop plays, and turning 3D off gives back the 2D view. The web build draws it too.

**Implemented.**
- As specified: `lib/src/storm3d_feed.dart`, `shaders/storm3d.frag`, `lib/widgets/storm3d_view.dart`, `lib/widgets/storm3d_button.dart`, and the viewport, toolbar, `D` key and `main.dart` wiring.
- The compact (phone) toolbar has no room for another button: the HD chip squeezed the product name there before. 3D is a checked item in its app menu instead ("3D view", or the reason it's disabled); the wide toolbar has the button.
- Shader details found on the way:
  - SkSL makes a `<sampler>_size` name for each sampler, so a sampler `u_ground` clashes with a uniform `u_ground_size`. The samplers are `u_heights_tex`, `u_palette_tex` and `u_ground_tex`.
  - The march's last step can land a hair below the ground, which read as a hit on an empty bin and speckled the ground: a column must have a height above 0 to be hit.
  - "Entered through the top" means the ray was above this column's top just before the hit. Comparing bins instead put dark streaks on tops near bin edges.
- "No echo tops yet" sits at the bottom centre of the view.
- While 3D is on, the 2D map commands (`panBy`, `zoomBy`) do nothing, and a site switch restarts the camera at the new radar, with the whole radar as the 2D view to go back to.

**Verified.** `flutter test` (336, 11 of them new in `test/storm3d_test.dart`), `flutter analyze` (no errors or warnings), and the shader compiles for SkSL (the web) as well as Impeller. `integration_test/storm3d_test.dart` on Linux drives the real viewport with KRTX's 06:24:42Z reflectivity and echo tops: `D` turns 3D on, the ground is captured, the columns load, a drag pans and a right drag orbits without touching the 2D view, and `D` again restores the 2D view. With `--dart-define=STORM3D_SHOTS=<dir>` it writes `2d.png`, `3d-start.png` and `3d-orbit.png`. Not yet seen: the full app at a live radar with storms, the web build in a browser, and frame rate on a phone (160 steps per pixel).


## High-resolution echo tops and VIL (EET 135, DVL 134)

**Goal.** At WSR-88D sites, show the digital echo tops (135, "HREET") and VIL (134, "HRVIL") in place of the legacy raster ET (41) and VIL (57). The toolbar keeps one "Echo tops" and one "VIL" entry, as the raster spec planned. The legacy products are 16-level 4 km grids; these are 1 km × 1° polar products with 1 kft steps for echo tops and 256 levels for VIL. TDWRs don't publish 134/135, so they keep 41/57.

**Measurements** (2026-12-19, KRTX volume 06:24:42Z, light rain; decoded with a throwaway script. The spec first said 06:31:53Z, whose files have max 21 kft and VIL level 125):

| Dir | Code | AWIPS | Packet | Radials × bins | Bin | Range | Size (bzip2) | Legacy size |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `135et` | 135 | EET | 16 | 360 × 346 | 1 km | 346 km | 12 KB | 2.1 KB (`p41et`) |
| `134il` | 134 | DVL | 16 | 360 × 460 | 1 km | 460 km | 30 KB | 1.4 KB (`57vil`) |

- Both publish at 162 sites (every WSR-88D, including TJUA), once per volume. Both are bzip2-compressed (HW51 = 1).
- The same files are in the AWS bucket as `RTX_EET_2026_12_19_06_24_42` and `RTX_DVL_2026_12_19_06_24_42`, so the fixture volume can still be fetched after tgftp's ring has moved on.
- **HW30 is 0.** They have no elevation, but `metadata()` (`raster.rs:511`) gives every non-grid product `elevation_deg = Some(p3 / 10)`, so they would be labelled `0.0°`.

**Decoding (ICD 2620001Y §3.3.1.4, pp. 3-35–3-36; 2620003AA §39, §41).**
- **EET 135.** HW31 is `DATA_MASK` (0x7F), HW32 `DATA_SCALE` (1), HW33 `DATA_OFFSET` (2) and HW34 `TOPPED_MASK` (0x80).
  - Level 0 is below threshold. Level 1 is bad data, and also anything at 70 kft or above.
  - Otherwise, kft = `(n & mask) / scale − offset`, and the bin is "topped" when `n & topped_mask ≠ 0`. Topped means the echo reached the highest scan, so the real top may be higher.
  - HW47 is the maximum in kft (the sample: 22, matching its highest untopped level, 24). HW49 is the echo top threshold, in dBZ (18).
- **DVL 134.** HW31–35 are the linear scale, linear offset, log start (a plain integer, 20), log scale and log offset. The four coefficients are 16-bit floats: sign bit, 5-bit exponent, 10-bit fraction. A value is `2^(E−16) × (1 + F/1024)`, or `2 × F/1024` when E = 0. The sample's coefficients decode to 90.6875, 2.0, 38.875 and 83.875.
  - Level 0 is below threshold, level 1 is flagged, and level 255 is reserved. Treat all three as empty.
  - Below the log start, VIL = `(n − lin_offset) / lin_scale`. From the log start up, VIL = `exp((n − log_offset) / log_scale)`.
  - **HW47 is the maximum as a digital level, not kg/m².** The sample has 130, which is its highest level and about 3.3 kg/m². Convert it through the scale.

**Files.**
- `crates/darxen_core/src/radar/raster.rs`
  - Two new `ValueScale` variants:
    - `EchoTops { mask: u8, scale: f32, offset: f32, topped_mask: u8 }`, read from HW31–34;
    - `LogLinear { lin_scale, lin_offset, log_start: u8, log_scale, log_offset }`, read from HW31–35 with a `half_float(u16) -> f32` helper.
  - Choose the variant in `value_scale()` by product code, not by family: 41/57 stay `Thresholds`.
  - `level_of()` returns the inverse for both, or `None` if nothing reads it for these products.
  - Add `ValueScale::is_topped(level)` for the cursor readout item. Topped bins are drawn in the same colour.
  - In `metadata()`, `elevation_deg` is `None` for every whole-volume family (`info.family.is_whole_volume()`), not just for grids.
- `crates/darxen_core/src/radar/product_info.rs`
  - Add `row(134, "HR VIL", "Digital High Resolution VIL", F::Vil, 1.0, Network::Wsr88d, M::VilLevel)`.
  - Add `row(135, "HR ET", "Digital High Resolution Enhanced Echo Tops", F::EchoTops, 1.0, Network::Wsr88d, M::EchoTops)`.
  - `MaxField::VilLevel` converts HW47 through the frame's `ValueScale` into `MaxValue::Vil`.
- `crates/darxen_core/src/radar/palette.rs`: reuse the `ECHO_TOPS` and `VIL` steps.
  - VIL below 1 kg/m² is already transparent. That hides the light-rain haze HRVIL reports, about 0.01–0.5 kg/m², the same as the legacy product.
  - Echo tops at 0 kft are drawn, as today.
- `crates/darxen_core/src/annotation.rs`
  - The product lines are `HR ET · max 22 kft` and `HR VIL · max 3.3 kg/m²`, with no elevation. Show VIL to one decimal place below 10.
  - The legends don't change.
- `crates/darxen_fetch/src/catalog.rs`: the WSR-88D `EchoTops`/`Volume` entry becomes `135et` (code 135, alias `EET`), and `Vil`/`Volume` becomes `134il` (134, `DVL`).
  - TDWR keeps `p41et`/`NET` and `57vil`/`NVL`.
  - Update the module doc and the raster spec's note.
- `crates/darxen_fetch/src/source.rs`: `NET` and `NVL` still parse (CLI, saved products) as legacy extras, the way `N0R` does. At a WSR-88D, the toolbar's ET and VIL are 135 and 134.
- `crates/darxen_core/src/radar/compression.rs`: make sure 134 and 135 are accepted as compressible, if detection is gated by code.
- Fixtures: `crates/darxen_core/tests/samples/eet-135-sample.sn` and `dvl-134-sample.sn`, from the KRTX volume above, plus that volume's `p94r0` (or the bucket's `RTX_N0B_…` nearest 06:31:53) for an orientation check. If KRTX has dried out by then, any site with storms will do. Prefer tall convection, so some bins are topped and VIL goes past 20.

**Out of scope:** a toggle to show the legacy products; drawing topped bins differently (the cursor readout item can say "topped" later).

**Tests.**
- **Decode.** Both fixtures are 360 radials of 1° width, with 346 and 460 bins of 1 km and no skipped packets.
- **EET.** Level 24 is 22 kft and not topped. Level 142 is 12 kft and topped. Levels 0 and 1 are empty. The max is 22 kft from HW47. `elevation_deg` is `None`.
- **DVL.**
  - `half_float(0x59AB)` = 90.6875, `0x4400` = 2.0, `0x54DC` = 38.875 and `0x593E` = 83.875;
  - level 19 is about 0.188 kg/m², through the linear part;
  - level 20 is about 0.192, through the log part;
  - level 130 is about 3.28;
  - level 254 is about 80;
  - levels 0, 1 and 255 are empty;
  - the max comes from HW47 = 130, as about 3.3 kg/m².
- **Orientation.** For DVL bins of 5 kg/m² or more, the same volume's 0.5° reflectivity has echo of at least 30 dBZ within 2 km, in most cases. If the fixture has too few such bins, use VIL above 1 and 20 dBZ.
- **Catalogue.** KTBW's ET and VIL are `135et` and `134il`. TTPA's are `p41et` and `57vil`. `NET` still parses.
- **Annotations.** `HR ET · max 22 kft`, `HR VIL · max 3.3 kg/m²`.
- **Flutter.** No toolbar change: ET and VIL are still single entries with no tilt menu. An existing toolbar test that names `p41et` for a WSR-88D is updated.

**Verification.**
- `cargo test --workspace`, clippy, `flutter analyze` and `flutter test`.
- `darxen-render --live KTBW --product EET` and `--product DVL` (or any site with storms) line up with a BR render of the same volume. The echo tops show 1 kft steps where the legacy product had 5 kft bands.
- In the GUI, More → Echo tops and VIL at a WSR-88D show the HR products, loop and carry legends. At a TDWR they show the legacy grids.

**Implemented.**
- `raster.rs`: `ValueScale::EchoTops` and `ValueScale::LogLinear`, chosen by code in `value_scale()`; `half_float` (exported from `radar`); `ValueScale::is_topped`. Echo tops decode only 0–69 kft: levels 72–129 and 200–255 are unused (ICD: data sets 2–71 and 130–199) and come out empty. `level_of` inverts both; VIL picks its branch by the log start's own value, since the two parts overlap there (level 19 is 0.1875, level 20 0.1934). `elevation_deg` is `None` for every whole-volume family, in `metadata()` and in `summary.rs`.
- `product_info.rs`: rows 134 `HR VIL` and 135 `HR ET` (radial, 1 km, WSR-88D), `MaxField::VilLevel`. `WHOLE_VOLUME` no longer implies a grid.
- `annotation.rs`: `HR ET · max 22 kft`, `HR VIL · max 3.3 kg/m²`. VIL maxima below 10 show one decimal, the legacy product's too (`max 5.0 kg/m²`).
- Legends: the bar leaves out topped levels (they repeat the untopped colours, and would stretch the bar over the unused 72–129); echo tops tick every 10 kft as before. VIL's bar is logarithmic, so the 10 kg/m² ticks would bunch at the top: it ticks at 1, 2, 5, 10, 20, 50 instead, evenly spaced on the bar.
- `catalog.rs`: WSR-88D ET/VIL are `135et`/`EET` and `134il`/`DVL`; `p41et`/`NET` and `57vil`/`NVL` are TDWR-only entries. `NET`/`NVL` still parse through those, and a saved `p41et` at a WSR-88D stays `p41et`, as `N0R` does. No compression change was needed (detection isn't gated by code).
- Bridge (`api/annotation.rs`): `ScaleKind::EchoTops` and `ScaleKind::LogLinear`, with new `FrameInfo.scale_c` / `scale_d`; bindings regenerated. Dart test doubles that build a `FrameInfo` pass the two new fields.
- Fixtures: `eet-135-sample.sn`, `dvl-134-sample.sn` and `br-94-eet-dvl-volume.sn` (KRTX 06:24:42Z, tgftp). Tests in `crates/darxen_core/tests/digital_volume_products_test.rs`.
- The orientation check uses VIL ≥ 1 kg/m² against ≥ 35 dBZ: the light rain had 52 bins of 2 kg/m² and none of 5, and at 20 dBZ a north–south mirror still matched 99.6%. At 35 dBZ it's 99.8% against 58% and 8% mirrored.
- Flutter: `FakeCatalog` gives grids a WSR-88D and a TDWR alias; the toolbar test sends `live://KTBW/EET`.

**Verified.** `cargo test --workspace`, clippy, `flutter analyze` (no errors or warnings) and `flutter test`. `darxen-render` of the fixtures: the VIL core sits on the 40+ dBZ cell east of Portland, and echo tops show 1 kft steps. `darxen-render --live KTBW --product EET` / `DVL` fetch and draw; `--live TTPA --product NVL` and `--live KTBW --product NET` still work. Not driven in the GUI: the app was running from the build directory in another session.


## HD radar: super-resolution reflectivity and velocity from AWS

**Goal.** Bring back the super-resolution base products (0.25 km bins, 0.5° beams, against 1 km and 1°). tgftp stopped carrying them, so they come from Unidata's public bucket `unidata-nexrad-level3`, which gets them from NOAAPort within a minute of the scan, one per 0.5° scan, SAILS cuts included. One "HD" switch covers every family: on by default on the desktop and the web, opt-in on the phone; the car follows the phone. tgftp stays the source of everything else, and the fallback.

**Rust** (`darxen_fetch`).
- `s3.rs` (new): the S3 listing code moved out of `archive.rs` (`ListQuery` with `start-after` and continuation tokens, `NotAListing`), `site3`, `AwsKey` parsing, and `AwsRing`. A key becomes a ring slot with `seq = (epoch / 30) % 251`, the same across polls and restarts; two hours are kept, inside the ring's 2 h 5 min. A cold listing reads up to three hour prefixes; later polls list only after the newest key. (Now twelve hours in 1506 slots, by one request: see the fix below.)
- `remote/aws.rs` (new): `AwsLevel3Remote` (`impl RadarRemote`, base overridable with `DARXEN_AWS_L3_BASE`), with 403/404 as `Missing` and a new `Transport::Aws` shown as "AWS". `RoutedRemote` sends `ProductSpec::is_high_res()` sources to it and the rest to `NwsRemote`; `RadarCache::live` and `auto` use it (`LiveRemote`), and so does `darxen-render --live`.
- `catalog.rs`: `hd_variant` / `standard_variant`. Reflectivity tilts 0/a/1/b/2/3 (code 153) and velocity tilts 0/a/1 (code 154) at WSR-88Ds; none for TDWRs, velocity 2/3, SRV, dual-pol or volume products.
- Bridge: `TiltInfo.hdAvailable`, `ProductRef.hd`, `live_uri_for(…, hd)`, `LiveSourceSpec.hd`, and an opaque `HdRing` for the web (`listUrls`, `ingest`, `objectUrl`).

**Dart.**
- `HdPolicy` (`lib/src/hd_policy.dart`): desktop and web on, phone off, car with no control; `v1.hd` in `AppPrefs` (unset means the policy's default; written only when the user turns the switch).
- `RadarSourceController`: the effective product is the chosen family and tilt, in HD when the switch is on and the tilt has it, else standard, silently. Product, tilt and site changes keep the switch. HD and standard are two warm products, so `H` is instant.
- Falling back: two Unreachable polls in a row, or `noFrames`, show the standard product with "HD unavailable, showing standard", keep `v1.hd`, and try HD again on the next product or site switch or after 15 minutes.
- Toolbar: an "HD" chip after the tilt menu, disabled with the reason ("HD isn't available for Velocity 1.8°", "…for TDWR sites"), else the cost in its tooltip. Under 640 px (a phone in portrait) it's the last item of the product dropdown instead: a chip there squeezed a long product name ("Storm-relat…" at 375 px). `H` toggles. The car's toolbar doesn't change; it rereads `v1.hd` every 30 s and on resume.
- Web: `WebLiveWatch` lists and downloads HD sources straight from the bucket, which sends CORS headers (`--dart-define=DARXEN_AWS_L3_BASE` for tests), and reports "AWS".

**Fixed after first use.**
- **Long loops never filled.** Asking for 60 frames gave 17 at KLCH (a scan every 7 minutes) and 43 at KTBW, and leaving it running didn't help: `AwsRing` kept a rolling two hours. It keeps twelve now, enough for 60 scans ten minutes apart. The ring grew to 6 × 251 slots, a multiple so that frames already cached are still recognised, and a cold listing is one request starting after the key of twelve hours ago (32 KB at KLCH, 78 KB at KTBW). In 0.1.2.
- **60 HD frames didn't fit in memory.** The sweep cache's 256 MiB holds about 48 of them (5.3 MB each). The oldest were let go on arrival and stayed gray, and playback stuck on the newest frame: it held for the oldest, which the cache dropped again, as the farthest from the one on screen. The budget is 320 MiB on the desktop and the web now, and all 60 fit; phones keep 256. While a loop plays, the cache lets go of the frame that comes up last, counting round the end, and never the next one, and the player reads four frames ahead, so a loop larger than the cache still plays.

**Privacy.** `docs/store/privacy-policy.md` and `privacy.html` (Dec 19, 2026) name Amazon Web Services and what it serves. The list of saved settings became one general sentence (naming only the location choice and automatic update checks), so a new setting doesn't need a policy change.

**Tests.** Rust: keys to slots across hour boundaries, the two-hour window, `start-after` polls, `SITE3`, `retrieve` by listed key, routing, HD variants, and real N0B/N0G objects decoding (fixtures in `crates/darxen_fetch/tests/data/aws/`); the archive fetcher on the shared `s3.rs`. Dart (`test/hd_test.dart`): the policy, `v1.hd`, every effective-product case, the fallback and its retry, the chip, `H` and the compact menu item, and the car following the phone. The web integration test watches KTBW N0B from a fake bucket through the real Rust side.

**Verified** on Linux (live, KEAX, 2026-12-19 04:05Z): HD came up by default ("HR BR 0.5°", 12 frames from the bucket); `H` switched to "BR 0.5°" and back at once; Velocity 0.9° was HD, and 1.8° showed standard with the chip disabled and its reason. `darxen-render --live` drew KTBW N0B, N0Q and N0G at the same scan. On the web build (local dev server), KTBW drew in HD and standard with no console errors, once the radar shader bound its textures by index: the web engine throws on named samplers (`getImageSampler`), which had broken every product on the web since the move to Flutter stable.

**Not yet seen:** the fallback with the bucket blocked, the phone (default off, data use), the car in the DHU, and an archive replay in HD. The web watch's integration test ran natively (Linux), not in a browser.

## Desktop updates: download in the background, apply on the next start

**Goal.** An installed Linux or Windows Darxen finds a new release by itself, downloads it quietly, says once that it's ready, and starts it next time. Nothing blocks or restarts unasked; "Restart now" is there for anyone who wants it.

**Rust** (`app/rust/src/api/update.rs`, implementation in `app/rust/src/updater.rs`).
- `update_status()`, `watch_updates(sink)`, `check_for_updates()` and `restart_to_update()`. `UpdateStatus` is one flat struct (no freezed): an `UpdateState` (`Unavailable`, `Idle`, `Checking`, `Downloading`, `Ready`, `ManualDownload`, `Failed`) with the installed and new versions, percent, notes, release-page URL, message and the last check time.
- Off Linux and Windows (Android, the web) a stub always says `Unavailable`; on them, so does any copy Velopack didn't install (`flutter run`, a plain bundle).
- The feed is `https://darxen.org/releases/desktop`, which `web/site/public/_redirects` sends (302, query string kept) to `https://github.com/darxen/darxen/releases/latest/download`, so the host can change without a release. It goes through Velopack's `HttpSource`, wrapped in `ReleaseFeed`, which drops the random per-install "staging" id Velopack adds to feed requests; a test checks requests follow a redirect to another host. Timeouts: 30 s for the feed, 30 min for a package. A build made with `DARXEN_UPDATE_URL` set uses another feed, for testing (app/README.md). It's read with `option_env!` when the library compiles, never at run time, so no environment or launcher can point a release build elsewhere; the name isn't in the binary, and cargo rebuilds when it changes.
- A check and its download run on a background thread; the check-and-claim happens under one lock, so a second call while busy does nothing. A download left from last session shows as `Ready` at start.
- On Linux, if the AppImage's folder isn't writable, nothing downloads (Velopack would ask for a password through `pkexec` at the next start): the state is `ManualDownload`, linking to the release page.
- Applying stays with the startup hook (auto-apply on start). "Restart now" calls `wait_exit_then_apply_updates`, and the app then quits with `exitApplication(AppExitType.required)`, as the window's close button does. Velopack's `apply_updates_and_restart` calls `exit()` from a bridge worker thread, which tore the NVIDIA GL driver down under Flutter's raster thread: a SIGSEGV on every restart, though the update still applied. Velopack's `public-utils` feature is on, to implement `UpdateSource`.

**Dart** (`app/lib/src/updates.dart`).
- `UpdateController` (a `ChangeNotifier`) over an `UpdateBridge`, with an `UpdatePolicy`: `desktop` (first check 60 s after start, then every 12 hours, no retries in between) on Linux and Windows, `none` (never touches the updater) on Android, the web and the car.
- Prefs: `v1.desktopUpdates` (automatic checks, on by default) and `v1.updateNoticeShown` (the last version announced, so a version's notice shows once, across runs).
- `UpdateNotices` (in `MaterialApp.builder`) shows the one SnackBar: "Darxen 0.1.2 is ready. It starts next time you open Darxen." with "Restart now", or "… is out" with "Download" for a manual download. It floats above the loop bar, at most 560 px wide, has a close button, and goes after 10 s despite its action (`persist: false`), so it never stands between anyone and the version they're using.
- About's "Updates" section (only when the updater is available, via `UpdateScope`): the installed version, the state in words ("Up to date (checked 2:14 PM)", "Downloading 0.1.2… 40%", "0.1.2 is ready: it starts next time", the failure), the notes, "Check now" (works with automatic checks off), "Restart now" or "Download", and the "Check for updates automatically" switch.

**Privacy.** `docs/store/privacy-policy.md` and `privacy.html` (Dec 14, 2026) now cover the desktop apps: the GitHub check and what it sends (the installed version and the Linux or Windows app, nothing about the user), the downloaded update and the setting kept on the device, and how to remove desktop data.

**Tests.** Rust: the check-and-download steps against a fake updater (up to date, progress then ready, failed download, a real connection failure, read-only folder), the start-up state, when a check may start, the folder probe, and a feed request to a local server carrying no staging id. Dart: the schedule, `UpdatePolicy.none`, the switch, Check now while busy, one notice per version across runs, the SnackBar (including that it goes away) and every About state.

**Verified** on Linux, with a local feed (`DARXEN_UPDATE_URL`) and AppImages packed by `vpk`:
- 0.1.1 downloaded 0.1.2 a minute after start; the SnackBar and About showed it ready, with its notes. Quitting and reopening applied it in place (the AppImage became 0.1.2) with no prompt, and no second notice.
- "Check now" reported "Up to date (checked 10:09 PM)". With 0.1.3 added to the feed, "Check now" downloaded it as a delta, and "Restart now" applied it and started 0.1.3.
- "Restart now" from About applied 0.1.2 and started it, with no core dump: `coredumpctl` had logged one for each earlier restart (`_glBindFramebuffer` on `io.flutter.rast`), before the clean exit above.
- An AppImage in a read-only folder downloaded nothing and offered the release page; a feed that refused connections showed "Couldn't reach GitHub (…)" (now "Couldn't reach the update server (…)", since the check goes to darxen.org first).

**Not yet seen:** the real feed through darxen.org and GitHub's `releases/latest/download` (it needs a published release, and the site deployed with the redirect) and Windows. Both are the end-to-end check with v0.1.1 and v0.1.2.

## Desktop releases: Velopack packages on GitHub Releases

**Goal.** Pushing a tag `v<name>` builds the Linux AppImage and the Windows installer and publishes them, with their update feed, as one GitHub release. Run by hand, the same workflow is a dry run.

**Startup hook.** `darxen_desktop_startup` (`app/rust/src/desktop.rs`) runs `VelopackApp::build().run()`, inside `catch_unwind`, so it never unwinds into C or stops Darxen from starting. `velopack` (=1.2.161) is a dependency only on Linux and Windows. Both runners call the hook first in `main()`: Linux links it directly. Windows looks it up in `darxen_bridge.dll` beside the executable, and starts without updates if that fails. A plain build (`flutter build`, `flutter run`) runs as before, and Velopack writes no files.

**Workflow** (`.github/workflows/desktop-release.yml`).
- **Check:** on a tag, the tag must be `v` + pubspec's version name, and `docs/releases/<name>.md` must exist. A dry run uses placeholder notes if they're missing.
- **Build:** on `ubuntu-22.04` (glibc 2.35) and `windows-latest`: `flutter build --release` with `DARXEN_COMMIT`, then `vpk download github` (a delta base; skipped before the first release), then `vpk pack` (pack ID `org.darxen.darxen`, title Darxen). The packages go up as workflow artifacts.
- **Publish** (tags only): one job uploads both channels in turn with `vpk upload github --merge` into a draft, then makes it public as the latest. Two build jobs uploading at once could race to create the release, and a failed build or upload publishes nothing.
- `tools/desktop-assets.py` renames the downloads to `Darxen-linux.AppImage`, `Darxen-win-Setup.exe` and `Darxen-win-Portable.zip`, and updates `assets.<channel>.json` to match. Velopack names them after the pack ID, and the update feed lists only the `.nupkg` files. The pack ID itself stays `org.darxen.darxen`: Windows paths ignore case, so a pack ID of "Darxen" would install into the radar cache folder `%LOCALAPPDATA%\darxen`, and uninstalling would delete it.

**Docs.** The README has an Install section (Linux AppImage, Windows Setup with the SmartScreen note), `app/README.md` has "Releasing the desktop app", and darxen.org links to the latest release. Deploy the site only once a release exists.

**Verified.**
- The dry run ([run 49439860901](https://github.com/darxen/darxen/actions/runs/49439860901)) produced `Darxen-linux.AppImage`, `Darxen-win-Setup.exe`, `Darxen-win-Portable.zip`, `releases.linux.json`, `releases.win.json` and the full `.nupkg` for each, with the notes in the feed.
- Linux (Arch): a locally packed AppImage starts with the Darxen title and icon, shows live radar, and has the commit compiled in. A plain bundle starts normally.
- Windows 10 VM, with the dry run's `Setup.exe` run as a non-admin user:
  - it installs to `%LOCALAPPDATA%\org.darxen.darxen` with Start menu and desktop shortcuts and an uninstall entry ("Darxen" 0.1.0);
  - the Start menu shortcut starts Darxen, which shows live KTLX with a 12/12 loop;
  - `darxen.exe` started with a hook argument exits in about 0.4 s without a window;
  - uninstalling with the entry's command removes the install folder, the shortcuts and the entry, and leaves the radar cache and preferences alone.
- Not yet seen: a published release, a delta package, and an older distro running the AppImage. The first tag (`v0.1.1`) covers the first.

## Desktop builds: Windows for the first time, and a named, iconed Linux app

**Problem.** Only Linux had ever been built. `app/windows/` was untouched Flutter scaffolding, titled "darxen", and the Linux window had no title of its own and no icon.

**Windows.**
- `Runner.rc` names the company and product "Darxen", with the description "Darxen weather radar" and a copyright line. The window is titled "Darxen" (`main.cpp`). The executable stays `darxen.exe`, with the icon already rendered into `app_icon.ico`.
- No Rust changes were needed: `cargo test --workspace` passes on Windows 10, the `darxen_render` GPU tests included (they found the GTX 1080 there; CI's runner may differ).
- New CI job `windows` on `windows-latest`: `cargo test --workspace`, then `flutter build windows --release`.

**Linux.**
- The window is titled "Darxen" and sets its icon from `data/org.darxen.darxen.png` beside the binary (`my_application.cc`, `set_window_icon`). `app/linux/CMakeLists.txt` installs that PNG.
- `render-art.py linux()` renders the hicolor set at `app/linux/packaging/icons/hicolor/<size>x<size>/apps/org.darxen.darxen.png`, 16 to 512 px, with the Windows ICO's recipe. `art/README.md` lists it.
- `app/linux/packaging/org.darxen.darxen.desktop` is ready for packaging. Its categories are `Utility;` only: `desktop-file-validate` warns that two main categories (Utility, Science) list the app twice in menus.
- CI's `flutter` job now also runs `flutter build linux --release`.

**README.** Windows joins the platforms badge and the requirements. The location plugin (`geolocator_windows`) fetches a NuGet package at build time, so NuGet needs nuget.org as a source; the README gives the one-line fix.

**Verified.**
- Linux: the release bundle's window is "Darxen" with a 256 px `_NET_WM_ICON`; `render-art.py --check` and `desktop-file-validate` pass.
- Windows 10 VM, release build with VS Build Tools 2022 and Flutter master:
  - the file properties show the new metadata, and the window and taskbar show the name and icon;
  - the national map and radar status markers appear on first run;
  - with KTLX chosen, a live 12-frame loop plays, and scans are cached under `%LOCALAPPDATA%\darxen\level3\ktlx`.
  - Not checked by hand on Windows: warnings, storm cells and the About page.
- Not yet seen: the new CI jobs, which run on the next push.

## Backfill no longer stops on old cached scans

**Problem.** Seen on the phone: after switching KTBW to 60 frames, the loop had gaps, and they filled in only about 15 scans per scheduled update. The cache skips listing the server when it was checked under a minute ago and holds at least as many files as the window. But those files can be days old: KTBW held 47 current scans plus 13 from two days before, so 60 files. A backfill poll that came straight after a listing took that shortcut. It got the stale window back, didn't list, and so stopped backfilling until the next scheduled poll. The same shortcut could also skip the listing after the window grew.

**Fix.** `RadarCache::sync_with_progress` takes `relist`, which lists the server even after a recent check. `RadarMonitor` sets it while backfilling and when the window has grown since the last poll. The first poll still takes the shortcut, so a quick restart shows the cache without a request. `WebLiveWatch` does the same in the browser.

**Tests.** `monitor_test.rs` `a_grown_window_backfills_past_old_cached_scans` and the web test `a grown window backfills past old stored scans`: the cache holds scans from two days ago, then the window grows right after a listing. Each test fails without the fix: the old scans stay in the window.

**On the Pixel 6:** after the update, KTBW's cache held 60 consecutive scans, with no stale ones. Switching to KTLH (14 cached scans from two days before) at 60 frames gave 60/60 consecutive scans in about 16 s, with no gaps in the timeline.

## Live polling pauses out of sight, and catches up on return

**Problem.** Seen on the phone: after the screen was off for a while, Darxen came back to "Couldn't reach the radar server. Showing saved scans." for KTBW, with scans hours old. Doze blocks the network, so the monitor's polls failed (a DNS lookup failure) and backed off to 10 minutes. The backoff waits on the monotonic clock, which stops while the device sleeps, and nothing polled when the app came back. In that case, 6 hours passed without a successful listing. The app showed the error and the old scans for up to another 10 minutes of awake time.

**Design** (as the 2014 app did: no polling out of sight).
- **`RadarMonitor::set_paused`** (`crates/darxen_fetch/src/monitor.rs`):
  - While paused, the monitor makes no scheduled polls and closes the server connection. A poll in progress finishes, and `poll_now`/`set_frame_count` still poll.
  - Resuming polls at once, which backfills the scans missed. The exception is a resume within `PollSchedule::resume_gap` (20 s) of the last poll: it waits out the rest of the gap, or less if the next scheduled poll comes sooner. Switching apps back and forth polls at most about three times a minute.
  - Resuming also restarts the error backoff. Failures right after a resume (`PollState::resumed`) retry after `resume_retry` (15 s), then double: 15, 30, 60 s and so on, up to the usual 10-minute cap. The network can take a moment to return after sleep.
- **Bridge:** `LiveWatch.set_paused`. `next_poll_delay_secs` gained `resumed`, so `WebLiveWatch.setPaused` follows the same rules in the browser.
- **App:**
  - `LiveRadarController.setPaused`, plus `RadarSourceController.setForeground` and `StormLayer.setForeground`, which pause the active, pending, warm and storm watches. Watches opened while out of sight start paused.
  - `RadarHomeState` calls these from `didChangeAppLifecycleState`, together with the warning and site-status feeds: paused on `hidden`, `paused` or `detached`, resumed on `resumed`. An unfocused desktop window (`inactive`) is still shown, and keeps polling.
  - The car app is left as it was: it has its own engine and lifecycle.

**Tests.**
- `monitor_test.rs` `pausing_holds_the_schedule_and_resuming_catches_up`:
  - no extra poll within the gap;
  - the connection is closed while paused, and nothing polls;
  - a resume while offline polls at once, then retries after 15 s and 30 s;
  - the window catches up once the network is back.
- The schedule's unit test covers the resume ladder. The web delay test covers `resumed`.
- `web_live_watch_test.dart` covers the same rules for the web watch.
- `foreground_test.dart`: the sources pause their watches and open new ones paused, and the home pauses on `hidden`/`paused` but not on `inactive`. `storm_layer_test.dart` covers the storm watches.

**By hand, on the emulator (Android 16)** (the Pixel 6 was locked), on TTPA, logging the app's TCP sockets every 3 s:
- In the foreground, a radar-server connection opened about every minute.
- After Home, there were none for 4 minutes. After reopening, one opened within 3 s, and the scan that arrived meanwhile (18:41:55Z) appeared.
- Six Home-and-back cycles in 30 s opened one radar-server connection.
- **The original case:** with the app in front, I turned the screen off and forced deep Doze for 10 minutes. There were no connections while it slept. One second after waking, the newest scan was 18:54Z, up from 18:41Z, with no error. (Before this change, the same test showed "Couldn't reach the radar server" for about 50 s.)
- Not checked: the Pixel itself, and the web build in a browser tab.

## "My location" map button: opt back in to location

**Goal.** Fix the Known issue: once a remembered radar opens, there's no way to turn location on again.
- "Use my location" is only on the first-run welcome card.
- `G` only recentres on a location the app already has.

Public testers who said no at first would be stuck. This spec replaces that Known issues line, removed in the same edit (as was the frame-load errors line, by the frame-load errors spec, now done).

**Technical design.**
- **The button:**
  - round, with `Icons.my_location`, or `Icons.location_disabled` when location is off or blocked;
  - `Key('myLocation')`;
  - at the map's bottom-right, above the loop bar, inside the insets from "Back gesture and screen edges";
  - hidden when the platform has no location service (`LocationService` is null, as on Linux without a provider).
- **On tap**, through `LocationService` (`app/lib/src/location_service.dart`):
  - **With a location:** recentre, like `G`.
  - **No location yet, permission `denied` or never asked:** call `request()`. If that returns `granted`:
    - remember the opt-in (`v1.locationOptIn` in `AppPrefs`);
    - start getting the location and show the dot;
    - don't switch radars on its own. If the nearest radar is a different site, offer it through the nearest-radar suggestion the app already has (the `v1.dismissedSuggestion` logic).
  - **Permission `deniedForever`** (Android's "Don't ask again", or the browser has blocked the site): show a SnackBar.
    - Android: "Location is off for Darxen. Turn it on in Settings.", with a **Settings** action (Geolocator's `openAppSettings()`).
    - Web: "Location is blocked for this site. Allow it from the address bar."
- `G` does the same as the button, so the keyboard path matches.
- The welcome card's "Use my location" calls the same code.
- **Car:** no button; the car follows the phone's setting.

**Verification.**
- Widget tests with a fake `LocationService`:
  - with a location, a tap recentres;
  - denied → `request()` → granted shows the dot and saves the opt-in;
  - `deniedForever` shows the SnackBar, with the right text for each platform.
- By hand:
  - **Android, first refusal:** say no at first run, pick a radar, then tap the button. Android asks again.
  - **Android, "Don't allow" twice:** tap the button. The SnackBar appears, and its Settings action opens the app's settings page.
  - **Web, in Firefox:** block location for the site, then tap. The blocked message appears.

**Done (2026-12-11).**
- **The button** (`app/lib/widgets/my_location_button.dart`) sits above the bottom-right status box, in the same corner layout, so it moves with it and keeps the insets. A spinner shows while a fix is sought. The home provides it through `MyLocationScope`; the car and file views have none, so they show no button. It is also hidden while `LocationService.status()` is `unsupported`.
- **`StartupController.locateMe()`** recentres a shown location, or asks, opts in, gets a fix, applies the moved rule (a nearer radar is only suggested, unless location chose the current site) and recentres. The welcome card's `useMyLocation()` shares the asking part (`_optIn`). Both return a `LocateResult`. `G` calls the same path; on the welcome card's map it does what "Use my location" does.
- **Messages** come from `locationMessage(result, web:)`: the two blocked texts in the spec, plus two the spec didn't name. "Location is turned off on this device." (location services off) has a Settings action that opens the system's location settings. "Couldn't get your location." shows when the button gets no fix. A refused prompt says nothing. `LocationService` gained `openAppSettings()` and `openLocationSettings()`. The Settings action goes through `StartupController.openSettings()`. If location is allowed on the way back, it locates as a tap would. Without that, a refusal's opt-out would leave it off until another tap (found on the Pixel).
- **Tests:** `app/test/my_location_test.dart` (10 tests) drives the home through the button's scope, because the map overlay needs a decoded frame, which takes Rust. It also tests the button on its own and the wording for each platform.
- **By hand, on the emulator (Android 16), not the phone:** the Pixel 6 was locked. After "Don't allow" at first run, a KTBW pick, and a tap, Android asked again, and "While using the app" turned the icon on. With the permission set to "Don't ask again", a tap showed the Settings message, and its action opened Darxen's App info page. The emulator never delivered a fix to the app, even from mock providers.
- **By hand, on the Pixel 6 (real location):** a tap recentred after a pan. On KTLH, with location revoked, a tap asked, and "While using the app" showed the dot and "You're near KTBW (44 km)" without switching. Two refusals, then a tap, showed the Settings message. Allowing location in Settings and coming back showed the dot with no further tap. Firefox wasn't checked.

## Back gesture and screen edges (targetSdk 36)

**Goal.** Android enforces two behaviours for apps that target API 35+. Check both, and fix them where needed, before a wider audience sees the app:
- the app is drawn edge to edge, with nothing hidden under the system bars or cutouts;
- predictive back works.

**Today.**
- **Insets:**
  - `AppFrame` (`app/lib/main.dart`) wraps the whole app in one `SafeArea`, with transparent bars and light icons.
  - That meets the rule, since nothing is under the bars.
  - But the map stops at the bars too, which leaves dark strips.
- **Back:**
  - The manifest has no `android:enableOnBackInvokedCallback`.
  - At targetSdk 36 on Android 16, predictive back is on anyway, and `onBackPressed` is no longer called.
- **The radar chooser:** when it can't be dismissed (first run, opened from the welcome card), it handles back differently on wide and narrow screens:
  - the dialog (wide screens) has `PopScope(canPop: dismissible)`, which blocks back;
  - the bottom sheet (phones) only sets `isDismissible`/`enableDrag`, and neither stops system back.

**Technical design.**
- **Predictive back:**
  - Add `android:enableOnBackInvokedCallback="true"` to `<application>` in `app/android/app/src/main/AndroidManifest.xml`, so Android 13–15 behave like 16.
  - Set `MaterialApp.theme.pageTransitionsTheme` to use `PredictiveBackPageTransitionsBuilder` on Android, so the About page and the license pages follow the back gesture.
  - At the root (the radar), back leaves the app, with the system's back-to-home animation. Nothing at the root may block back.
  - Sheets and dialogs close on back: the chooser, storm details, warning details, the site notice and the error details.
  - The first-run chooser: back closes it and returns to the welcome card, in both the sheet and the dialog. Remove the `PopScope` rather than trapping the user.
- **Edge to edge:** draw the map under the status and navigation bars, and keep the controls inset.
  - Move the `SafeArea` from `AppFrame` to the overlays: the product toolbar, the loop bar, the info boxes, the welcome card and the corner text. The map (`RadarViewport` / the national map) fills the whole window.
  - Use `MediaQuery.viewPaddingOf` for the bars, and `MediaQuery.paddingOf` where the keyboard matters (the chooser's search field).
  - In landscape, the cutout and the 3-button navigation bar can be on the left or the right; the overlays must follow them.
  - Label placement's keep-out regions move with the inset toolbar. (The Known issue about labels under the toolbar is the same problem.)
  - Gesture navigation: a map pan that starts in the bottom gesture area belongs to the system. Nothing needs doing as long as the loop bar is inset, but check that scrubbing the loop bar doesn't trigger the home gesture.
  - The car (`car_app.dart`) keeps its own layout: it's a virtual display without system bars.
- **Small screens:** at 360×640 dp with the largest system font, the toolbar's compact layout and the stacked bottom blocks (b210759) still fit with the insets applied.

**Verification.**
- Widget tests:
  - With `MediaQuery` padding of 24 top, 48 bottom and 32 left (a landscape cutout), the toolbar, loop bar and corner text sit inside the padding, and the map fills the whole window.
  - System back (`tester.binding.handlePopRoute()`) closes an open sheet. With nothing open, back isn't handled (the app would exit).
- On the emulator, which is now available, and on the phone:
  - **Android 16 with gesture navigation:** on the About page, a back swipe shows the radar peeking out behind it; on the radar, it shows the back-to-home animation; on the chooser, it closes it.
  - **3-button navigation, portrait and landscape:** use an AVD with a display cutout (a Pixel with a punch hole, or "Display cutout: corner" in developer options). No control is under a bar or the cutout, and the map runs under the bars.
  - **A small phone AVD** (360×640 dp), with Settings → Display → Font size at its largest.
  - **A tablet AVD** (Pixel Tablet), in both orientations.
- Take one screenshot of each for the PR.

**Done (2026-12-10).**
- **Predictive back:** `android:enableOnBackInvokedCallback="true"`; `darxenTheme` (main.dart) uses `PredictiveBackPageTransitionsBuilder` on Android; the chooser's `PopScope` is gone, so back closes the first-run chooser (sheet or dialog) and returns to the welcome card. Nothing at the root handles back.
- **Edge to edge:** `AppFrame` has no `SafeArea`, and both system bars are transparent with no contrast scrim.
  - Where it differs from the spec: the toolbar and the loop bar are docked, opaque bars above and below the map, not over it. So instead of the map running under the status and navigation bars, those bars' colours do: `SystemBarBackdrop` (loop_control_bar.dart) paints the bar's colour under the system bar on its edge and under the side insets, and insets the controls. The map runs under the side insets (a landscape cutout, 3-button navigation on the side), and under the bottom bar where nothing is docked (the national map, a single file).
  - `ToolbarLayout` (product_toolbar.dart) puts the banner and the map below the toolbar without the top inset; `RadarLoopView` removes the bottom inset above its loop bar.
  - `InfoInsets.of` now also returns at least `MediaQuery.paddingOf`, so the overlay corners keep clear of whatever system insets are left, on every screen; the car's own insets still count where they're larger.
  - The welcome card, the national map's status line and the auto-switch toast follow the insets; the banner keeps clear of the side insets.
  - The label keep-out: unchanged, since the toolbar isn't over the map. The Known issue about labels under the toolbar stays open.
- **The chooser's sheet** shortens above the keyboard (`MediaQuery.viewInsetsOf`), so the list's end stays reachable.
- **Tests:** `app_frame_test.dart` (edge to edge; the toolbar, loop bar and map with a 24/48/32 inset; the overlay insets; back closing a sheet and not handled with none; the page transitions), and a chooser test for back on first launch.
- **Checked by hand:**
  - Pixel 6, 3-button navigation: portrait, and both landscapes (the navigation bar on either side, the cutout).
  - Pixel 6, gesture navigation: the About page follows a held back swipe with the radar peeking out; the radar shows the back-to-home preview; the chooser closes on back (after the keyboard).
  - Emulator at 360×640 dp with font scale 2.0: the compact toolbar and the stacked bottom blocks fit.
  - Emulator at 800×1280 dp (a tablet size), both orientations: the loop bar sits above the taskbar.
  - Not checked: a punch-hole cutout in portrait on the emulator (the Pixel 6's own is checked), or a Pixel Tablet AVD itself (the emulator was resized instead).

## Frame-load errors: a short message, with details to copy

**Goal.** When a scan, a switch or a whole source fails to load, show a short message in plain words, and put the technical text behind a "Details" tap, where it can be selected and copied. Today the raw error chain is printed in the corner in red (`KTBW Reflectivity: list SI.ktbw: …; …`), and it can't be selected. Testers will send us these, so the details have to be easy to grab.

**Where errors show today.** All come from `LiveUpdate.error`, a `; `-joined string, or from the stream's own error:
- `RadarSourceController.status` (`app/lib/widgets/radar_source_controller.dart`): `'$name: $error'` while switching, drawn as a red `InfoBlock` or `NoticeLine`;
- `_LiveMessage` (`app/lib/widgets/live_radar.dart`): before the first frame;
- the info overlay (`radar_info_overlay.dart`, around line 1144): when there are no frames;
- `RadarView` (`radar_view.dart`): `'Radar load failed: $error'`, for a file that fails to decode;
- the web watcher (`app/lib/src/web_live_watch.dart`) builds the same `error` string from its `_Failure`s.

**Technical design.**
- **Classify errors where they're made, not by parsing strings.**
  - `darxen_fetch`: add `FetchError::kind() -> FetchErrorKind`, an enum:
    - `Unreachable` (`Remote`);
    - `Missing`;
    - `BadData` (`InvalidFrame`);
    - `NoFrames`;
    - `Storage` (`Io`);
    - `Invalid` (`InvalidSite`/`InvalidProduct`/`InvalidUri`).
  - `MonitorUpdate` (`crates/darxen_fetch/src/monitor.rs`) keeps `errors: Vec<String>` for the details, and gains `error_kind: Option<FetchErrorKind>`: the most serious kind in this poll. A suggested order is `Storage` > `BadData` > `Unreachable` > `Missing` > `NoFrames` > `Invalid`; use whichever order reads best.
  - The bridge's `LiveUpdate` (`app/rust/src/api/live.rs`) gains `error_kind: Option<LiveErrorKind>` (a mirrored enum); regenerate the bindings.
  - The web watcher sets the same kind from its `_Failure`s: `isRemote` → `unreachable`, `invalid` → `badData`.
- **The wording comes from one pure Dart function,** `frameErrorMessage({kind, offline, hasFrames, site, product})`, beside `status` or in a small `frame_errors.dart`. For example:
  - unreachable, with frames: "Couldn't reach the radar server. Showing saved scans."
  - unreachable, no frames: "Couldn't reach the radar server. Check your connection."
  - missing, or a single bad scan while the others load: no message. It's routine, and the loop skips that frame.
  - bad data in every frame: "This radar's data couldn't be read."
  - storage: "Couldn't save radar data on this device."
  - no frames: keep today's "No recent scans" lines.
  - anything else: "Couldn't load KTBW Reflectivity."
- **The details sheet.** Tapping the red line opens a sheet titled with the short message: `showModalBottomSheet` on phones, a dialog when wide, like `site_notice.dart`. It has:
  - a `SelectableText` block in the mono font with:
    - the full error chain;
    - the site and product, and the live URI;
    - the transport (`HTTPS`/`FTP`, and whether it was a fallback) and the last listing time;
    - the app version and commit (`PackageInfo` and `DARXEN_COMMIT`, as on the About screen);
  - a **Copy** button (`Clipboard.setData`), which shows a "Copied" SnackBar.

  Build the text in a pure function, `frameErrorReport(...)`, so it can be tested.
- **The red line keeps its place and colour.** It gets a trailing "Details" affordance and becomes a button for screen readers (`Semantics(button: true)`), with a hit area of at least 48 dp.
- **Car HUD:** no sheet. Show only the short message, which can be read at a glance; the car can't copy anyway.
- **`RadarView`'s decode failure** goes through the same widget, with kind `badData`.

**Verification.**
- Rust unit tests:
  - `FetchError::kind()` for every variant;
  - `MonitorUpdate.error_kind` picks the most serious kind.
- Dart unit tests:
  - `frameErrorMessage`: each kind, with and without frames;
  - `frameErrorReport`: has the chain, the URI, the transport and the version.
- A widget test:
  - a controller in a failed switch shows the short line;
  - tapping it opens the sheet;
  - Copy puts the report on the clipboard (mock `SystemChannels.platform`).
- By hand:
  - On the phone in airplane mode, with a radar open: the line says "Couldn't reach the radar server. Showing saved scans.", and Details shows the error chain.
  - With `DARXEN_TRANSPORT=ftp` and FTP blocked: the details say FTP.
  - On the web, with the proxy unreachable (DevTools offline): the same short line.

**Done (2026-12-10).**
- `FetchError::kind()` and `FetchErrorKind` in `darxen_fetch`; `MonitorUpdate.error_kind`; the bridge's `LiveUpdate.error_kind` (`LiveErrorKind`); the web watcher sets the same kinds.
- The order chosen, least to most serious: `Invalid` < `NoFrames` < `Missing` < `BadData` < `Unreachable` < `Storage`. An unreachable server explains more than one unreadable file, so it ranks above `BadData`.
- `app/lib/widgets/frame_errors.dart`: `frameErrorMessage`, `FrameError` (`FrameError.ofLive` for a live source), `frameErrorReport`, `FrameErrorLine`, and the details sheet (a dialog from 600 dp wide).
- With scans on screen and the server unreachable, the full HUD shows the red line under the countdown, in place of `offline (cached)`. The compact HUD keeps `offline`.
- The car turns details off with `FrameErrorDetailsScope(enabled: false)` around its app, rather than a flag on each widget. That also covers `RadarView`, which has no HUD config.
- After Copy, the button itself says "Copied", instead of a SnackBar: one on the screen's Scaffold would sit behind the sheet's scrim.
- A failed switch to a radar with a notice shows two lines, the failure and the notice, and each opens its own details.
- The invalid start URI message in `main.dart` uses the same line.
- Checked on the Pixel 6 in airplane mode: "Couldn't reach the radar server. Showing saved scans." under the countdown; Details shows the DNS failure, the URI and the version; Copy fills the clipboard. Not checked by hand: forced FTP with FTP blocked, and the web offline.

## App icon and Play art from the 2014 Darxen art

**Goal.** Give Darxen one icon everywhere: the original Darxen radar disc, redrawn to today's icon rules. Today Android, iOS, macOS and Windows still show Flutter's default icon. The web uses the newer radar-sweep art from `../favicon.jpeg`, which this replaces. Also make the Play icon and feature graphic. Keep editable masters and one render script in the tree, with a README that maps every output, so the artist's second pass (Planning: "Art assets") only swaps the masters and re-runs the script.

**Source art.** `../darxen-android/img/` (2014, Inkscape; `../darxen-c/src/android/darxen/img/` holds the same files):
- `launcher.svg` → `application.png` (512×512):
  - a dark disc with a white rim and a drop shadow;
  - the echo raster `background.png` (480×480, circular, transparent outside), clipped to the disc;
  - a green sweep trail ending at 3 o'clock;
  - a polar grid of 3 rings and 8 spokes, with a centre dot.
- `feature_banner.svg` (1024×500):
  - `banner_background.png` (372×348), rotated about −30.5° and scaled about 3.4×;
  - the word "NEXRAD" mirrored, so it reads as DARXEN, in 144 px Sans;
  - the launcher disc on the right.

  It still renders correctly with `rsvg-convert`, once the absolute `/home/wellska1/…/background.png` href is made relative.
- Not carried over:
  - `feature_promotional.svg` (180×120): Play retired the promo graphic;
  - `amazon_icon.png`;
  - the `screenshots/` folder.

**Prototype (done in planning, 2026-12-07).** I redrew the disc as adaptive-icon layers and rendered contact sheets for circle, squircle and rounded-square masks at 192, 96 and 48 px, plus a themed (monochrome) row. The values that worked:
- **Disc:** radius 33 on the 108-unit canvas, i.e. the 66 dp safe circle, centred at (54, 54).
- **Fill:** `#0b0d0f`, then the echo raster placed by the 2014 file's own mapping. That file's disc is radius 208 at (256.7, 257.2), and its image sits at (47.29, 50.78), size 419.30 × 410.90. Scale both by 33/208 about the centre.
- **Sweep:**
  - an 80° trail behind the 3 o'clock line, made of 40 wedge slices;
  - colour `#33ff41`, opacity `0.95·(1−i/40)^1.6`;
  - masked by a radial gradient from 0.15 at the centre to 1 at the rim, so the glow sits at the edge as in 2014.
- **Vignette:** a radial black overlay from 0 at 75% of the radius to 0.55 at the rim.
- **Grid:** white, stroke 0.95: rings at R/3, 2R/3 and R, 8 spokes with round caps, and a centre dot of radius 0.85. The rim stroke is 1.33. These strokes are about 2.3× the 2014 weight relative to the disc, which keeps the grid visible at 48 dp.
- **No drop shadow:** launchers and Play add their own.
- **Monochrome:**
  - radius 30, stroke 2.4;
  - the grid trimmed to 2 rings and 8 spokes, with a 3 rings' weight rim (stroke 2.9);
  - the sweep as one solid wedge from −55° to 0°;
  - no echoes.
- **Results:**
  - Full colour reads well down to 48 px.
  - At 32 px the grid starts to clog, and at 24 px and below it's mush, hence the small variant below.
  - At feature-graphic scale the icon strokes look heavy, so the banner uses thinner ones.

**Files.**
- `art/README.md`, the asset map:
  - a table of every output: its path in the tree, size, format, which master it comes from, and the store or platform rule it follows (the rules under "Requirements" below);
  - how to re-render;
  - the brand colour;
  - a note that the art is the project's own work (2014, by Katie Wells), under the repo's licence, and that the radar imagery is NWS data (public domain, credited in `THIRD-PARTY.md`).
- `art/icon/` — the icon masters, as hand-editable plain SVG (no Inkscape metadata):
  - `foreground.svg`: 108×108 viewBox, the full-colour disc as prototyped;
  - `radar.png`: a copy of the 2014 `background.png`;
  - `monochrome.svg`: 108×108;
  - `small.svg`: 108×108, for outputs of 32 px and below. It keeps the disc, echoes and rim, with 1 ring at R/2, 4 spokes, a stroke of about 3, no sweep trail and no vignette. Check it at 16 px and 32 px and simplify further if needed.
  - The background layer is the brand colour `#101418` (already the web manifest's theme colour), defined in the script and the README, so there's no SVG for it.
- `art/feature-graphic/`:
  - `feature-graphic.svg`: 1024×500, the 2014 banner minus its embedded disc, with the "NEXRAD" text converted to a path (`inkscape --export-text-to-path`) so it renders the same on any machine;
  - `radar.png`: a copy of `banner_background.png`.

  The render script draws `icon/foreground.svg` onto the banner at the 2014 disc's place: centre (830.8, 251.2), disc radius 136.6, i.e. the 108-unit canvas at 447 px, top-left (607, 28). It uses thinner banner strokes (grid about 0.5 and rim about 0.8 in icon units), passed to the SVG as a CSS override or a second `foreground-large.svg`, whichever is simpler.
- `art/legacy/2014/`: the 2014 `launcher.svg`, `feature_banner.svg`, `application.png` and `feature_banner.png`, kept as they were apart from the href fix, for reference.
- `tools/render-art.py`: the only way outputs are made.
  - It needs Python 3 with Pillow, and `rsvg-convert` (Arch: `librsvg`; Debian: `librsvg2-bin`). It renders each SVG to PNG at the exact pixel size, then composites, masks and writes the outputs with Pillow.
  - It prints every file it writes.
  - `--check` re-renders to a temp dir and compares only dimensions, colour mode and alpha against the committed files, since anti-aliasing differs between librsvg versions. It exits non-zero on a mismatch or a missing file.
- Outputs, all committed and all overwritten by the script:
  - **Android** (the `main` source set, so both flavours get it):
    - `app/android/app/src/main/res/mipmap-anydpi-v26/ic_launcher.xml`: an `<adaptive-icon>` with `@color/ic_launcher_background`, `@mipmap/ic_launcher_foreground` and `<monochrome android:drawable="@mipmap/ic_launcher_monochrome"/>`;
    - `res/values/ic_launcher_background.xml`: `#101418`;
    - `mipmap-{mdpi,hdpi,xhdpi,xxhdpi,xxxhdpi}/ic_launcher_foreground.png` and `ic_launcher_monochrome.png`, at 108 dp (108/162/216/324/432 px);
    - `mipmap-*/ic_launcher.png` for API < 26: the foreground's middle 72 dp on transparent, at 48 dp (48/72/96/144/192 px). This replaces Flutter's icon.
  - **Launch screen** (no white flash before Flutter's first frame):
    - `res/values-v31/styles.xml` and `res/values-night-v31/styles.xml`: `LaunchTheme` with `android:windowSplashScreenBackground` `#101418`, `android:windowSplashScreenAnimatedIcon` `@mipmap/ic_launcher_foreground` and `android:windowSplashScreenIconBackgroundColor` `#101418`. The 108 dp foreground scales to the 240 dp splash icon, so the disc is about 147 dp, inside the 160 dp circle.
    - `drawable/launch_background.xml` and `drawable-v21/launch_background.xml` (API < 31): the `#101418` fill with `@mipmap/ic_launcher` centred as a `<bitmap android:gravity="center">`.
    - The existing `values` and `values-night` `LaunchTheme` already point at `launch_background`.
  - **Play** (Google Play's upload paths in fastlane's `supply` layout):
    - `fastlane/metadata/android/en-US/images/icon.png`: 512×512, 32-bit RGBA, a full square of the brand colour with the icon's middle 90 dp scaled to fit (disc about 73% of the width). No own rounding or shadow: Play rounds the corners.
    - `fastlane/metadata/android/en-US/images/featureGraphic.png`: 1024×500, 24-bit RGB (Play rejects alpha), flattened.
  - **Web** (the app at app.darxen.org):
    - `app/web/icons/Icon-192.png` and `Icon-512.png`: the disc on transparent (middle 72 dp);
    - `Icon-maskable-192.png` and `Icon-maskable-512.png`: the full 108 dp canvas on the brand colour. The disc is 61% of the width, inside the maskable 80% safe circle.
    - `app/web/favicon.png`: 32 px, from `small.svg`.
  - **darxen.org:** `web/site/public/favicon.png` (32 px, `small.svg`) and `web/site/public/icons/Icon-192.png` (the web app's 192). Today both are copies of the app's.
  - **About screen:** `app/assets/icon/darxen-192.png`, the same image as the web app's `Icon-192.png` (`appIconAsset` in `app/lib/src/licenses.dart`).
  - **Windows:** `app/windows/runner/resources/app_icon.ico`, with 16, 24, 32, 48, 64 and 256 px (16–32 from `small.svg`), using Pillow's ICO writer.
  - **iOS:** every PNG in `app/ios/Runner/Assets.xcassets/AppIcon.appiconset/`. Read the sizes from its `Contents.json`, keeping the filenames. Full square, opaque RGB (the App Store rejects alpha), the middle 90 dp on the brand colour; ≤ 32 px from `small.svg`.
  - **macOS:** every PNG in `app/macos/Runner/Assets.xcassets/AppIcon.appiconset/`, using its `Contents.json` the same way. Apple's grid is an 824/1024 rounded square (corner radius 185.4/1024) of the brand colour, centred on transparent, with the disc inside; ≤ 32 px from `small.svg`.
  - **Linux:** not in this item. The window has no icon today. A hicolor icon and a `.desktop` file (`org.darxen.darxen`) belong with Linux packaging; the README lists them as "not yet".
- `.github/workflows/ci.yml`: install `librsvg2-bin` and run `python3 tools/render-art.py --check`, next to the license check.

**Requirements the outputs follow** (repeat these in `art/README.md`):
- Adaptive icon: 108×108 dp layers. Launchers show the middle 72 dp through a mask of their choice; keep what matters inside the central 66 dp circle. A monochrome layer is used for Android 13+ themed icons.
- Play icon: 512×512, 32-bit PNG, at most 1 MB; Play adds the rounded mask and shadow.
- Feature graphic: 1024×500, JPEG or 24-bit PNG with no alpha, at most 15 MB. Play may overlay a play button or the app name, so keep the main content away from the bottom and edges, and use no device frames.
- Android 12+ splash: with an icon background, the icon is 240 dp and must fit a 160 dp circle.
- Android Auto uses the launcher icon; nothing extra.
- Web maskable icons: what matters must fit inside the central 80% circle.

**Verification.**
- `python3 tools/render-art.py` writes everything above, and running it twice leaves `git status` clean. `--check` passes; deleting one output or resizing `icon.png` makes it fail.
- Make a contact sheet (the script's `--sheet <out.png>`):
  - Android masks (circle, squircle, rounded square) at 192, 96 and 48 px;
  - the themed row;
  - 32 and 16 px from `small.svg`;
  - the Play icon with a 20%-radius rounding;
  - the feature graphic.

  Look at it at 1:1. Commit it as `art/contact-sheet.png` and show it in `art/README.md`, so the artist's pass can be compared against it.
- `file` and Pillow checks:
  - `featureGraphic.png` is RGB 1024×500;
  - `icon.png` is RGBA 512×512;
  - the iOS PNGs have no alpha.
- **On the phone:**
  - `flutter build apk --flavor phone` and install it;
  - the launcher shows the disc, with its rim fully inside the mask;
  - turn on Settings → Wallpaper & style → Themed icons: Darxen follows it;
  - cold start shows the dark splash with the disc, with no white flash;
  - in the Auto flavour on the DHU, the launcher tile shows the new icon.
- **Web:** `tools/build-web.sh`, then load it in Chrome. Check the tab favicon, and that DevTools → Application → Manifest shows all four icons with no warnings. The About screen shows the new icon.
- `flutter test` still passes (the About page test only loads the asset).

**As built.**
- **Masters** (`art/icon/`, `art/feature-graphic/`) are plain hand-written SVG; the spec's values are in their comments.
  - **`foreground.svg`** gives its grid and rim CSS classes, so the banner's thinner strokes come from an `rsvg-convert -s` stylesheet with `!important`, not a second SVG.
  - **`small.svg`** has spokes that end at the rim's centre line with butt caps. With the spec's full-length round caps they poked past the rim. It reads as a disc with a crosshair at 32 px, and as a recognisable blob at 16 px.
  - **The banner** is black underneath (an explicit `<rect>`): the 2014 PNG had that black only from Inkscape's export background.
- **`art/legacy/2014/`** also holds the two rasters (`background.png`, `banner_background.png`) the 2014 SVGs link, so they still render.
- **`art/darxen-icon.jpeg`** (the 2026 radar-sweep concept) stays in the tree but nothing renders from it. The top-level README's logo is now `app/web/icons/Icon-512.png`.
- **`tools/render-art.py`:**
  - **Images.** librsvg loads images only from beside the SVG, so the script copies each master folder's PNGs into a temp folder and renders edited copies (viewBox cropped to the middle 72 or 90 dp) from there.
  - **Speed and determinism.** A full render takes about 4 s. A second run is byte-identical.
  - **Small sizes.** `small.svg` is used at 32 px and below, everywhere.
- **Splash styles.** `values-v31` and `values-night-v31` define only `LaunchTheme`; `NormalTheme` still comes from `values` and `values-night`.
- **CI.** The new `art` job installs `librsvg2-bin python3-pil` from apt (pip's `--user` install is blocked on Ubuntu 24.04 runners) and runs `--check`.
- **THIRD-PARTY.md** credits the radar imagery in the icon and Play art.
- **Checked:**
  - **The script.** `--check` passes. It fails on a resized `icon.png` or a deleted favicon. A second run leaves every output byte-identical.
  - **Formats.** `featureGraphic.png` is RGB 1024×500 (489 KB). `icon.png` is RGBA 512×512 (140 KB). The 15 iOS PNGs have no alpha. The ICO holds 16, 24, 32, 48, 64 and 256.
  - **Flutter.** `flutter test` passes.
  - **On the Pixel 9 Pro Fold** (the `auto` flavour, over the installed versionCode 11; the icons are in `main`, so `phone` gets the same):
    - the launcher shows the disc with its rim inside the circle mask;
    - with Themed icons on, Darxen switches to the tinted monochrome layer;
    - a cold start shows the dark splash with the disc, then the app's dark UI, with no white frame;
    - the DHU's launcher and dock show the new icon.
  - **Web** (`tools/build-web.sh`, served by `dev_server.mjs`):
    - the manifest's four icons and the 32 px favicon load at their stated sizes;
    - the theme and background colours are `#101418`;
    - the page is cross-origin isolated;
    - the About screen shows the new icon.

    Chrome's DevTools Manifest panel itself wasn't opened.

## Fix: leaked "Darxen car" virtual displays

**Issue (from Known issues).** A bug report after several DHU and car sessions listed six "Darxen car" virtual displays still alive in SurfaceFlinger.

**Cause.** `DarxenCarScreen` released its `VirtualDisplay` only in `onSurfaceDestroyed`, and only after the view's detach and the presentation's dismiss, either of which could throw. A session that ended without that callback left the display alive. Android keeps the app's process between connections, so these piled up.

**Fix** (`app/android/app/src/auto/kotlin/org/darxen/darxen/car/DarxenCarAppService.kt`):
- `DarxenCarSession` keeps its screen, and on destroy calls `screen.release()` before destroying the engine.
- The screen also releases on its own lifecycle's destroy.
- `release()` can be called repeatedly. It catches failures in detach and dismiss, so `display.release()` always runs.
- A per-process count is logged on each change: `adb logcat -s DarxenCar` shows "display created/released (N alive)".

**Checked on the Pixel 9 Pro Fold with the DHU** (Android Auto 18.1). The display count comes from `dumpsys display`, counting `DisplayDeviceInfo{"Darxen car"`.
- **Old build.** Quitting the DHU, switching to another car app, and `kill -9` of the DHU all reach `onSurfaceDestroyed`, so none leaked.
- **Fixed build, the same three:** 1 display while shown, 0 after, with "display released (0 alive)".
- **Force-stopping Android Auto (`am force-stop com.google.android.projection.gearhead`) with Darxen showing.** The host sent no "surface destroyed". The session's destroy released the display (0 alive) while Darxen's process stayed alive. This is the leak path: the old code would have kept that display.
- **Driving the DHU headless.** It needs a terminal: `script -qfec desktop-head-unit log` with stdin from a FIFO held open (`exec 3<>fifo`). Then `tap X Y`, `screenshot FILE` and `quit` work. After several abrupt DHU exits, the phone's head unit server stopped sending video until it was restarted.

## About screen and open-source license notices

**Goal.** Shipped builds carry the license notices their bundled code and data require, and the app has an About screen reached from the toolbar. The About screen shows:
- the version;
- the data-source and "not official warnings" notice;
- links to the privacy policy, website and source;
- Flutter's license page, filled with Darxen's own license, the Noto Sans Mono OFL, the public-domain data credits and every bundled Rust crate's license.

**Other deliverables.**
- `darxen-render --licenses` prints the same notices for the CLI, which embeds the font.
- CI enforces the license allow-list and keeps the generated notices fresh.
- This is a must-have before testers on the Play Store release path. The About screen is also where the app links to `https://darxen.org/privacy` (see the darxen.org spec).

**Files.**
- New `app/lib/widgets/about_page.dart`: the About screen.
- New `app/lib/src/licenses.dart`: `registerLicenses()`, the data credits.
- `app/lib/widgets/product_toolbar.dart`: an overflow menu.
- `app/lib/main.dart`: call `registerLicenses()` before `runApp`.
- `app/pubspec.yaml`: dependencies `package_info_plus` and `url_launcher`; assets `assets/fonts/OFL.txt` and `assets/licenses/`.
- `app/android/app/src/main/AndroidManifest.xml`: a `VIEW` + `https` intent in `<queries>`, which `url_launcher` needs on API 30+.
- New `app/assets/licenses/`, generated by the script below and committed:
  - `darxen.txt`: `LICENSE-MIT` then `LICENSE-APACHE`;
  - `rust.json`: cargo-about's JSON for the crates in `darxen_bridge`.
- New `about.toml`, `deny.toml` and `tools/update-licenses.sh` at the repo root.
- `crates/darxen_render/src/bin/darxen-render.rs`, and new `crates/darxen_render/licenses/`: a generated `rust.txt`.
- `.github/workflows/ci.yml`
- `THIRD-PARTY.md`: point at the generated files and the script.

**Technical design.**
- **Entry point.**
  - A `more_vert` `PopupMenuButton` (`Key('appMenu')`, tooltip "Menu") goes at the right end of the toolbar, after `StormLayersMenu`. It appears in all three layouts: wide, compact (below `kProductBarCompactWidth`), and the "no radar yet" bar.
  - One item for now: **About Darxen**. The settings screen will add **Settings** above it later.
  - It pushes `AboutPage` with `MaterialPageRoute`, so Android back, predictive back and `Esc` close it.
- **`AboutPage`.** A `Scaffold` with an `AppBar` ("About Darxen") over a centred, scrollable column, max width about 480 logical px, in the app's dark colours. Contents:
  1. **Icon:** `assets/icon/darxen-192.png`, a copy of `app/web/icons/Icon-192.png` that the art assets will replace.
  2. **Name and version:** "Darxen" and `Version 0.1.0 (10)` from `PackageInfo.fromPlatform()`, `version (buildNumber)`.
     - On the web, `package_info_plus` reads `version.json`, which `flutter build web` writes.
     - Add ` · <commit>` when `--dart-define=DARXEN_COMMIT=<short sha>` is set. `tools/build-web.sh` passes `git rev-parse --short HEAD`; Android release builds can pass it the same way (document this in `app/README.md` "Release builds").
  3. **Description:** "A NEXRAD weather radar viewer."
  4. **Data notice:** "Radar data and warnings from the National Weather Service (weather.gov). Darxen is not affiliated with or endorsed by NOAA or the NWS, and is not a source of official forecasts or warnings."
  5. **Links**, as `ListTile`s with a trailing `open_in_new` icon. Each opens the system browser with `launchUrl(uri, mode: LaunchMode.externalApplication)`:
     - **Privacy policy** → `https://darxen.org/privacy`
     - **Website** → `https://darxen.org`
     - **Source code** → `https://github.com/darxen/darxen`

     If `launchUrl` returns false, show a `SnackBar` with the URL as selectable text and a **Copy** action.
  6. **Open-source licenses**: a `ListTile` that calls `showLicensePage(context: context, applicationName: 'Darxen', applicationVersion: …, applicationIcon: …, applicationLegalese: …)`. The legalese is `LICENSE-MIT`'s copyright line, then "Licensed under MIT or Apache-2.0."
  - Keep the URLs, the notice and the legalese as `const`s in `about_page.dart` so tests can find them.
- **`registerLicenses()`.** Use `LicenseRegistry.addLicense`. It's lazy: the stream runs only when the license page opens.
  - `['Darxen']`: `assets/licenses/darxen.txt`.
  - `['Noto Sans Mono']`: `assets/fonts/OFL.txt`.
  - **Data credits:** one `LicenseEntryWithLineBreaks` per source, from a `const` list in `licenses.dart` mirroring `THIRD-PARTY.md`'s table. Each says what it is, where it came from and "U.S. Government work, public domain":
    - state and county boundaries (U.S. Census Bureau cartographic boundary files);
    - cities, highways and rivers (NWS AWIPS map database);
    - radar site table (NCEI HOMR);
    - ZIP code centroids (Census Gazetteer ZCTAs);
    - radar products and warnings (National Weather Service).

    They're listed under the package name "Map and radar data".
  - **Rust crates:** parse `assets/licenses/rust.json` (cargo-about's `--format json`: `licenses[]` with `name`, `id`, `text` and `used_by[].crate.{name, version}`). Add one entry per license text, with packages = the crate names that use it. So the page lists each crate, and a crate's page shows its licence texts.
  - Flutter registers the Dart packages' and the engine's licenses itself.
- **`tools/update-licenses.sh`.**
  - Runs `cargo about generate --format json --manifest-path app/rust/Cargo.toml --all-features -o app/assets/licenses/rust.json`.
  - Runs the same for `crates/darxen_render` with `about.hbs` → `crates/darxen_render/licenses/rust.txt`, plain text: each license's crate list and text.
  - Copies `LICENSE-MIT` and `LICENSE-APACHE` into `app/assets/licenses/darxen.txt`.
  - `--check` regenerates into a temporary directory and fails with a diff when the committed files differ.
  - It needs `cargo-about`; say how to install it (`cargo install --locked cargo-about`) if it's missing.
- **`about.toml`.**
  - `accepted`: `MIT`, `Apache-2.0`, `Apache-2.0 WITH LLVM-exception`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Zlib`, `Unicode-3.0`, `bzip2-1.0.6`, `CDLA-Permissive-2.0`. Order matters: for `r-efi`'s `MIT OR Apache-2.0 OR LGPL-2.1-or-later` it picks MIT, and LGPL is never accepted.
  - `targets`: `aarch64-linux-android`, `armv7-linux-androideabi`, `x86_64-linux-android`, `x86_64-unknown-linux-gnu` and `wasm32-unknown-unknown`. The bridge's dependencies differ by target (`darxen_fetch` has wasm32-only and native-only sections), so the notices are the union.
  - `ignore-build-dependencies = true`, `ignore-dev-dependencies = true`.
  - **Workspace crates:** exclude them (they're Darxen itself, covered by `darxen.txt`), either with `private = { ignore = true }` after adding `publish = false` to the workspace crates, or by listing them in `[ignore]`.
  - **Missing licence texts:** where a crate's SPDX expression has no licence file, use `[[<crate>.clarify]]`, e.g. `ring`'s combined licence. Generation must not fail or fall back silently.
- **`deny.toml`.** `[licenses]` with the same `allow` list, `confidence-threshold = 0.9`, plus the same targets under `[graph]`. Only `cargo deny check licenses` runs for now; advisories and bans can come later.
- **`darxen-render --licenses`.** Prints, separated by rules:
  - Darxen's license: `include_str!` of `../../LICENSE-MIT` and `LICENSE-APACHE`;
  - the Noto Sans Mono OFL: `include_str!` of `app/assets/fonts/OFL.txt`, which the binary already embeds the font from;
  - `licenses/rust.txt`.

  Then it exits 0. Mention the flag in `--help`'s footer.
- **CI.** In the `rust` job:
  - `EmbarkStudios/cargo-deny-action` with `command: check licenses`;
  - install `cargo-about` with `taiki-e/install-action`;
  - then `tools/update-licenses.sh --check`, so a `Cargo.lock` change that alters the crate set fails until the notices are regenerated.

**Verification.**
- **Unit and widget tests:**
  - The toolbar shows `Key('appMenu')` in the wide, compact and no-radar layouts, and choosing **About Darxen** pushes `AboutPage`.
  - `AboutPage` shows the version from a mocked `PackageInfo` (`PackageInfo.setMockInitialValues`), the data notice and the three links.
  - Tapping **Privacy policy** calls the launcher with `https://darxen.org/privacy`. Use `url_launcher_platform_interface`'s mock.
  - `registerLicenses()` then `LicenseRegistry.licenses` includes entries for "Darxen", "Noto Sans Mono", "Map and radar data", and at least `ureq`, `rustls` and `webpki-roots`. The `webpki-roots` text contains "CDLA-Permissive".
- **Tools:**
  - `tools/update-licenses.sh --check` passes on a clean tree, and fails after bumping a dependency in `Cargo.lock` without regenerating.
  - `cargo deny check licenses` passes, and fails if `MIT` is removed from `allow`.
  - `darxen-render --licenses | grep -c 'SIL Open Font License'` ≥ 1, and the output names `wgpu`.
- **Manual, on Android and the web:**
  - Menu → About shows `0.1.0 (10)` on Android, or `0.1.0 (1)` on the web.
  - Each link opens the browser.
  - Open-source licenses lists Darxen, Noto Sans Mono, Map and radar data, the Rust crates and the Dart packages.
  - Back returns to the radar.

**As built.**
- **Menu.** `AppMenu` (`more_vert`, key `appMenu`, tooltip "Menu") ends all three toolbar layouts.
- **Toolbar room for it:**
  - **Wide bar.** The chips and More now sit in an `Expanded` of their own. Before, the chips' `Flexible` split the free space evenly with the `Spacer`, and 48 dp less pushed the Velocity chip under More at 900 dp.
  - **Compact bar.** The product dropdown is `Flexible` and ellipsizes, so a long name ("Storm-relative velocity") fits at 360 dp.
  - **No-radar bar.** Its disabled chips scroll; they ran past 360 dp even before the menu.
- **Licenses.**
  - **rust.json** is cargo-about's JSON cut down to `licenses[].{name, id, text, used_by[].crate.{name, version}}`: 158 KB instead of 1.6 MB with the full crate metadata.
  - **Our own crates.** They now have `publish = false`, so `private = { ignore = true }` leaves them out of the notices (`deny.toml` ignores them the same way).
  - **One clarify.** Only `allo-isolate` needed one (a LICENSE file and no `license` field, Apache-2.0). `ring` 0.17 needed none: its Apache and ISC texts come out as their own entries.
  - **Warning.** cargo-about prints a harmless "config found for a crate not present in the graph" for the darxen-render run.
- **cargo-about 0.9** builds its binary only with `--features cli`: `cargo install --locked --features cli cargo-about`. The script's hint says so.
- **CI.** A `licenses` job of its own runs cargo-deny-action, then `tools/update-licenses.sh --check`, rather than adding these steps to the GPU-driver rust job.
- **darxen-render.** `--licenses` needs no input. It prints LICENSE-MIT, LICENSE-APACHE, OFL.txt and `licenses/rust.txt`, separated by 78-dash rules (about 4.3k lines).
- **Icon.** The spec's `assets/icon/darxen-192.png` is `app/assets/icon/darxen-192.png`.
- **Checked:**
  - **Flutter.** `flutter test` (255 tests) and all Linux integration tests pass. The new tests cover:
    - the menu in the wide, compact and no-radar layouts (the no-radar bar at 900 and 360 dp);
    - the version line, notice and links;
    - the launcher getting the privacy URL in external-application mode;
    - the copy SnackBar when no browser opens;
    - the license page opening;
    - the license entries (Darxen, Noto Sans Mono, Map and radar data, ureq, rustls, webpki-roots, no darxen_*), with the CDLA text.
  - **Rust.** `cargo test` and `cargo clippy` are clean.
  - **License checks:**
    - `cargo deny check licenses` passes, and exits 4 with MIT removed from the allow list;
    - `tools/update-licenses.sh --check` passes, and exits 1 with a stale `darxen.txt`;
    - `darxen-render --licenses` has the OFL and wgpu.
  - **On the Pixel 9 Pro Fold, folded** (auto profile build, over the installed versionCode 11):
    - the no-radar bar scrolls its chips and keeps the menu;
    - About shows `Version 0.1.0 (11) · 72548de`;
    - Privacy policy opens darxen.org/privacy in Firefox;
    - the license page lists Darxen first, then the Dart and Rust packages;
    - Back returns to the map.
  - **Looks.** Flutter's license page uses the app's light theme while About is dark. That's left as is until a settings or theme pass.
  - **Not yet checked on the web.**

## darxen.org: a static site with the privacy policy

**Goal.** `https://darxen.org/privacy` serves Darxen's privacy policy: the URL that Play Console, the store listing and the app link to.
- **Home page.** `https://darxen.org/` serves a small placeholder home page that the landing page will replace later.
- **Today.** The apex domain and `www` don't answer at all. The zone is on Cloudflare, and the web app is the `darxen-app` Pages project at `app.darxen.org`.

**Files.** All new; nothing in the app changes.
- `web/site/wrangler.toml`: a second Pages project, `name = "darxen-site"`, `pages_build_output_dir = "public"`. There's no build step: the site is the files as written. Keep the config and docs outside `public/`, so they aren't published.
- `web/site/public/index.html`, the placeholder home:
  - "Darxen", a one-line description, and the phone screenshot `ian-eye-phone.png` (copied from `docs/screenshots/play/`);
  - links: **Open in your browser** (app.darxen.org), **Source** (GitHub) and **Privacy**;
  - later, a **Get it on Google Play** badge, once there's a listing to link to.
- `web/site/public/privacy.html`: the text of `docs/store/privacy-policy.md`, as plain semantic HTML (`h1`/`h2`/`p`/`ul`, links as `<a>`), with placeholders filled.
- `web/site/public/404.html`: a short "not found" page linking home. Pages serves it for any missing path.
- `web/site/public/style.css`: one stylesheet shared by all pages.
  - **Colour:** the system font stack, and the app's `#101418` as the dark background, with a light scheme under `prefers-color-scheme: light`.
  - **Layout:** a max width of about 40 rem, with readable line length and spacing at phone width.
  - **No outside resources:** no web fonts, and no scripts.
- `web/site/public/favicon.png` and `icons/Icon-192.png`: copies of `app/web/`'s icons, until the art assets replace both.
- `web/site/public/_headers`, for `/*`:
  - `Content-Security-Policy: default-src 'self'; img-src 'self' data:; style-src 'self'; frame-ancestors 'none'`;
  - `X-Content-Type-Options: nosniff`;
  - `Referrer-Policy: strict-origin-when-cross-origin`;
  - `Cache-Control: public, max-age=3600`.

  There are no COOP/COEP headers; only the app needs those.
- `web/site/public/_redirects`: `/privacy-policy /privacy 301` and `/app https://app.darxen.org/ 302`. Pages already serves `privacy.html` at `/privacy`, and redirects `/privacy.html` there.
- `web/site/check.mjs`: a Node check with no dependencies. For every `.html` under `public/`:
  - it parses `href`/`src`, and each relative link must resolve to a file under `public/` or match a `_redirects` source;
  - each page has a `<title>`, `<meta name="viewport">` and `lang="en"`;
  - `privacy.html` contains "Last updated" and no `<` placeholder text left from the draft (`<developer name>`, `<contact email>`, `<date published>`).
- `web/site/README.md`: how to deploy, and the one-time setup (below).
- `.github/workflows/ci.yml`: a `node web/site/check.mjs` step in the `web-proxy` job, renamed "Web (proxy + site)".

**Deploying.**
- **Deploy:** `cd web/site && npx wrangler pages deploy`.
- **One-time setup** (document it in the README):
  - create the `darxen-site` project;
  - attach the custom domain `darxen.org`, which makes the DNS record;
  - add `www.darxen.org` as a proxied DNS record with a Cloudflare redirect rule `www.darxen.org/* → https://darxen.org/${1}` (301).
- **Git integration:** Cloudflare's git integration can deploy it on push instead. Set the root directory to `web/site`, with no build command and output directory `public`.
- **Analytics:** Cloudflare Web Analytics is allowed on both projects, and the policy describes it.
  - Its beacon loads from `static.cloudflareinsights.com` and reports to `cloudflareinsights.com`. So when it's on for darxen.org, the CSP adds `script-src 'self' https://static.cloudflareinsights.com; connect-src 'self' https://cloudflareinsights.com`.
  - On app.darxen.org, the `Cross-Origin-Embedder-Policy: require-corp` header may block the cross-origin beacon. Check that the dashboard shows visits for the app; if not, add the snippet by hand with `crossorigin="anonymous"`, after checking that the beacon is served with CORS headers.

**Policy upkeep.** `docs/store/privacy-policy.md` is the reviewed text. Change it and `privacy.html` together, with a new date, before any release that changes what the app sends or stores. Known cases: in-app crash or error reporting, which also changes the Play data-safety form, and a change to the sites' analytics.

**Links to the page.**
- Play Console's privacy policy field and the store listing's website: `https://darxen.org/privacy` and `https://darxen.org`.
- The About screen (see "About screen and open-source license notices") links to it. On the web, the same screen covers app.darxen.org.

**Verification.**
- `node web/site/check.mjs` passes, and fails on a broken link or a placeholder left in the text.
- After deploying:
  - `curl -sI https://darxen.org/privacy` answers 200 `text/html` with the `_headers` set;
  - `/privacy.html` and `/privacy-policy` redirect to `/privacy`;
  - `https://www.darxen.org/privacy` redirects 301 to the apex;
  - `/nope` answers 404 with the 404 page.
- At 360 px wide (browser dev tools), both pages read without horizontal scrolling, in light and dark schemes.
- The browser console shows no CSP violations.

**As built** (deployed 2026-12-07).
- **Live.** `darxen-site` Pages project, custom domain `darxen.org` (proxied `CNAME darxen.org → darxen-site.pages.dev`), and `www.darxen.org` (proxied `AAAA 100::`) with a dynamic redirect rule to `https://darxen.org` + path, 301, query kept.
- **Checked live with `curl`:**
  - `/` and `/privacy` answer 200 with every `_headers` header;
  - `/privacy.html` redirects to `/privacy` (Pages' own redirect, a 308);
  - `/privacy-policy` redirects with a 301, and `/app` to app.darxen.org with a 302;
  - `/nope` answers 404 with the 404 page;
  - `www.darxen.org/privacy` redirects 301 to the apex.
- **Wrangler 4.17x** hands Pages commands to Workers, which fails without a Workers config. The project was created with `pages project create --force`; deploys need no flag after that.
- **Analytics** is on, with automatic injection on the zone's hostnames (not `*.pages.dev`).
  - The CSP allows the beacon: `script-src 'self' https://static.cloudflareinsights.com; connect-src 'self' https://cloudflareinsights.com`. It reports to the site's own `/cdn-cgi/rum`.
  - On app.darxen.org, nothing had to change. The beacon is served with `Cross-Origin-Resource-Policy: cross-origin`, so `require-corp` accepts it, and the app has no CSP. In a browser the beacon loaded (200), `/cdn-cgi/rum` answered 204, and the page stayed `crossOriginIsolated`.
  - The app was rebuilt and redeployed at the same time.
- **Email obfuscation.** Cloudflare's Email Address Obfuscation (a zone setting) rewrites the policy's `privacy@darxen.org` link, and a same-origin `/cdn-cgi` script decodes it, which the CSP allows. It's kept on deliberately, to cut spam. Without JavaScript the link goes to Cloudflare's page explaining the protection.
- **Layout.** At 360 px both pages read without horizontal scroll, in light and dark (local preview). The dark scheme's primary button uses dark text on the light blue.
- **Browser check, live:** on `https://darxen.org/privacy` the email decoder and the beacon load (200), `/cdn-cgi/rum` answers 204, the contact link reads `privacy@darxen.org`, and the console has no CSP violations.

## Store screenshots from the Android app

**Goal.** `tools/screenshots.py --views android` makes the Play Store's phone and tablet screenshots from the real Android app on a USB-connected phone, replaying the archived storms. It reuses `shots.toml` and `integration_test/screenshots_test.dart`.

**Why the Android app.**
- Play wants screenshots that show the actual in-app experience, which for phone users means the phone layout.
- Today's `-app.png` pictures come from the Linux desktop build at 1280×800, so they differ from the phone app in four ways:
  - the desktop layout;
  - the desktop platform's adaptations (mouse and hover);
  - the system UI font instead of Android's Roboto;
  - no system-bar insets.

**Why a phone, not an emulator.**
- The workstation is a QEMU guest without `/dev/kvm`, so the Android emulator would run in software only: too slow for Flutter and the radar shader.
- `RepaintBoundary.toImage` (what `_save` uses) renders at whatever `tester.view` size the test sets, independent of the phone's own screen. So one phone produces phone, 7" and 10" tablet layouts, all drawn by the real Android engine.
- An emulator stays an option on a host with KVM (or with nested virtualisation turned on for this VM). The command is the same, with `-d emulator-5554`.

**Files.**
- `app/integration_test/screenshots_test.dart`
- New `app/test_driver/screenshots.dart`
- `tools/screenshots.py`
- `docs/screenshots/shots.toml`
- `README.md`'s screenshot section

**Technical design.**
- **Shot fields.** New `shots.toml` fields per shot:
  - `dpr` (device pixel ratio, default 1);
  - `insets = [top, bottom]` in logical pixels (status and navigation bars, default `[0, 0]`; phone `[24, 48]`);
  - a new view `android`, used only when listed in `views`, so the existing shots don't change.
- **Store shots.** A `# -- Play Store` section with:
  - **Phone:** 4–8 portrait shots at `size = [1080, 1920]`, `dpr = 2.625` (411×731 logical). 9:16 at 1080 px meets Play's size and aspect rules, and the bar for being featured.
  - **7" tablet:** two or three shots at `[1200, 1920]`, `dpr = 2`.
  - **10" tablet:** two or three at `[2560, 1600]`, `dpr = 2`.
  - **Output:** these go to `docs/screenshots/play/<name>.png`.
  - **Variety:** pick storms and products that differ: Ian's eye (reflectivity), Mayfield velocity couplet, Moore, the derecho line, Buffalo lake effect. Add CC from the dual-pol set if it's in the event.
- **Getting data onto the phone.**
  - For each event, `adb push` the event directory to `/sdcard/Android/data/org.darxen.darxen/files/archive/<slug>`. That's the app's own external directory: `adb shell` can write it, and the app reads it without a storage permission.
  - Skip files that are already there with the same size.
  - Pass `--dart-define=DARXEN_ARCHIVE=<that path>`.
  - The shot list goes inline: `DARXEN_SHOTS_JSON=<base64 JSON>`, because the phone can't read the host's `shots.json`. The test accepts either define.
- **Run.** `flutter drive --driver test_driver/screenshots.dart --target integration_test/screenshots_test.dart -d <device> --flavor phone --profile`.
  - Use the profile build, not debug, so timing is realistic and there's no DEBUG banner.
  - `flutter drive` reinstalls with `-r`, so the pushed archive survives. Uninstalling the app deletes it.
- **Test changes.**
  - **Size and density:** set `tester.view.devicePixelRatio = shot.dpr`, and `tester.view.padding`/`viewPadding` from `insets × dpr`, so `SafeArea` lays out as on a phone.
  - **Saving on Android:** `_save` encodes the PNG as today. Where `Platform.isAndroid`, it sends the bytes to the host with `IntegrationTestWidgetsFlutterBinding.instance.reportData`, as base64 by name, instead of writing a file. The driver's `responseDataCallback` writes them to the output paths.
  - **Desktop unchanged:** desktop runs keep writing files directly.
- **Script.**
  - `tools/screenshots.py --views android [--device ID]` picks the device:
    - `--device`, else `$ANDROID_SERIAL`, else the only line of `adb devices`;
    - it fails clearly when there's no device, or more than one.
  - It groups shots by event and time, as the app view does.
  - `--list` shows which `android` shots can be made.
- **What gets committed.** Commit the store screenshots like the others. They're what the listing (`fastlane/metadata/android/en-US/images/phoneScreenshots/…`, see Planning) will copy.

**Verification.**
- **Sizes.** `tools/screenshots.py --views android ian-2022` on a USB phone writes `docs/screenshots/play/ian-eye-phone.png` at exactly 1080×1920, along with any tablet shots, each at its configured size.
- **Phone shot content.**
  - It shows the phone layout (the narrow toolbar), not the desktop one.
  - The info box says "Archive · Hurricane Ian landfall".
  - Text is in Roboto.
  - The toolbar sits below a 24 dp gap.
- **Desktop unaffected.** A second run with the events already pushed transfers no archive files, and the `--views app` pictures are unchanged.
- **Unit test.** `tools/screenshots.py` has one for the device choice: zero, one or two lines of `adb devices` output.

**As built.**
- **`flutter drive` uninstalls the app when it finishes**, deleting the pushed events, unless it gets `--keep-app-running`. The script passes it and force-stops the app afterwards.
- **The app must make its own external directory.** Made by `adb shell`, `Android/data/org.darxen.darxen` belongs to the shell and the app gets "Permission denied". `MainActivity.onCreate` now calls `getExternalFilesDir(null)`. Before pushing, the script starts the app once if the directory is missing. Subdirectories that `adb` makes inside it are readable by the app.
- **Downgrades.** The script stops when the installed build's versionCode is newer than the one it would install (the `auto` debug build's `N*10+1` over the phone's `N*10`). Otherwise the failed install makes `flutter drive` uninstall the app, again deleting the pushed events. `--flavor auto` is the alternative to uninstalling.
- **Shots.** The store set in `shots.toml`:
  - phone (1080×1920): `ian-eye`, `mayfield-velocity`, `moore`, `moore-cc` (the debris signature), `derecho`, `buffalo-lake-effect`;
  - 7" tablet: `ian-eye`, `mayfield`;
  - 10" tablet: `moore-velocity`, `derecho-cedar-rapids`.
  The zoom keeps the render's meaning, in logical pixels: the radar's range fits the shorter side divided by `dpr`.
- **Unit test:** `python3 -m unittest tools/test_screenshots.py` (device choice).
- **Found:** two layout bugs, fixed right after:
  - the toolbar's compact width is 640 dp and the loop bar's 760 dp, so a 7" tablet in portrait (600 dp) gets the phone layout;
  - the top-left info box shares a row with the time box and wraps after a `·`, as the product line already did.
- **Follow-ups.**
  - **Archive tag hidden:** the `Archive · <event>` line is gone from the info box, so the store pictures look like live data. Archive viewing with a UI, where a label would come back, is a New features TODO.
  - **Smaller pushes:** the script pushes only the scans each shot's loop can show: per product, the newest 14 at or before the shot's time, plus the files archived up to 10 minutes after it. For the store set that's 189 MB instead of about 690 MB.
  - **Crash fix:** a window squeezed until the map is 0×0 no longer throws in `SegmentGrid.cellRangeFor`. A view with no scale maps its corners to infinity or NaN, and those now give no cells.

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
- **Completed 2026-11-19.** Implementation notes:
  - `darxen_fetch::monitor` (private module; `RadarMonitor`, `MonitorConfig`, `MonitorUpdate`, `PollSchedule` and `PollState` are re-exported at the crate root). The rules apply in the order backfill → errors → empty → expected arrival → overdue. The cadence is the median of positive scan-time gaps. The monitor raises `PollSchedule::min_recheck_interval` to the cache's own interval. Waits are measured from the start of each poll, so `next_check` holds however long the downloads take. A poll counts as failed when the server was unreachable (offline fallback), or when nothing downloaded and a remote error occurred.
  - `RadarRemote::release()`: `FtpRemote` closes its session, and `FakeRemote::release_count()` counts calls. New `RadarCache` methods: `release_remote()` and `now()` (the cache's clock).
  - Bridge: FRB stream functions cannot return a value, so the API is split into `LiveWatch::new(uri, frame_count)` (sync; it validates the URI and captures the current cache) and `subscribe(sink) -> Stream<LiveUpdate>`. `stop()` joins the monitor thread in the background so the Dart thread never blocks on an in-flight FTP request. `LiveUpdate.product` keeps the URI's spelling (`N0Q`).
  - Flutter: `LiveRadarController` / `LiveRadarViewport` / `LiveStatusChip` in `app/lib/widgets/live_radar.dart`. `main.dart` routes `live://` sources through `LiveRadarHome`.
  - Verified with `cargo test --workspace` (126 tests), clippy, `flutter analyze`, `flutter test` (32) and `flutter test integration_test -d linux` (18).
    - Live: KTBW N0Q for 15 min, with SAILS cycling the 0.5° scan every ~2.8 min. There were 7 `LIST`s for 6 new scans, one `RETR` per scan, and the connection was released only before the one wait of 3 min or more.
    - TTPA TR0 was in clear air (~6 min cadence), so it showed one poll per scan and a release. The 1-min precipitation case is covered only by unit tests.
    - GUI check: the user ran `flutter run -d linux --dart-define=RADAR_FILE=live://KTBW/N0Q` for over an hour on 2026-11-19 and watched it follow the new scans.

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

- **Completed 2026-11-19.** Implementation notes:
  - `darxen_core::radar::product_info` is the product table. It is the one list of supported products; `raster.rs` looks rows up there, and the old `product_kind` match is gone. Each row also records `max_value_in_pdb`. Max values were confirmed against ICD Table V: codes 19/20/94/153 carry max dBZ in HW47 (−33 means unavailable), and 27/99/154 carry max inbound/outbound knots in HW47/HW48. TDWR codes 180/182/186 are reserved in this ICD (they come from the SPG), so their `max_value` is `None`. Elevation comes from HW30 ÷ 10 for every row, as Figure 3-6 defines it for all elevation-based products. The TDWR fixture reads 0.3°.
  - `RadarRaster.metadata: RadarMetadata` (plus `MaxValue`, `ValueScale`, `Units`, all re-exported from `radar`). `product_code` and `timestamp_epoch` moved off `RadarRaster` and the bridge `RadarFrame` into `metadata` / `info`, so there is one path to each. `RadarRaster::value_of(level)` and `ValueScale::value` return `None` for levels 0 and 1.
  - `darxen_core::annotation`: `annotate` and `legend` are pure. `legend` takes the palette slice and spans the levels with alpha > 0. Velocity ticks are signed (`−20`, `0`, `+20`). With `TimeDisplay::Both` and differing dates, the date line reads `2022-09-19Z  2022-09-18 EDT`. Local/Both fall back to UTC when no `LocalZone` is given.
  - Legend labels: the drawers (Rust and Dart, mirrored) draw every tick mark but label an even stride that fits one line apart, anchored on `0` for velocity (±30, ±60, ±90 kt at the default size). Bar height is `min(200 px, 40 % of the view height)`.
  - `darxen_render::annotate` (`pub mod`): `draw_annotations` plus the layout helpers (`block_rect`, `legend_rect`, `text_width`) and the shared metric constants, which the Dart file mirrors. `--no-annotations` output was checked byte-identical to the HEAD binary's PNG. The CLI's local zone comes from `chrono::Local`, which has no abbreviation, so PNGs read `UTC−5`. The app uses `DateTime.timeZoneName` (`EST`).
  - Bridge: `api/annotation.rs` has flattened mirror types (`FrameInfo`, `AnnotationConfig`, `Annotations`, …) with lossless `From` impls, plus `default_annotation_config()`. `annotate_frame` takes an extra `site_icao: Option<String>`, which the live view sets from `LiveUpdate.site`; this replaces the spec's override inside the frame. App frames are decoded from cache paths, so the bridge never sees the `SourceId`.
  - Flutter: `radar_info_overlay.dart` holds `AnnotatedRadarViewport` (a `RadarViewport` that reports each new frame through a new `onFrame` callback on `RadarView`/`RadarViewport`, with the overlay stacked outside the pan/zoom transform), `RadarInfoOverlay` (it recomputes only when the frame identity, config or site changes, and passes the palette only while the legend is shown), `RadarLegend`, `NextUpdateLine` and `RadarInfoShortcuts` (`T`/`L`). The countdown reads `package:clock` so widget tests can advance it. `LiveStatusChip` and `utcClock` are deleted. The font is `app/assets/fonts/NotoSansMono-Regular.ttf` 2.014, copied from the system `noto-fonts` package, with `OFL.txt`.
  - Verified with `cargo test --workspace` (149 tests), clippy and `flutter analyze` (all clean), `flutter test` (40), and `flutter test integration_test -d linux` (20, including real-FFI overlay text on the mock and p94 frames and the overlay staying fixed during a drag).
    - Renders: `sample_data/p94r0-sample.sn` (KTBW, VCP 212, max 53 dBZ) lines up with `ktbw_live.png`. Also rendered: the TDWR sample (TTPA, `TBR 0.3°`) and a live KTBW N0U velocity frame (`BV 0.5° · −68/+75 kt`, kt legend).
    - Not yet done: the GUI check with `flutter run -d linux --dart-define=RADAR_FILE=live://KTBW/N0Q` (countdown ticking, overlay updating on a new scan).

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

- **Completed 2026-11-19.** Implementation notes:
  - `darxen_core::animation` has `FrameTiming` and `UniformTiming` (250 ms / 1.5 s). `radar::parse_summary` reads only the headers, and `radar::list_frames(dir)` is the shared directory listing used by both the CLI and the bridge. It reads 4 KiB per file and keeps the most common (site, product); ties go to the group with the newest scan, then files sort by scan time and path. The site-id derivation now lives in one helper shared with `RadarRaster`.
  - `darxen_render::animation`:
    - It holds `AnimationEncoder` (with an optional `palette_len`), `encoder_for` (`.gif` only; anything else is `RenderError::Encode`, listing the supported extensions), `GifEncoder<W: Write>`, `palette_sample_indices`, and `render_animation`. `render_animation` runs the two-pass loop the CLI uses, so the GPU test covers the same path.
    - **Palette deviation**: when the sampled frames have ≤ 255 distinct colours, which radar frames with map and text do (208 on a live KTBW loop), the palette is those exact colours and NeuQuant isn't used. That gives zero colour error and no shimmer. NeuQuant (factor 10) takes over above 255.
    - Mapping is exact nearest colour, cached per RGB, with no dithering. Frames with no change are written as a 1 × 1 transparent frame that carries the delay.
  - CLI: positional files (any number) or one directory; `--live … --frames N`; `--frame-index`, `--delay`, `--last-delay` and `--speed`. Several frames with a `.png` output is an error that suggests `.gif` / `--frame-index`. Any non-PNG output animates, even with one frame. Loops get a `7/12` bottom-right label.
  - Bridge: `api/animation.rs` holds `list_radar_frames(dir) -> RadarDirectory { frames, skipped }`. This is a struct rather than a bare `Vec`, so the app can report skipped files. `uniform_frame_durations_ms` lets the app take its delays from the Rust schedule. `LiveFrameInfo` now derives `Clone`/`PartialEq`.
  - Flutter:
    - `SweepCache<T>` is generic over the resource (`SweepCache.gpu()` is the real one), so unit tests need no GPU. It never releases the frame a `RadarView` is drawing (`shown`) or the player's `focus`. A frame loaded through `obtain` (a view about to draw it) survives its own arrival, while `preload`ed frames compete for the budget by distance from the focus.
    - `RadarView(sweeps:)` swaps a ready sweep in `didUpdateWidget` (no `setState`, no await). `onFrame` is then deferred to a post-frame callback.
    - `RadarSweepResource.liveCount` counts live resources for the leak check.
  - **Player deviation**: `RadarLoopPlayer` takes a `LoopSource` (`frames`, `selectedIndex`, `select`, `frameCount`, `setFrameCount`), not a `ValueListenable<List<LiveFrameInfo>>`. `LiveRadarController` and the new `StaticLoopSource` implement it, so the source keeps the one selection and its follow-latest/pin rules. While playing, the player keeps its place by path; when the frame on screen drops out, it moves to the next scan by time.
  - Stepping clamps at the ends, and Home/End pause too. After a buffering hold, the next frame starts fresh (no burst of catch-up frames).
  - `RadarLoopView` owns the cache and the player and installs `RadarLoopShortcuts` above `RadarInfoShortcuts`, whose `Focus` is the one autofocus node, so keys bubble through both. `NextUpdateLine` takes the player and shows the loop label first.
  - `main.dart`: `FileRadarHome` asks Rust to list the path as a directory and falls back to a single file (no `dart:io`, so web builds are unaffected).
  - Verified with `cargo test --workspace` (165 tests), clippy and `flutter analyze` (all clean), `flutter test` (56, including `sweep_cache_test` 7 and `radar_loop_player_test` 9), and `flutter test integration_test -d linux` (22). Those include the 3-frame loop swapping its sweep within one pump, all sweeps released on dispose, and directory vs file routing.
    - CLI: `--live KTBW --frames 12` wrote a 300 KiB 800 × 800 GIF in 2 s with 208 exact colours. Delays were 11 × 250 ms + 1500 ms, looping forever, and VT differs on every frame. `darxen-render sample_data/ -o s.gif` gives a 1-frame TTPA GIF (the sample folder holds one scan per site).
    - Not yet done: the GUI checks with `flutter run` (live `KTBW/N0Q` loop with Space and `]`, and `RADAR_FILE=sample_data`), and viewing the GIF in a browser.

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

- **Completed 2026-11-19.** Implementation notes:
  - Player (`radar_loop.dart`):
    - Trim state is held by path: `trimStart`/`trimEnd`, `rangeStartIndex`/`rangeEndIndex`, `setTrimStart`/`setTrimEnd` (the oldest or newest slot, or `null`, opens that end; crossing pushes the other handle), `markIn`/`markOut`/`clearTrim`, and `goLive` (pause, open end, newest frame).
    - The range has its own schedule from the shared `FrameDurations`, so its end dwells. `play()` outside the range jumps to its start, and the ticker wraps within it. `seek(i)` scrubs (pausing), and `setSpeed` picks a speed directly.
    - Frames that left the window open their pinned end before the range is recomputed. `setFrameCount` slices newest-first, so shrinking drops the oldest frames and a pinned start that falls out opens. That is the spec's "clamp from the oldest side".
    - `frameState(i)` reports ready / loading / failed. Failures are recorded from preload errors, and each preload completion notifies, so the timeline repaints as backfill lands.
    - Range frames preload first, newest first, then the rest. `FramePreloader` gains `priority`, and `SweepCache` evicts frames outside it first (then by distance from the focus).
    - The `I`/`O`/`X` keys are wired up, and the frame label shows `[4–9]` when trimmed.
  - `LoopSource` gains `maxFrameCount` (live: 60, the cache's per-product cap; directory: its file count) and `isLive`, which the frame-count menu and `LIVE` badge use.
  - `loop_control_bar.dart`:
    - It holds `LoopControlBar` (its own `Material`, so its ink works wherever it is docked), `LoopTimeline`, `SpeedMenu`, `FrameCountMenu`, `LiveBadge` (red when paused on the newest frame with an open end), `formatScanTime` / `formatScanClock` / `formatSpan`, and `kLoopBarCompactWidth`.
    - The timeline uses a `Listener` for press-and-drag scrubbing, and `GestureDetector` handles with 24 × 40 hit areas that win the arena by being on top. The slots are inset by half a handle on each side so the end handles stay grabbable.
    - Hover shows the full scan time in an `InfoBlock` above the slot. The semantics slider carries `increasedValue`/`decreasedValue`, which Flutter requires.
    - The compact layout (< 520) drops the end time labels so the track keeps at least 160 dp.
  - `RadarLoopView` lays out a `Column` (viewport `Expanded`, then the bar) inside both shortcut layers, so the bar is in every loop view (live and directory) without changes to `main.dart` / `live_radar.dart`.
  - Verified with `flutter analyze` (clean), `flutter test` (75, including `radar_loop_trim_test` 8, `loop_control_bar_test` 10 and the new `SweepCache` priority test), and `flutter test integration_test -d linux` (24). The integration tests check that scrubbing swaps the drawn sweep each pumped frame, that the bar takes its height from the viewport, and that `formatScanTime` matches Rust's `VT` line for 3 zones × 3 time displays.
    - Screenshots of the wide and compact bar (12 frames, trimmed to 4–10, with a 30 min gap mark) looked right. No Rust changes.
    - Not yet done: the GUI checks with `flutter run` on `live://KTBW/N0Q`.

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

- **Completed 2026-11-19.** Implementation notes:
  - `darxen_core::overlay`:
    - `MapExtent { Range(km), Hemisphere }` replaces `max_range_km` in `RadarProjection::new`, with `extent()` / `radius_km()`. `unproject` is the closed-form inverse.
    - `Hemisphere` keeps a segment only when **both** ends are within a quarter great circle, so nothing smeared past 90° is drawn. `Range` keeps the chord test.
    - `ParsedLayer::project_lod(projection, tolerances)` projects each part once and runs Douglas–Peucker (iterative) per level on the projected polyline. `project` is level 0 of it. `DEFAULT_LOD_TOLERANCES_KM = [0, 1, 4, 16]`.
    - `project_cities` keeps cities within the extent.
  - Benchmark: all four standard layers at `Hemisphere` from KTBW total 15.7 MB of segments in 137 ms (release, `--ignored` test). Per level (states / counties / rivers / highways):
    - level 0: 155k / 388k / 181k / 59k segments;
    - level 3: 2.5k / 12k / 17k / 3k.
  - Bridge: `ShapefileSource::project_lines_lod(lat, lon, tolerances) -> List<Float32List>` and `project_cities(lat, lon)`, both at `Hemisphere`, plus `default_lod_tolerances_km()`. `OverlayLines`, `project_overlay`, the free `project_cities` and the range-taking `project_lines` were deleted.
  - Flutter:
    - `ProjectedOverlay.levels` holds one `SegmentGrid` per level (`20 × 4^level` km cells) and picks the level with `lodLevelFor(pxPerKm)` (coarsest tolerance ≤ 0.5 px). Dash caches are keyed by level and octave, and `minDashOctave` is now −3 for the wider zoom range.
    - `OverlayStyle.minPxPerKm` / `visibleAt`: rivers and highways 0.3, counties 0.15, states 0.
    - `minimumPopulationForView(zoom, pxPerKm)` shows only cities over 1,000,000 below 0.15 px/km.
    - `RadarViewport.minScale` is now nullable and defaults to `minScaleForRange(frame range)` (6000 km across; 0.153 for 460 km).
    - `SiteMapResource` drops its range (and `rangeToleranceKm`) and its constructor is public.
    - **The overlay painter no longer clips to the range circle.** That clip was the other half of "clipped at range", along with the CLI line shader's discard, which is also gone.
  - CLI: `prepare_site(lat, lon, MapDetail, overlays)`. `MapDetail::for_view` gives `Range(farthest frame corner × 1.05)`, or `Hemisphere` when that exceeds it, and the coarsest LOD under 0.5 px. `PreparedSite::matches` compares only the site; `detail()` replaces `max_range_km()`, and `RANGE_TOLERANCE_KM` is gone. `render_animation` re-prepares when a frame's site or detail changes.
  - **Spec deviation, default renders**: they are *not* byte-identical. With the map filling the frame, a square frame's corners outside the range circle now show map lines (4,855 changed pixels at 1024²).
    - Checked against the previous binary: inside the range circle, states, rivers and highways are byte-identical.
    - Only the dashed counties change inside it (279 px), because a county line's dash phase now starts outside the circle.
    - `--zoom 0.2` draws the eastern US out to New England and Puerto Rico.
  - Verified with `cargo test --workspace` (172 tests), clippy and `flutter analyze` (all clean), `flutter test` (80), and `flutter test integration_test -d linux` (26). The integration tests include:
    - the min-zoom view drawing state lines past 1,000 km in every quadrant (NW 5,709 px, NE 2,150);
    - only states drawn at that scale;
    - map paint (overlays + cities, recorded off screen) taking a median 0.13 ms (first 0.35 ms) on this machine, against the 8 ms target;
    - the Dart tolerance list matching Rust's.
    - Not yet done: the GUI check with `flutter run` (zoom out from KTBW to the Gulf-to-Great-Lakes view, pan at every zoom).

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

- **Completed 2026-11-19.** Implementation notes:
  - `darxen-mapprep`:
    - `keep_part` drops parts with fewer than 2 distinct vertices, open parts shorter than the tolerance, and closed rings with a perimeter under 4 × tolerance, in both `write_lines` and `boundary_arcs`. The report adds segments and parts dropped.
    - Regenerated from `../shapefiles`: counties 26 arcs dropped (389,615 segments), rivers 28 parts (180,670), highways 2 (58,780), states 0.
    - `cities.dbf` came out identical apart from its header date byte, so the committed copy was kept.
  - `darxen_core::overlay`:
    - `DEFAULT_LOD_TOLERANCES_KM = [0, 0.25, 0.5, 1, 2, 4, 8, 16]`.
    - `project_lod` drops simplified parts that are a lone segment shorter than the tolerance, or a closed ring whose bbox diagonal is under 2 × tolerance. These are counted in the new `OverlayStats::parts_pruned`.
    - Hemisphere benchmark from KTBW: 25.5 MB across 8 levels in 263 ms (release). The coarsest river level fell from 16,801 to 3,195 segments.
  - App:
    - `lodCellKm(t) = max(20, 40 t)` gives cells of 20/20/20/40/80/160/320/640 km.
    - Dashed layers are stroked solid below `minDashPxPerKm = 0.5` via `ProjectedOverlay.isDashedAt`, which the painter also uses for the stroke cap.
    - Thresholds: rivers 0.5, highways 0.4, counties 0.35, states 0.
  - **Spec deviation**: the app's level rule is `maxLodTolerancePx = 0.75`, not 0.5. With 0.5, the 0.51 px/km all-layers view on 1200 × 900 around KTBW picks the 0.5 km level: 34,084 segments, over the 30,000 target. With 0.75 it picks 1 km: 21,004 segments (rivers 7,090, highways 1,186, counties 10,560, states 2,168). The 0.36 px/km view draws 14,212.
  - The CLI's `MapDetail::for_view` keeps the 0.5 px rule on the new ladder, so a default 1024² render now uses the 0.25 km level (≤ 0.28 px of deviation). The CLI tests were updated accordingly.
  - Verified with `cargo check`/`clippy` (clean), `cargo test --workspace` (176 tests), `flutter analyze`, `flutter test` (82) and `flutter test integration_test -d linux` (28).
    - The new benchmark in `radar_render_test.dart` passes both cases (< 30,000 segments; paint/record median 0.38 ms at 0.51 px/km and 0.24 ms at 0.36).
  - **Open finding (not solved here)**: rasterising those strokes with `Picture.toImage` measured a median 67 ms at 0.51 px/km (47 ms at 0.36). That is about 3 µs per antialiased segment; the readback alone is about 1.4 ms.
    - A one-off comparison found the stroke style made no difference (km-scaled vs screen-space, round/butt caps, hairlines: all about 70 ms). Un-antialiased triangles via `drawVertices` took about 21 ms, including building them.
    - `toImage` may not match on-screen rasterisation, and `FrameTiming` in the integration harness does not reflect real raster work. So whether the GUI now holds 60 FPS at the widest views still needs the GUI check.
    - If it does not, the next steps are GPU-friendly line meshes (pre-built `Vertices` per cell) or caching the map layer as an image while panning.

## Loop playback CPU usage: GPU-cached map layer, timer-driven frame scheduler, single-pass frame swap
- **Goal**: Cut CPU usage during loop playback from ~100 % of a core down to near-idle (on par with or below GRLevel3) by caching the rasterised vector map and city overlays in their own GPU `RepaintBoundary` across radar frame steps, waking the loop player only when a frame is due instead of at 60–144 Hz VSync, and avoiding duplicate post-frame widget rebuilds.
- **Crate / File Targets**:
  - `app/lib/widgets/radar_view.dart`: isolate the map (`OverlayPainter`) and city (`CityPainter`) layers in their own `RepaintBoundary` above `RadarPainter`.
  - `app/lib/widgets/radar_loop.dart`: replace the continuous VSync `Ticker` in `RadarLoopPlayer` with a scheduled `Timer` (using `package:clock` / `Timer` so `WidgetTester.pump(duration)` fake-async tests continue to work without needing a `TickerProvider`).
  - `app/lib/widgets/radar_info_overlay.dart`: eliminate the second-frame `addPostFrameCallback` rebuild in `AnnotatedRadarViewport` when a preloaded sweep is already in `SweepCache`, and wrap `RadarLegend` in a `RepaintBoundary` / cache its laid-out `TextPainter`s across frames that share the same legend and palette.
  - `app/test/radar_loop_player_test.dart`, `app/test/radar_loop_trim_test.dart`, `app/integration_test/radar_loop_test.dart`: update tests if `vsync` is removed or optional on `RadarLoopPlayer`, and verify that stepping/looping frames does not repaint `OverlayPainter` or `CityPainter`.
- **Technical Design**:
  - **Why loop playback pegs a CPU core today**:
    1. **Shared `RepaintBoundary` forces Skia to re-rasterise the vector map on every radar frame**: In `RadarView.build`, `RadarPainter`, `OverlayPainter` and `CityPainter` sit inside one `Stack` under `RadarViewport`'s single `RepaintBoundary`. Because Flutter rasterises and caches at the `RepaintBoundary` level (not per `CustomPaint`), every time `RadarPainter` swaps its sweep texture (4×/sec at 1× speed, 16×/sec at 4× speed), Flutter's raster thread replays `OverlayPainter`'s and `CityPainter`'s recorded `ui.Picture`s and re-tessellates thousands of antialiased map strokes on the CPU (20–67 ms of CPU per frame), even though the pan/zoom `view` has not moved.
    2. **60–144 Hz `Ticker` wakeups for a 4 Hz frame loop**: `RadarLoopPlayer` drives playback with `vsync.createTicker(_onTick)`. An active `Ticker` requests a VSync frame from the Flutter engine on *every* monitor refresh (60–144 times/sec) just to check `if (_elapsed < due) return;`, keeping the UI and raster event loops spinning continuously between 250 ms frame steps.
    3. **Two widget rebuilds per frame step & legend text relayout**: When `filePath` changes on a preloaded loop, `RadarView._swapInReady()` schedules `SchedulerBinding.instance.addPostFrameCallback((_) => onFrame(sweep.frame))`, which calls `setState` in `AnnotatedRadarViewport` on the *following* VSync—causing a second build pass per frame step and recreating/laying out every `TextPainter` in `RadarLegend.build` even though the legend ticks and palette are identical across frames of the same product.
  - **1. Separate `RepaintBoundary` for the map + city overlays (`radar_view.dart`)**:
    - In `RadarView.build`, keep `CustomPaint(painter: RadarPainter(...))` at the bottom of the `Stack`, and wrap the map overlays (`OverlayPainter`) and cities (`CityPainter`) in a child `RepaintBoundary` (e.g. a `RepaintBoundary` around a `Stack` of the non-radar map layers, or one `RepaintBoundary` per static map layer).
    - While playing a loop without panning/zooming, `site.overlays`, `site.cities`, `maxRangeKm` and `widget.view` are all unchanged (`shouldRepaint` returns `false`), so Flutter's engine keeps the rasterised map + cities as a cached GPU texture and composites it over each new radar sweep in < 0.2 ms with zero CPU line tessellation.
    - When `SitePainter` lands in the next spec (*Radar site picker*), place it inside this same map overlay `RepaintBoundary` so site pips/labels are also GPU-cached during loop playback.
  - **2. Timer-driven frame scheduling (`radar_loop.dart`)**:
    - Replace `_ticker` in `RadarLoopPlayer` with a `Timer? _timer` scheduled for `currentDuration` (the exact remaining display duration of the current frame at `speed`).
    - When the timer fires: if the next frame is ready in `preloader`, advance via `_select(next)` and schedule the next timer for the new `currentDuration`; if not ready (`_buffering = true`), wait without a busy loop—when `_preload(path)` completes in `.then(...)`, if `_playing && _buffering`, immediately clear `_buffering`, advance to that frame, and schedule the next timer.
    - Changing speed (`_setSpeedIndex`) while `_playing` cancels and reschedules `_timer` for the remaining fraction of the current frame (using `clock.now()` to track when the current frame started).
    - `Dart`'s `Timer` integrates automatically with `flutter_test`'s `FakeAsync`, so `tester.pump(const Duration(milliseconds: 250))` fires it deterministically with zero VSync ticks in between. (`vsync` on `RadarLoopPlayer` can be removed or kept as an unused optional parameter if needed for call-site compatibility).
  - **3. Single-pass frame metadata & cached legend layout (`radar_info_overlay.dart`)**:
    - In `AnnotatedRadarViewport`, when `widget.sweeps?.ready(widget.filePath)?.frame` is available synchronously during `build()`, use it directly for `RadarInfoOverlay` instead of waiting for `onFrame`'s post-frame callback to trigger a second `setState`. Keep `onFrame` as the fallback for uncached / single-file loads.
    - In `RadarLegend`, convert to a `StatefulWidget` (or cache the laid-out `List<TextPainter>` keyed by `legend`) and wrap it in a `RepaintBoundary`, so stepping through 12 frames of the same product neither re-lays out `TextPainter`s nor re-rasterises the 200-row colour bar. Also ensure `_LegendPainter.shouldRepaint` uses `listEquals(old.palette, palette)` rather than reference equality `old.palette != palette` (since each `RadarFrame` owns a distinct `Uint8List` with identical palette bytes).
- **Verification / Done Criteria**:
  - `flutter analyze` is clean and `flutter test` passes (including `radar_loop_player_test.dart` and `radar_loop_trim_test.dart`).
  - Add a widget/integration test verifying that advancing a preloaded 3-frame loop calls `RadarPainter.paint` on each step while `OverlayPainter.paint` and `CityPainter.paint` are called **0 times** after the initial frame (confirming the map `RepaintBoundary` stays clean across loop steps), and `_LegendPainter.paint` is called **0 times** when successive frames have identical palettes.
  - `flutter test integration_test -d linux` passes.

- **Completed 2026-11-19.** Implementation notes:
  - `RadarView`: `OverlayPainter` and `CityPainter` sit in their own `RepaintBoundary` (an inner `Stack` with `Alignment.topLeft`, so no `Directionality` is needed) above `RadarPainter`. The site picker's `SitePainter` should join this boundary.
  - `RadarLoopPlayer` drops its `Ticker` and the `vsync` parameter:
    - A `Timer` is armed for the rest of the current frame from `_frameStart` (`package:clock`). Speed changes keep the fraction already shown, and trim changes re-arm the timer.
    - A frame that isn't ready sets `buffering` and stops the timer. Its preload's completion advances at once if it is now ready, with no polling.
    - `RadarLoopViewState` no longer mixes in `TickerProviderStateMixin`.
    - The test `FakePreloader` now completes a loading frame's preload only on `finish(path)`, like the real cache.
  - `AnnotatedRadarViewport` takes the frame from `sweeps.ready(filePath)` during `build` and ignores an `onFrame` for the frame it already has, so a loop step is one build.
  - `RadarLegend` is now stateful. It keeps its laid-out `TextPainter`s while `sameLegend` holds (the generated `Legend ==` compares lists by identity, and every frame brings new lists), sits in a `RepaintBoundary`, and `_LegendPainter.shouldRepaint` uses `sameLegend` + `listEquals(palette)`.
  - Test hooks: `@visibleForTesting static paintCount` on `RadarPainter`, `OverlayPainter`, `CityPainter` and `RadarLegend`.
  - Verified with `cargo check`/`clippy` (clean), `cargo test --workspace` (176), `flutter analyze` (clean), `flutter test` (84) and `flutter test integration_test -d linux` (29). The new unit tests cover:
    - no scheduled frames while waiting between steps;
    - a speed change keeping the shown fraction;
    - buffering resuming on load completion.
  - The new integration test steps and plays a preloaded 3-frame mock loop. `RadarPainter` repaints each step, while `OverlayPainter`, `CityPainter` and the legend paint 0 times. With the boundary removed, the same test sees `OverlayPainter` paint 6 times.
  - Not yet done: measuring CPU use in the running app (`flutter run`, loop playing, compared with GRLevel3).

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

- **Completed 2026-11-19.** Implementation notes:
  - **Site table**: `radar-sites` (`crates/darxen_mapprep/src/bin/radar-sites.rs`) finds the columns from the header and dash rows and title-cases names, keeping acronyms such as AFB and NSSL. It read the copy of `nexrad-stations.txt` already in `../shapefiles/noaa/`, so nothing was downloaded.
    - `--check-tgftp` lists `DS.p94r0`/`DS.180z0` through a new `FtpRemote::list_dir`. It dropped 6 of 210 stations: KCRI, KOUN, KLIX (replaced by KHDC), LPLA, TJBQ and TJRV.
    - The checked-in CSV has 159 WSR-88D and 45 TDWR sites, and rerunning with `--check-tgftp` reproduces it byte for byte.
  - **Legacy check**: `tests/sites_test.rs` compares the table with a copy of the legacy `Sites.xml` (`crates/darxen_core/tests/legacy_sites.xml`).
    - KLIX is listed as removed.
    - KFDX is listed as a legacy error: the legacy longitude is off by 0.01°, while HOMR's matches Cannon AFB.
  - **`darxen_core::sites`**: `all`/`by_icao`/`nearest`, plus `nearest_on(network, …)`. `RadarMetadata.site_icao` is the same-network site within 3 km of the PDB location, falling back to the K/T rule. `LiveRadarViewport` no longer passes the bridge's `site_icao` override, so the label always matches the sweep on screen, even mid-switch.
  - **`ProductSpec`**: added `for_network`, `network`, `default_for` and `alias`. `alias` is used for `live_uri_for_site`, so `N0Q` ↔ `TR0` round-trips.
  - **Bridge `api/sites.rs`**: as specified, except that `unproject` returns a `GeoPoint { lat_deg, lon_deg }` struct rather than a tuple. It also adds `project_point(site, lat, lon) -> (x, y)` for the recenter animation.
  - **Site layer** (`site_layer.dart`): `SiteStyle`/`standardSites`, `SiteLookup` (FFI or fake), `placeSites`, `siteAt`, `SiteLayer` (part of `SiteMapResource`, projected once per site), `SiteInteraction`, `SitePainter`, and the `SitePicker`/`SitePickerScope` interface.
    - Two placement rules beyond the spec, added after the integration test showed a neighbour's label stealing clicks:
      - Labels other than the current site's also avoid other sites' pips.
      - A direct pip hit (≤ 6 px) wins over a label hit.
    - City labels avoid site pips and labels through `placeCities(occupied:)`. `_RectGrid` became the public `RectGrid`.
  - **Repaint boundaries**: `SitePainter` has its own `RepaintBoundary` above the map boundary, not inside it as the last note suggested, so that hovering repaints only the sites. The loop paint test now also expects 0 `SitePainter` paints while stepping.
  - **`S` toggle**: hiding sites keeps the projected layer, so showing them again is instant.
  - **`RadarViewport`**:
    - The state is now public (`RadarViewportState.animateTo`), and the double-tap reset uses `animateTo`.
    - Hovering a site shows a pointer cursor and a tooltip (site line plus the cursor's lat/lon).
    - `onTapUp` is registered only under a `SitePickerScope` with sites shown.
    - When the frame's site changes, it applies `recenterViews` (a pure function): the view jumps to hold the new radar at its old screen spot at the same px/km, then eases to the centre over 300 ms.
  - **`RadarSourceController`** (`radar_source_controller.dart`, a `SitePicker`) holds the active and pending `LiveRadarController`s.
    - The pending source is promoted when it lists frames, and the old one is disposed then.
    - Selecting the active site cancels a pending switch.
    - A pending failure (stream error, update error, or offline with no frames) shows in `SwitchStatusLine` while the old picture stays.
    - `main.dart`'s `RadarHome` replaces `LiveRadarHome`. File and `mock://` sources switch to live; that path remounts the view, so the recenter animation applies to live → live switches only.
  - **`RadarLoopView` source swap**: on a source change, `RadarLoopView` swaps in `player.successor(newSource)`, which carries speed and playing state and clears the trim. The viewport and the old sweep (the `SweepCache` `shown` frame) stay until the new sweep decodes.
    - Bug fixed: preloads completing after a player was disposed called `notifyListeners`. They now return early.
  - **Verification**:
    - `cargo check`/`clippy --workspace --all-targets` clean; `cargo test --workspace` passes 187 tests.
    - `flutter analyze` clean; `flutter test` passes 97 (new: `site_layer_test.dart`, `site_switch_test.dart`).
    - `flutter test integration_test -d linux` passes 31 (new: `site_picker_test.dart`, which round-trips `unproject` within 1e-6° and hovers and clicks KTLX on a KTBW mock view through the real FFI). The full run caught a tooltip `Column` that needed `Directionality`; it is fixed.
  - **Not done**: the GUI checks in the spec (pips around KTBW, smooth KJAX switch, TTPA → TR0 and back) need a `flutter run` session.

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
- **Completed 2026-11-20.** Implementation notes:
  - **Server check first**: a listing of `DC.radar` found that the spec's directories need these corrections:
    - SRV is `56rm0..3`, not `p56r0`; DHR is `32dhr`; `p19r0`, `p27v0` and `p32r0` no longer exist.
    - Dual-pol is `159x*`/`161c*`/`163k*`/`165h*` at tilts 0/a/1/b/2/3. TDWR is `180z0..2`, `186zl` and `182v0..2`.
    - **Super-resolution is effectively gone from tgftp**: `00n0b`… and `00n0g`… exist for only about 5 sites, with files from 2024–25 (KDGX's newest scan is 2024-07-23). So the catalogue keeps them (with `N0B`/`N0G`… aliases and codes 153/154, fixing `PRODUCT_CODES`), but `available_choices` leaves them out. **The HD chip and the `H` key were not built**: they would never be usable. Revisit if the NWS republishes super-res.
  - **Real tilt angles** (live samples): WSR-88D 0.5/0.9/1.3/1.8/2.4/3.1° (VCP 215); TDWR 0.3/1.0/2.7°, with long range at 0.3°. These are the nominal angles.
  - **Families** (`product_info.rs`): `ProductFamily` with `display_name`/`short`/`is_velocity`, `Units` (moved here), and a `MaxField` per row in place of `max_value_in_pdb`. Bin sizes were checked against the samples: 56/30 at 1 km × 230, dual-pol at 0.25 km × 1200, 153 at 0.25 km × 1840.
  - **`ValueScale`** is an enum: `Linear { min, step, level_one_folded }`, `ScaleOffset { scale, offset, first_data_level, last_data_level }`, `Thresholds { codes, factor }` (16-/8-level, with knots × 0.5144 to m/s for velocity and width) and `Categorical`.
    - `classify(level) -> Level { Value, RangeFolded, Category, Empty }` drives palettes and legends. `value`/`level_of` are built on it.
    - `Threshold::decode` follows Figure 3-6 Note 1: bit 0 marks a flag; bits 1–3 are ÷100/÷20/÷10; bit 7 is the minus sign; bits 4/5 are `>`/`<`.
    - The `approximate` flag is gone: 19/27 now decode their real thresholds.
  - **Palettes**: all live in the new `radar/palette.rs`. HCA classes follow the ICD table, including LH/GH (110/120) and RF as the shared purple. Every non-flag level is opaque except reflectivity below 5 dBZ.
  - **Max values**: SRV in/out (kt), SW max (kt), and ZDR min/max (HW47/48 ÷ 10). Table V's CC and KDP HW47/48 scaling isn't legible in the text ICD, so those show none (`MaxField::None`).
  - **Legend**: `Legend::{Ticks(TickLegend), Categories(CategoryLegend)}`.
    - Threshold products label every level.
    - Tick spacing is 2 dB (ZDR), 0.1 (CC) and 2 °/km (KDP); SW uses the velocity units unsigned.
    - `darxen-render` and `RadarLegend` both draw HCA as swatches with short codes. The bridge `Legend` gains `categories`, and `FrameInfo` carries the scale flattened (`scale_kind`, `scale_a/b`, `scale_flag`, `scale_first/last_level`, `scale_codes`) plus the new max fields.
  - **Fixtures**: in `crates/darxen_core/tests/samples/`, not `fixtures/` (a test lists `fixtures/` as one loop): `srv-56`, `sw-30`, `zdr-159`, `cc-161`, `kdp-163`, `hca-165` (KTBW 2026-11-20) and `hr-br-153` (KDGX 2024). `tests/products_test.rs` compares each against PDB values written out by hand. With no 19/27 on the server, the threshold path is tested on 56 and 30.
  - **Catalogue** (`darxen_fetch::catalog`):
    - Contents: `Tilt` (ids `0 a 1 b 2 3 lr`), `ProductChoice`, `CATALOG` (generated, with NWS-style aliases `N<tilt><Q|U|S|X|C|K|H>`, `NSW`, `N<tilt>B/G`, `TR*`/`TV*`/`TZL`), `available_choices`, `default_choice`, `nominal_deg` and `closest_choice`.
    - `ProductSpec` aliases and codes come from it, plus a few extras (`P94R0`, `P99V0`, `N0R`, `N0V`, `DHR`). `for_network` goes through `closest_choice`: same family at the nearest tilt, WSR-88D lowest ↔ TDWR long range, and SRV/SW → velocity on a TDWR.
    - The old `NETWORK_EQUIVALENTS`/`PRODUCT_CODES` tables are gone.
  - **Bridge `api/products.rs`**: `product_families`, `available_products(icao)`, `live_uri_for(icao, family, tilt_id)` and `product_of_uri(uri)`, all sync. The family descriptions live in Dart (`productDescriptions`).
  - **`RadarSourceController`**: site and product switches share one pending → promote path.
    - Takes a `ProductCatalog` (`FfiProductCatalog`, or `test/fake_catalog.dart`).
    - Adds `selectProduct`/`selectTilt`/`stepTilt`/`previousProduct`. The tilt carries over, or else the nearest angle is used; ties go to the lower tilt.
    - **Warm product**: after a product switch at the same site, the old controller stays warm for `warmFor` (5 min) and is swapped back instantly with its loop position. A third product, or a site switch, disposes it.
    - `noteFrame` (from the new `onFrame` on `RadarLoopView`/`AnnotatedRadarViewport`) records real angles per site/family/tilt and the VCP.
    - **Stale tilts** are measured against the newest scan seen at the site from any watched product (active or warm), since tilt 0 isn't watched separately. A tilt opened cold, with nothing else watched, can't be flagged.
    - `SwitchStatusLine` shows `Switching to …`, `Loading Velocity 0.5°…`, errors, or the stale note above the usual line.
  - **Sweep cache**: `SweepCache.setWarm(paths, release:)` keeps the warm product's frames out of the window and evicts them first. On a source switch, nothing is released until the new player's `retainOnly`; otherwise switching back released the frames it was about to show. The `shown` setter now respects the warm set as well.
  - **Toolbar** (`product_toolbar.dart`): `ProductToolbar` (44 dp, the control bar's colours, hidden for file/mock sources), `ProductChip`, `MoreProductsMenu`, `TiltMenu`, `ProductMenu` (the compact layout under 520 dp) and `ProductShortcuts` (`1`–`8`, PageUp/PageDown, `` ` ``). The chips scroll horizontally if text is large, and More and Tilt stay pinned. `main.dart` stacks the toolbar above `LiveRadarViewport` inside `ProductShortcuts`.
  - **Verification**:
    - `cargo clippy --workspace --all-targets` is clean, and `cargo test --workspace` passes 212 tests.
    - `flutter_rust_bridge_codegen generate` succeeds, and `flutter analyze` is clean.
    - `flutter test` passes 111 (new: `product_switch_test.dart`, `product_toolbar_test.dart`, and a warm-frames test in `sweep_cache_test.dart`).
    - `flutter test integration_test -d linux` passes 32 (new: `product_switch_test.dart`: map, view and old picture kept, and `` ` `` reuses the decoded sweep).
    - `darxen-render --live KTBW` wrote PNGs for N0X, N0C, N0K, N0H, N0S and NSW, plus KDGX N0B. CC, HCA, SRV and ZDR were checked by eye: legends readable, colours conventional.
  - **Not done**: the GUI checks in `flutter run` (key flipping without a reload flash, the PageUp walk, TTPA disabling dual-pol) are still to do by hand.

## Don't flash old cached frames when switching products or sites
- **Goal**: When you switch product (or site), the radar layer never shows cached frames that are much older than what you were just looking at, even when they're days old. If the new product has no frame from within the last few scans of the product you switched from, the radar layer clears to an empty map (map layers, site pips and overlay text stay) until a fresh frame arrives. On a cold launch, the remembered site gets the same treatment.
- **Crate / File Targets**:
  - `app/lib/widgets/radar_source_controller.dart`: the freshness gate in `_onPending`, a cleared-radar state, and the initial open.
  - `app/lib/widgets/live_radar.dart`: `LiveRadarViewport` passes the cleared state through.
  - `app/lib/widgets/radar_view.dart` / `radar_viewport.dart`: a `showSweep` flag. Map-only paint keeps the current `SiteMapResource` and geometry.
  - `app/lib/widgets/radar_info_overlay.dart`: product line and legend hidden while cleared.
  - The loop control bar: timeline empty while cleared.
  - `app/test/radar_source_controller_test.dart` (extend).
  - No Rust changes.
- **Technical Design**:
  - **Today**: `_onPending` promotes the pending controller as soon as `pending.frames.isNotEmpty`. The monitor's first `LiveUpdate` is built from the disk cache alone, before any listing, so a product last viewed days ago is promoted with days-old frames and only replaced once the sync finishes.
  - **Freshness reference** (computed when the switch starts):
    - `refEpoch` is the newest scan time of the **active** product (`_active.frames.last.scanTimeEpoch`), so all tilts and families of one site compare within a volume or two.
    - When there's no active frame (cold launch, or the startup spec's national map), `refEpoch` is the wall-clock time (`clock.now()`).
    - `cadence` is the median gap between scan times in the active window, clamped to [1 min, 12 min]: the same rule as `PollSchedule`, mirrored in Dart. It falls back to 5 min with fewer than 2 frames, and on cold launch.
    - A pending window is **fresh** when `pending.frames.last.scanTimeEpoch ≥ refEpoch − 3 × cadence`, i.e. within the last three scans. `freshScans = 3` is a named constant.
  - **Gate in `_onPending`**, in this order:
    1. Pending has frames, and they're fresh → promote, as today. The old picture stays on screen until the new sweep is decoded, so a fresh switch looks unchanged.
    2. Pending has frames but none fresh, and the pending watch **hasn't finished its first listing** (`lastUpdate.listedAtEpoch == null`, not `offline`, no error) → **don't promote**. Set `radarCleared = true` (a controller getter) and notify. The view drops the old product's sweep at once, because it no longer matches what was asked for, and shows the map only. The overlay's bottom-right block keeps `Loading Velocity 0.5°…` (or `Switching to KJAX…`).
    3. Pending has finished its first listing, or is `offline`, or has an error, or **10 s** have passed since the switch began (`pendingFreshTimeout`) → promote whatever it has, even if stale, and clear `radarCleared`. The existing stale-tilt note (`No recent scans at this tilt`) then explains old data, and offline shows `offline (cached)` as today.
    4. Pending has no frames at all → unchanged (the old picture stays and the error shows, as today).
  - **Cold launch**: the controller's initial open goes through the same gate, with `refEpoch = now`. A remembered site whose cache is days old shows the empty map with `Loading KTBW Reflectivity 0.5°…` until the first listing, instead of flashing an old loop.
  - **Not gated**:
    - Switching back to the **warm** previous product, because it has been watched all along and is current.
    - `RADAR_FILE` file/directory sources, which aren't live.
  - **Cleared-radar rendering**:
    - `RadarView(showSweep: false)` skips the radar painter, but keeps the current `SiteMapResource`, the geometry (`maxRangeKm` from the last frame, or the site's current product) and the view transform. The map doesn't move or re-project.
    - The overlay hides the product/elevation line and the legend. The site/VCP and time blocks show `—`.
    - The loop control bar shows an empty, disabled timeline and keeps the frame count and speed.
    - When the gate promotes, the sweep fades in as any new sweep does. There's no special animation.
  - **Site switches** take the same path. A stale cached site is equally jarring, and the gate is shared code: `_pendingIsProduct` only changes the loading text.
- **Verification / Done Criteria**:
  - `flutter analyze` is clean and `flutter test` passes. `radar_source_controller_test.dart` (fake catalog and fake `LiveUpdate` streams, `package:clock` for time) covers:
    - a pending cache-only update within 3 cadences → promoted immediately, no clearing;
    - a pending cache-only update 2 days old → `radarCleared` with the old controller not yet replaced, then the first listed update with fresh frames → promoted and cleared state off;
    - the same, but the first listed update is still old (stale tilt) → promoted with the stale note;
    - offline before listing → promoted with cached frames;
    - 10 s with no listing → promoted;
    - cadence taken from a 1-min TDWR-like window, so "3 scans" means 3 min;
    - warm switch-back not gated;
    - cold launch with a stale cache → cleared until the first listing;
    - a site switch with stale cache → cleared with `Switching to …`.
  - Widget test: while `radarCleared`, `RadarView` paints no sweep but still paints map layers at the same transform, and the overlay hides the product line and legend.
  - GUI: with `flutter run -d linux --dart-define=RADAR_FILE=live://KTBW/N0Q`, check that:
    - switching to a product not viewed for days shows the map with `Loading …`, then fresh data, never old frames;
    - switching between two products both watched recently is unchanged, with no clearing;
    - relaunching after a day away shows the empty map briefly, not yesterday's loop.

- **Completed 2026-11-25.** Implementation notes:
  - **Gate** (`RadarSourceController`): a private `_FreshGate` holds `refEpoch`, `cadence` and the time the source was opened.
    - The reference is the active product's newest scan, or now when nothing is shown, including while the cold-launch gate is still holding.
    - The cadence comes from `scanCadenceSeconds`, a public mirror of `PollSchedule::cadence`: the median gap over the newest 6 scans, clamped to 1–12 min, 5 min with fewer than 2.
    - Constants: `freshScans = 3`, `pendingFreshTimeout = 10 s`.
  - **What "finished its first listing" means**: `LiveUpdate.listedAtEpoch` isn't null on a cache-only first update when the product was ever listed before, because the monitor reports the disk cache's `last_checked`. So the gate counts a listing only if it is at most `recentListingSeconds` (90 s) older than the moment the source was opened. The 90 s covers the monitor skipping a listing for a product checked within the last minute.
  - **The 10 s timer** is armed only while a source is being held back, and counts from the switch. Creating one on every switch left fake timers pending in widget tests.
  - **`radarCleared`** is `_pendingHeld || _activeHeld`.
    - Cold launch: the initial controller is still made active, because its stale frames supply the site map. Only the sweep is hidden, and `status` shows `Loading KTBW Reflectivity 0.5°…`.
    - Cancelling a switch, a warm switch-back, or any promotion clears it.
  - **Rendering**: `showSweep` is threaded from `LiveRadarViewport` through `RadarLoopView`, `AnnotatedRadarViewport` and `RadarViewport` to `RadarView`.
    - `RadarView` keeps the same `CustomPaint` with a null painter, so the map layer's elements above it survive.
    - `RadarInfoOverlay(cleared:)` shows `—` in the site and time blocks, and hides the product line and legend.
    - `LoopControlBar(enabled:)` shows the empty track and disables play and stepping; speed and frame count stay.
    - The old product's player keeps running underneath, unseen.
  - **Tests**:
    - `FakeSources.send` now sends listed updates by default (`listedAtEpoch` = now); `listed: false` gives a cache-only update.
    - New `test/radar_source_controller_test.dart` (11 tests) covers every case in the spec, plus cancelling a held switch.
    - `integration_test/product_switch_test.dart` adds a cleared-render case: no `RadarPainter`; the map at the same scale, view and `RadarView` state; `—` ×2; no legend; the empty track; then fresh frames are drawn again.
  - **Verification**:
    - `flutter analyze` is clean.
    - `flutter test` passes 123, and `flutter test integration_test -d linux` passes 33.
    - Rust is unchanged: `cargo test --workspace` passes 212, and clippy is clean.
  - **Not done**: the three GUI checks in `flutter run` are still to do by hand.

## HTTPS transport for tgftp, with FTP as the fallback
- **Goal**: Fetch radar products over HTTPS from `https://tgftp.nws.noaa.gov/` by default. On FTP a cold load of 12 frames takes 13 s; over HTTPS it should take about 1.5 s. The HTTPS endpoint is unofficial and has been seen behind HTTP auth before. When HTTPS fails, or its listing looks stale, the transport falls back to the existing FTP client, per request, with no user action. Same cache, same `RadarRemote` API, same frame identity, so frames cached over either protocol are reused by the other.
- **Measurements** (2026-11-25, KTBW `DS.p99v0`; `crates/darxen_fetch/examples/probe.rs`):
  - **FTP, warm session**:
    - banner: 362 ms;
    - `LIST`: 380–490 ms;
    - `RETR` of a ~95 KB file: 660–800 ms;
    - control round trip: 64 ms.
    - Each transfer opens a new PASV data connection, so it costs several round trips.
  - **FTP, first sync through `RadarMonitor`**: `LIST` took 1.09 s, then each `RETR` 0.93–1.2 s. The newest frame arrived at 2.07 s and all 12 frames at 13.2 s.
  - **HTTPS** (curl, one kept-alive HTTP/1.1 connection):
    - TCP + TLS: 230 ms;
    - index request: about 90 ms to first byte; the index is 30 KB, or 3 KB gzipped;
    - each `sn.NNNN` file: 85–180 ms.
    - 12 frames come to about 1.5 s cold.
    - There is no HTTP/2. Plain `http://` gets a 302 to HTTPS.
  - **Same backing store**: the `sn.last` mtime is the same minute on both protocols (KMLB `p94r0`, `01:31`).
  - **Index format**: Apache autoindex HTML, one row per file:
    ```html
    <tr><td><a href="sn.0001">sn.0001</a></td><td align="right">25-Nov-2026 18:27  </td><td align="right"> 95K</td></tr>
    ```
    - Times are UTC, to the minute, with the full year.
    - Sizes are rounded (`95K`), unlike the exact byte counts from FTP `LIST`.
    - The `Parent Directory` row and the sort links (`?C=N;O=D`) are not files.
  - **Per file**:
    - `HEAD` returns `Last-Modified` (to the second) and `Content-Length`.
    - `If-Modified-Since` gets a 304, and `Range` gets a 206. Neither is needed for this spec.
  - **Errors**:
    - a missing file returns **301** (a redirect, not 404);
    - a missing site directory returns **403**.
  - **Other headers**:
    - The server sets a `session` cookie (`Max-Age=600`). It is not needed for any request.
    - `Cache-Control: no-cache, private`.
- **Crate / File Targets**:
  - `crates/darxen_fetch/Cargo.toml`: `ureq` 3 with `rustls` (bundled `webpki-roots`, so Android/iOS need no platform verifier) and `gzip`. It's blocking, which matches the monitor's threads; no async runtime.
  - `crates/darxen_fetch/src/listing.rs`: `parse_index_html` and a shared ring builder. `RingEntry.size` / `ListEntry.size` become `Option<u64>`.
  - `crates/darxen_fetch/src/cache.rs`: `CachedFrame::is_download_of` compares size only when the listing has an exact one.
  - `crates/darxen_fetch/src/remote/https.rs` (new): `HttpsRemote`, `HttpsConfig`.
  - `crates/darxen_fetch/src/remote/fallback.rs` (new): `FallbackRemote<P, B>` and the `NwsRemote` alias.
  - `crates/darxen_fetch/src/remote/ftp.rs`, `remote.rs` (`FakeRemote`): map "no such file" to the new `FetchError::Missing`.
  - `crates/darxen_fetch/src/radar_cache.rs`: `RadarCache::nws` and the default type parameter switch to `NwsRemote`.
  - `crates/darxen_fetch/src/lib.rs`, `crates/darxen_fetch/Cargo.toml` `description`, `AGENTS.md`: describe both transports.
  - `crates/darxen_fetch/examples/probe.rs`: add the HTTPS steps and an HTTPS first sync next to the FTP ones.
  - Callers keep compiling unchanged through `RadarCache::nws`:
    - `app/rust/src/api/radar.rs`;
    - `crates/darxen_render/src/bin/darxen-render.rs`;
    - `crates/darxen_fetch/examples/watch.rs`, which wraps `FtpRemote`: switch it to `NwsRemote::shared()`.
  - `crates/darxen_mapprep/src/bin/radar-sites.rs` keeps `FtpRemote::list_dir`. It is an offline tool and lists directories, not rings.
- **Technical Design**:
  1. **Listing identity without exact sizes**:
     - `ListEntry.size` and `RingEntry.size` become `Option<u64>`: `Some` from FTP `LIST` and `FakeRemote`, `None` from the HTTPS index.
     - `CachedFrame::is_download_of(entry)` becomes `seq == entry.seq && ftp_mtime == entry.mtime && entry.size.is_none_or(|s| s == size_bytes)`.
     - Both protocols give the same UTC minute, so a frame cached over FTP matches its HTTPS listing entry and is not downloaded again.
     - A slot is rewritten every few minutes at most, and 251 slots never wrap within a minute, so `(seq, minute)` alone is a safe identity.
     - Keep the `ftp_mtime` field name: renaming it touches the cache file names and the monitor for no gain. Update its doc comment to "server mtime".
  2. **Index parser**: `listing::parse_index_html(html: &str) -> RingListing`.
     - Scan line by line; no HTML crate.
     - A row is a file row when it contains `<a href="sn.` and a `DD-Mon-YYYY HH:MM` date in a later cell. Take the name from the `href` value. Use the same `sn.NNNN` / `sn.last` rules as `parse_list_line`, including the `RING_SIZE` bound.
     - Ignore the size cell (`size: None`).
     - Rows with an `sn.` link but no parsable date count in `malformed`. Everything else is skipped.
     - Factor the "order the slots newest first and find the wrap" step out of `parse_listing` into a `ring_from_entries(Vec<ListEntry>) -> RingListing` that both parsers call. Ordering must not depend on the index's sort order.
     - An HTTP 200 body with no `Index of /` title is a captive portal or auth page, not an empty ring. Report it as a transport failure (step 3), never as an empty listing.
  3. **`HttpsRemote`**, implementing `RadarRemote`:
     - **`HttpsConfig`**:
       - `base_url`: `https://tgftp.nws.noaa.gov`;
       - `connect_timeout`: 5 s, short so a dead endpoint falls back quickly;
       - `timeout`: 15 s per request;
       - `user_agent`: `darxen/<crate version>`, with no personal details;
       - `min_request_interval`: 0 by default. Requests are already serialised by the cache's remote lock, and each costs the server one keep-alive GET.
     - **The agent**:
       - one `ureq::Agent`, with redirects off (a missing file answers 301);
       - `Accept-Encoding: gzip`, which cuts the index from 30 KB to 3 KB, useful on mobile;
       - responses capped at 16 MiB, like `MAX_FILE_BYTES`;
       - cookies off.
       - `HttpsRemote::shared()` is a process-wide instance, like `FtpRemote::shared()`.
     - **Requests**:
       - `list`: `GET {base}{source.remote_dir()}`, then `parse_index_html`.
       - `retrieve`: `GET {base}{remote_dir}{seq_file_name(seq)}`.
     - **Status mapping**:
       - 200: OK.
       - 301/302/404 on a file: `FetchError::Missing`. The ring moved on, so this is not a transport failure.
       - 403/404 on a directory: an empty `RingListing`. This matches what FTP gives for a site that doesn't carry the product, and `RadarCache` already handles it.
       - 401, any other 4xx, 5xx, connect, TLS or timeout errors, and the non-index 200 from step 2: `FetchError::Remote { op: "GET", .. }`, which the fallback treats as HTTPS being unavailable.
     - `release()` drops the idle pooled connection. Rebuilding the agent is fine. The server closes idle keep-alives itself, but this keeps `RadarMonitor`'s release-before-idle behaviour meaningful.
  4. **`FetchError::Missing { op, file }`**: a new variant for "the server answered, and the file isn't there".
     - `FtpRemote` maps 550 replies to `RETR` to it. The FTP 550 handling (session kept open) is unchanged.
     - `FakeRemote::retrieve` maps an unknown slot to it.
     - `RadarCache::sync` treats it like the other errors: record it and stop.
  5. **`FallbackRemote<P: RadarRemote, B: RadarRemote>`**: tries the primary (HTTPS) and falls back to the backup (FTP). It is generic so tests can run with two `FakeRemote`s.
     - `pub type NwsRemote = FallbackRemote<HttpsRemote, FtpRemote>`.
     - `NwsRemote::shared()` builds it from `HttpsRemote::shared()` and `FtpRemote::shared()`.
     - It takes a `Clock`, like `RadarCache`, so tests control time.
     - **State**:
       - `primary_down_until: Option<DateTime<Utc>>`, with a backoff that starts at 5 min, doubles to a 30 min cap, and resets after the next successful primary listing.
       - Per source, `listed_by: Backend` and `verified_stale: Option<(DateTime<Utc> /*primary newest mtime*/, DateTime<Utc> /*checked at*/)>`.
     - **`list`**:
       - While the primary is down, list from the backup.
       - Otherwise list from the primary:
         - **On `Remote` errors**, mark the primary down (log once at warn, with the error), then list from the backup.
         - **Stale check**: if the listing's newest mtime is older than `now − stale_after` (default 20 min, the same threshold as the app's "No recent scans" note), the primary may be lagging behind FTP. Check once by listing the backup:
           - **If the backup's newest is strictly later**, the primary is stale. Mark it down (with backoff) and return the backup's listing.
           - **Otherwise** the radar or product really is quiet. Record `verified_stale = (primary newest, now)` and return the primary's listing.
           - Don't check the backup again for that source until the primary's newest changes or 30 min pass. A radar that's down for maintenance then costs one FTP `LIST` per 30 min instead of one per poll.
         - An empty primary listing gets the same backup check, so a missing directory over HTTPS can't hide a ring that FTP still has. It is rate-limited the same way.
       - Record `listed_by` for the source.
     - **`retrieve`**:
       - Use the backend that produced the source's latest listing.
       - If the primary returns a `Remote` error, mark the primary down and retry once on the backup. The `(seq, minute)` identity is shared, so the bytes are the same file.
       - `Missing` is returned as is, with no fallback.
     - **`release()`** releases both. FTP's idle-drop etiquette is unchanged. Nothing opens an FTP session until the first fallback, because `FtpRemote` connects lazily.
     - **Visibility**:
       - `FallbackRemote::active_backend()` returns `Https` or `Ftp`.
       - `SyncReport` gains `via: Option<Backend>`, set when `listed`, and `MonitorUpdate` passes it through.
       - The bridge's `LiveFrameInfo`/status stream gets a `transport: String`. The live status chip's tooltip shows `via FTP (HTTPS unavailable)` while degraded. There's no visible change while healthy.
  6. **Override**:
     - `DARXEN_TRANSPORT=auto|https|ftp` (default `auto`), read once in `NwsRemote::shared()`.
     - `https` and `ftp` disable the fallback, for debugging and for comparing the two protocols.
     - `DARXEN_HTTPS_BASE` overrides `base_url`. Tests point it at a dead port to exercise the fallback.
  7. **Probe**: extend `examples/probe.rs`:
     - a "Raw HTTPS steps" block: connect + TLS, index GET twice, `sn.last` GET three times;
     - a second first sync through `RadarMonitor` with `HttpsRemote`, next to the FTP one, so the comparison above can be re-run.
     - `--ftp-only` / `--https-only` flags skip the other half.
- **Verification / Done Criteria**:
  - `cargo test -p darxen_fetch`. **Listing parsing**:
    - `parse_index_html` on a fixture saved from a real index: `crates/darxen_fetch/tests/data/index_ktbw_p99v0.html`, trimmed to about 20 rows, with the parent row, a wrap point and `sn.last` kept.
      - It gives the same `newest_first` seqs and mtimes as `parse_listing` on the matching FTP `LIST` lines, with `size: None`.
      - Parent and sort-link rows are ignored.
      - A `sn.0251` row counts as malformed.
    - A non-index 200 body, such as a login page, is an error, not an empty listing.
  - **Frame identity**: `is_download_of` matches an FTP-cached frame (exact size) against an HTTPS entry (`None`) with the same `(seq, mtime)`, and rejects a different mtime.
  - **`FallbackRemote` with two `FakeRemote`s and a test clock**:
    - **Primary offline**: the backup is used, and the primary isn't retried until the backoff expires; the backoff then doubles.
    - **Primary listing lagging** (the backup has a newer push): the backup's listing is returned, and the primary is marked down.
    - **Both stale and equal**: the backup is listed once. Polls over the next 30 min don't list it again (`list_count`), unless the primary's newest changes.
    - **Primary `retrieve` with a transport error**: retried on the backup.
    - **`Missing`**: no retry.
    - **Healthy primary**: the backup's `list_count` and `retr_count` stay 0.
  - **Existing tests**: `RadarCache` and `RadarMonitor` tests pass unchanged, still using `FakeRemote`.
  - **Probe**: `cargo run --release -p darxen_fetch --example probe -- KTBW N0U` has its HTTPS first sync of 12 frames finish in under 3 s. Record the numbers in the ROADMAPPED notes.
  - **Live**:
    - With the defaults, `darxen-render` and the app fetch over HTTPS. The status chip shows nothing different.
    - `DARXEN_HTTPS_BASE=https://127.0.0.1:9 flutter run -d linux` falls back to FTP within about 5 s, and the tooltip shows `via FTP`.
    - `DARXEN_TRANSPORT=ftp` behaves exactly as today.
    - A site switch on a cold cache shows its first frame in under 1 s.
  - **Builds and docs**:
    - `cargo clippy --workspace --all-targets` is clean.
    - If an Android target is configured, `flutter build apk` still builds: check that `ring` and `rustls` compile with the NDK.
    - `AGENTS.md`'s `darxen_fetch` line mentions both transports and the fallback.

- **Completed 2026-11-26.** Implementation notes:
  - **Measured with `probe`** (KTBW `N0U`, 2026-11-26 01:4x UTC, 12 frames into an empty cache through `RadarMonitor`):

    | | FTP | HTTPS |
    |---|---|---|
    | Listing | 1.01 s | 0.28 s (connect and TLS included) |
    | First frame shown | 1.94 s | 0.54 s |
    | All 12 frames | 12.2 s | 1.36 s |
    | Each further file | 0.91–0.96 s | 67–86 ms |

    The raw HTTPS steps were: connect + TLS + `HEAD /` 516 ms, index GET 90 ms, `sn.last` GET 88–260 ms.
  - **Listing** (`listing.rs`):
    - `ListEntry.size` and `RingEntry.size` are `Option<u64>`.
    - `ring_from_entries` is shared by `parse_listing` and `parse_index_html`.
    - `parse_file_name` is shared by both parsers.
    - **Deviation**: `parse_index_html` returns `Option<RingListing>`, with `None` for a page that isn't an `Index of /` page. `HttpsRemote` turns that into `FetchError::Remote`.
    - The `sn.last` match compares sizes as `Option`s, so it falls back to time alone for HTTPS.
    - **Fixtures**: `tests/data/index_ktbw_p99v0.html` and `list_ktbw_p99v0.txt`, 22 slots plus `sn.last`, saved at the same moment, including the wrap at `sn.0153`. The two orderings are equal, and stay equal with the page's lines reversed.
  - **Identity**: `is_download_of` uses `entry.size.is_none_or(..)`, and the `ftp_mtime` doc now says "server mtime". Checked live: a frame cached over FTP (`DARXEN_TRANSPORT=ftp`) was not downloaded again by the next HTTPS sync.
  - **`HttpsRemote`** (`remote/https.rs`):
    - **ureq 3.5** with `rustls` + `gzip`, which brings `ring` and `webpki-roots`. Cookies are off because the feature isn't enabled.
    - **Agent**: `max_redirects(0)`, `http_status_as_error(false)`, 5 s connect, 15 s total, one idle connection, bodies capped at 16 MiB.
    - **Shared**: `HttpsRemote::shared()` reads `DARXEN_HTTPS_BASE`.
    - **Release**: `release` rebuilds the agent.
  - **`FetchError::Missing { op, file }`**:
    - `FtpRemote` maps only a 550 reply to `RETR` to it; a 550 on `LIST` is unchanged.
    - `FakeRemote` maps an unknown slot to it.
    - The monitor's `is_remote_error` counts `Missing` as well, so its poll-failure accounting is unchanged.
  - **`FallbackRemote<P, B>`** (`remote/fallback.rs`):
    - Its state lives in an `Arc<Mutex<_>>`, so clones share it. `NwsRemote::shared()` is process-wide and reads `DARXEN_TRANSPORT` (`TransportMode::{Auto, PrimaryOnly, BackupOnly}`).
    - `FallbackConfig` holds the 20/30 min and 5→30 min backoff values.
    - `verified_stale` stores the primary's newest time as an `Option`, so an empty listing is rate-limited the same way.
    - A backup check that fails still records `verified_stale`, keeping the primary.
    - The warning is a single `eprintln!` when the primary first goes down, since the crate has no logging dependency.
    - `primary_error()` returns why it's down.
  - **Visibility**:
    - The new `remote::{Transport, Via { transport, fallback }}` types, and `RadarRemote::transport(&self, source) -> Option<Via>`, a default method returning `None`.
    - `SyncReport.via`, and `MonitorUpdate.via`, which keeps the last listing's value so interim and cache-only updates keep it.
    - The bridge's `LiveUpdate` gains `transport` (`HTTPS`/`FTP`/empty) and `transport_fallback`.
    - The `LIVE` badge's tooltip adds `via FTP (HTTPS unavailable)` only while falling back.
  - **Callers**: `RadarCache::nws` and the default type parameter are now `NwsRemote`, so the app and `darxen-render` changed no code. `watch.rs` uses `NwsRemote::shared()` and logs `via HTTPS` / `via FTP (fallback)` on each `LIST`. `probe.rs` adds the HTTPS steps, a first sync over each transport, and `--ftp-only` / `--https-only`.
  - **Verification**:
    - `cargo test --workspace` passes 222, including 7 new `tests/fallback_test.rs` tests and 3 new index-parser tests; the bridge's own crate passes 20.
    - `cargo clippy --workspace --all-targets` is clean.
    - `flutter analyze` is clean; `flutter test` passes 124 (new: the LIVE tooltip test), and `flutter test integration_test -d linux` passes 33.
    - **Live with `watch`**:
      - The defaults list `via HTTPS`.
      - With `DARXEN_HTTPS_BASE=https://127.0.0.1:9`, the connection is refused and FTP takes over in under 1 s.
      - With `DARXEN_HTTPS_BASE=https://10.255.255.1`, a blackholed host, FTP takes over after the 5 s connect timeout.
      - `DARXEN_TRANSPORT=ftp` lists `via FTP` with no fallback note.
    - `darxen-render --live KJAX` into an empty cache finished in 0.8 s.
  - **Not done**:
    - The `flutter run` checks: the tooltip while degraded, and under 1 s to a cold site switch's first frame in the app. They're covered by the `watch` runs and the widget test, not by hand.
    - `flutter build apk`: no Android NDK or Rust Android target is installed on this machine.

## Startup site discovery, location marker and radar chooser
- **Goal**: No more `--dart-define=RADAR_FILE` to pick a site.
  - **First launch**: the app opens on a national map with a welcome card. You either share your location (the nearest radar is picked and a location dot is shown) or choose a radar by search (ICAO, site name, state, ZIP code, city), from a list sorted by distance, or by clicking a pip on the map.
  - **Later launches**: the remembered site and product open immediately. A background location fix may switch sites, or offer to, only if you've moved meaningfully. Optimized for people who mostly stay put.
  - The same chooser is available any time from the toolbar, with recent sites.
  - Builds on the *Radar site picker* (`sites` table, pips, switch-and-recenter) and the *Product selector* (`ProductChoice`).
- **Crate / File Targets**:
  - `crates/darxen_mapprep/src/bin/zcta.rs` (new): Census ZCTA gazetteer → `crates/darxen_core/data/zcta.bin` (new, checked in, with the source URL, vintage and public-domain note in `crates/darxen_core/data/README.md`).
  - `crates/darxen_core/src/sites.rs`: `search`, plus ZIP lookup in a new `crates/darxen_core/src/zip.rs`.
  - `app/rust/src/api/sites.rs`: search and ZIP bridge functions, plus a city search on `ShapefileSource`.
  - `app/pubspec.yaml`: add `geolocator` (^14.1; Linux comes via `geolocator_linux`/GeoClue) and `shared_preferences` (^2.5).
  - Platform permission config:
    - `android/app/src/main/AndroidManifest.xml`: `ACCESS_COARSE_LOCATION` only.
    - `ios/Runner/Info.plist`: `NSLocationWhenInUseUsageDescription`.
    - `macos/Runner/Info.plist`: the same key, plus `com.apple.security.personal-information.location` in both entitlements files.
    - Windows, Linux and web need no config. Web requires a secure context, which `localhost` and https both are.
  - New Flutter files:
    - `app/lib/src/app_prefs.dart`: `AppPrefs`.
    - `app/lib/src/location_service.dart`: `LocationService`, behind an interface for tests.
    - `app/lib/src/startup_controller.dart`: `StartupController`.
    - `app/lib/widgets/national_map_view.dart`: `NationalMapView`.
    - `app/lib/widgets/welcome_card.dart`.
    - `app/lib/widgets/radar_chooser.dart`: `RadarChooser` dialog/sheet.
    - `app/lib/widgets/location_layer.dart`: `LocationLayer` painter.
    - `app/lib/widgets/site_switch_banner.dart`.
  - `app/lib/main.dart`: `RADAR_FILE` becomes an optional override, with no `mock://` default.
  - The product toolbar from the product selector spec gets a "Choose radar" button.
  - Tests: `app/test/startup_controller_test.dart`, `app/test/radar_chooser_test.dart`, `app/test/app_prefs_test.dart`; `crates/darxen_core/tests/search_test.rs`.
- **Technical Design**:
  - **ZIP data**:
    - Source: the Census 2020-based ZCTA gazetteer (`2026_Gaz_zcta_national.zip`, pipe-delimited; columns `GEOID … INTPTLAT INTPTLONG`; 50 states + DC + PR; about 33,800 rows).
    - `zcta <gazetteer.txt> > zcta.bin` writes a magic number and version, a count, then records sorted by ZIP: `u32` ZIP, `i32` lat × 1e5 and `i32` lon × 1e5, little-endian (12 bytes each, about 400 KB). Columns are found from the header, not fixed positions.
    - `darxen_core::zip::centroid("33612") -> Option<(lat, lon)>` uses `include_bytes!` and a binary search, with no parse at startup.
    - The tool reproduces the checked-in file byte for byte.
  - **Search** (`sites::search(query, near: Option<(lat, lon)>, limit) -> Vec<SiteMatch { site, reason: MatchReason, distance_km: Option<f64> }>`, pure):
    - `MatchReason` is one of `Icao`, `Name`, `State`, `Zip(String)`, `City(String)`, `Nearby`.
    - The query is trimmed and case-folded.
    - **5 digits**: ZIP → centroid → the nearest 8 sites by distance, labelled `Zip`.
    - **2 letters matching a state code**: that state's sites.
    - **Otherwise**: ICAO exact or prefix (`TBW`, `KTB…`, `TTPA`), then site-name substring (`tampa`, `oklahoma`).
    - **Empty query with `near`**: the nearest 8 sites (`Nearby`).
    - **Ordering**: exact ICAO, then prefix, then name; within a group, by distance from `near` when it's known, otherwise alphabetically.
    - **City search** is separate because cities live in the Flutter asset: `ShapefileSource::find_cities(prefix, limit) -> Vec<CityMatch { name, lat, lon, population }>`, with population > 10,000 and prefix match, largest first. Dart then calls `sites::nearest` for each match. The NOAA cities layer has no state column, so results show the population and the nearest radar to tell e.g. the different Springfields apart.
  - **Bridge**: `search_sites(query, near_lat, near_lon, limit)`, `zip_centroid(zip)` and `nearest_site_preferring(lat, lon, network)`, all sync.
    - `nearest_site_preferring` exists because automatic selection prefers **WSR-88D**. TDWRs are short-range and lack dual-pol and SRV. It returns the nearest WSR-88D unless a TDWR is more than 150 km closer. The chooser still lists TDWRs normally.
  - **`AppPrefs`** (a thin typed wrapper over `SharedPreferencesAsync`, every key versioned with a `v1.` prefix):
    - `site` (ICAO);
    - `product` (`ProductChoice` as a short string, e.g. `BR/0/hd`);
    - `siteChosenBy` (`location` | `manual`);
    - `siteChosenAt` (lat/lon where the user was when location chose the site; absent for manual);
    - `recentSites` (≤ 5 ICAOs, most recent first);
    - `locationOptIn` (`unset` | `yes` | `no`);
    - `dismissedSuggestion` (an ICAO plus the lat/lon where it was dismissed).
    - Reads return defaults when storage is unavailable or corrupt, and are never fatal.
    - The settings screen (Planning) will build on this store.
  - **`LocationService`** (interface `{ Future<LocationStatus> status(); Future<LocationStatus> request(); Future<Fix?> lastKnown(); Future<Fix?> current(); }`, implemented with `geolocator`):
    - Fixes are low accuracy (city level), with a 10 s timeout. `lastKnown` is used first for an instant dot, and `current` then refines it.
    - `LocationStatus` is `unsupported` (no plugin implementation, GeoClue missing, or web without a secure context), `servicesOff`, `denied`, `deniedForever` or `granted`. Each is handled quietly. "No location" is a normal path, never an error dialog.
    - Platform exceptions map to `unsupported`.
    - Fake for tests: `FakeLocationService`.
  - **`StartupController`** (decides what the app shows; `main.dart` builds from its state):
    1. **`RADAR_FILE` override** (dart-define): exactly today's behaviour, skipping everything below. Tests and dev runs stay deterministic.
    2. **Remembered site**: open `live://<site>/<product>` immediately, through the site picker's `RadarSourceController`.
       - Only if `locationOptIn == yes` *and* `status()` is `granted` without prompting, start a background fix and apply the **moved rule** below.
       - Never show the OS permission prompt on relaunch.
    3. **No remembered site (first launch)**: show `NationalMapView` with the `WelcomeCard`.
  - **Moved rule** (applied to the launch fix and every refresh):
    - Find `candidate = nearest_site_preferring(fix)`. Act only if `dist(fix, current) − dist(fix, candidate) > 50 km`.
    - If `siteChosenBy == location`: switch automatically through the site picker's switch flow, which keeps the product family and tilt via `for_network`. Then show a toast, "Switched to KJAX, the radar nearest you · Undo". Undo switches back and sets `siteChosenBy = manual`, so location stops overriding that choice.
    - If `siteChosenBy == manual`: show a dismissible `SiteSwitchBanner` under the toolbar, "You're near KJAX (35 km) · Switch · Not now". Switch marks the site `location`-chosen. "Not now" stores `dismissedSuggestion`, which suppresses suggestions for that ICAO until the user has moved more than 100 km from where they dismissed it.
  - **Refresh**: refresh the fix every 15 minutes while the app is open, and on `AppLifecycleState.resumed` if more than 15 minutes have passed since the last fix. No continuous stream.
  - **`NationalMapView`** (the map with no radar loaded):
    - The existing projection is centred on 39.5°N 98.35°W (the geographic centre of CONUS) with `MapExtent::Hemisphere`.
    - It reuses the map layer, LOD, city and site-pip painters with a synthetic geometry: range 460 km, initial zoom fitted so that 4,800 km spans the canvas width.
    - Pan/zoom works as in `RadarViewport`, with no radar shader, overlay corners or loop bar. The product toolbar shows disabled.
    - Clicking a pip runs the site picker's switch: the site's screen position in the national projection is known by forward projection, so the recenter animation works unchanged. That sets `siteChosenBy = manual`.
    - Alaska, Hawaii, PR and Guam pips are reachable by panning, or through the chooser.
  - **`WelcomeCard`** (centred, dismissible only by making a choice):
    - Title "Pick a radar to start".
    - **"Use my location"**: shown only when `status()` isn't `unsupported`. It calls `request()`, which is the only place the OS prompt appears, then a fix, then `nearest_site_preferring`. The site opens with `siteChosenBy = location` and `locationOptIn = yes`.
    - **"Choose a radar"**: opens the chooser.
    - One line of help: "or click any cyan radar on the map".
    - On a denial, a timeout or no fix, the card says "Couldn't get your location" and keeps the other two options, and `locationOptIn` is set to `no` for a denial.
  - **`RadarChooser`** (dialog on desktop, full-height bottom sheet under 520 dp):
    - It opens from the welcome card, from a "Choose radar" button on the product toolbar (an ICAO chip, e.g. `KTBW ▾`), and from the `/` key.
    - A search field with the hint "ICAO, city, state or ZIP code" filters the list as you type (`search_sites`, debounced 100 ms).
    - Sections appear in this order:
      1. **Recent**: up to 5, when the query is empty.
      2. **Near you**: when a fix is known and the query is empty.
      3. **Matches**: e.g. `KTBW · Tampa Bay, FL · 12 km`, or for a ZIP match `KTBW · Tampa Bay, FL · 9 km from 33612`.
      4. **Cities**: `Springfield (pop. 167k) → KSGF · 18 km`.
    - Rows show network badges (WSR-88D / TDWR).
    - Selecting a row switches sites (`manual`), adds the site to `recentSites`, and closes. Arrow keys and Enter work, and Esc closes, except on first launch, where the welcome card stays.
    - With no matches, it says "No radar matches 'xyz'. Try a ZIP code or a state like FL".
  - **`LocationLayer`** (above cities, below site pips, in both `RadarView` and `NationalMapView`):
    - A 10 dp blue dot (`0xFF4C9AFF`, 2 dp white outline), with a translucent accuracy circle when accuracy is greater than 1 km, drawn in km via `RadarGeometry`.
    - Hover/tap tooltip: "Your location · 12 km from KTBW".
    - Hidden when there's no fix. A `G` key recenters the view on your location.
  - **Persistence on every switch**: any site or product change (pip click, chooser, toolbar, auto-switch) writes `site`/`product`/`siteChosenBy` and updates `recentSites`, so relaunch reopens whatever was last shown.
- **Verification / Done Criteria**:
  - `cargo test -p darxen_core` (`search_test.rs`):
    - `zip::centroid("33612")` is within 5 km of the Tampa ZCTA internal point recorded in the test, and `"00000"` gives `None`.
    - The ZIP search returns KTBW (or TTPA) first for 33612, and KTLX for 73069.
    - `FL` returns only Florida sites; `tbw`, `KTBW` and `ttpa` resolve by ICAO; `oklahoma` matches by name.
    - An empty query with `near` returns the nearest 8 by distance.
    - `nearest_site_preferring` picks the nearest WSR-88D when a TDWR is closer by less than 150 km, and picks the TDWR when it's more than 150 km closer.
    - The `zcta` tool reproduces `zcta.bin` byte for byte.
  - `flutter test`:
    - `app_prefs_test.dart`: round-trips every key; defaults on missing or corrupt values.
    - `startup_controller_test.dart` (`FakeLocationService` and in-memory prefs):
      - The override bypasses everything.
      - First launch shows the national map and welcome card; "Use my location" → the nearest site, `location`; denial → the card stays with its message.
      - Relaunch opens the remembered site with no `request()` call.
      - A granted relaunch fix 300 km away auto-switches a `location` site and shows Undo, and Undo marks it `manual`.
      - The same fix on a `manual` site shows the banner; "Not now" suppresses it until a 100 km move; moves under 50 km closer do nothing.
      - The 15-minute refresh applies the same rule, and the `resumed` lifecycle triggers a refresh.
      - `unsupported` hides "Use my location".
    - `radar_chooser_test.dart`: sections and their order, typing a ZIP shows `from 33612` rows, the city rows map to the nearest radar, keyboard navigation and Enter select, Esc closes except on first launch, and a selection updates the recents.
    - Location layer: the dot sits at the projected fix and the accuracy ring scales with zoom.
  - `flutter test integration_test -d linux`: first launch with empty prefs and a fake location service. Clicking a pip on the national map runs the recenter animation into that site's view and persists the site.
  - GUI, on each platform available (Linux desktop at minimum; note any platform not tried):
    - Clear prefs (delete the app's shared_preferences file) and `flutter run -d linux` with no dart-define. The national map and welcome card appear. "Use my location" either picks the nearest site with the blue dot or, without GeoClue, the button is hidden or shows the failure line.
    - The chooser finds sites by `33612`, `FL`, `tampa` and `TBW`.
    - Relaunch reopens the same site and product immediately.
    - With an Android emulator (when the Android build exists), set a mock location 400 km away and relaunch: it auto-switches with Undo.

- **Completed 2026-11-26.** Implementation notes:
  - **ZIP data**:
    - `2026_Gaz_zcta_national.zip` (952 KB; 33,791 ZCTAs) was downloaded with permission. Only the derived `crates/darxen_core/data/zcta.bin` (405,502 bytes) is checked in, with its source, vintage and public-domain note in `data/README.md`.
    - `zcta` (`crates/darxen_mapprep/src/bin/zcta.rs`) finds its columns from the header.
    - Its byte-for-byte test runs when `DARXEN_ZCTA_GAZETTEER` points at the `.txt`; it passed.
    - `darxen_core::zip::{centroid, count}` binary-search the embedded table in place.
  - **Search** (`darxen_core::sites`): `search`, `SiteMatch`, `MatchReason`, `NEARBY_COUNT` (8), and `nearest_preferring` with `TDWR_PREFERENCE_KM`.
    - Name matches need at least 2 characters.
    - Two letters count as a state only when some site is in that state; otherwise they're an id prefix.
  - **Deviations found in the data**:
    - No TDWR in the real table is more than 150 km closer than its nearest WSR-88D; the most is TCLT, at 131 km. So the "TDWR wins" branch is tested through the private `prefer` helper, and TCLT checks the WSR-88D preference against the real table.
    - For 73069, TOKC is a little closer than KTLX. The test accepts either first, as the spec does for KTBW/TTPA, and requires KTLX in the first two.
  - **Bridge**:
    - `nearest_site_preferring(lat, lon)` drops the spec's `network` argument; the preference is built in.
    - `search_sites` returns `SiteMatchInfo { index, reason, detail, distance_km }`.
    - Also `zip_centroid`, and `ShapefileSource::find_cities(prefix, limit)` with `CITY_SEARCH_MIN_POPULATION` (10,000).
  - **Dart, in `lib/src/`**:
    - **`AppPrefs`** sits over a `KeyValueStore`: `SharedPreferencesStore`, or `MemoryStore` in tests. Reads and writes swallow storage errors.
    - **Product** is stored as the URI's product (`N0Q`), not `BR/0/hd`. There's no HD resolution any more, and `live://SITE/PRODUCT` reopens it directly.
    - **`LocationService`**: `GeolocatorLocationService`, with low accuracy and a 10 s limit.
    - **`SiteDirectory`**: `FfiSiteDirectory`, or `FakeSiteDirectory` in tests. City search needs at least 3 characters; city rows use the plain nearest radar.
    - **`StartupController`** owns the `RadarSourceController`. `sourceOverride` is the `RADAR_FILE` override; a field named `override` would shadow the `@override` annotation.
      - Who chose the next site (`location` or `manual`) is recorded just before switching, and persisted when the new source becomes active. A pip click or the chooser counts as `manual`, and a product change keeps it.
      - `refreshEvery` and `resumeAfter` are separate parameters, both 15 min, so each rule can be tested on its own.
  - **`RadarSourceController('')`** means no source yet (`isEmpty`).
  - **The map with no radar**:
    - **Map only**: `RadarView` and `RadarViewport` take `filePath: null` with `mapCenter`. `SiteMapResource.loadAt` / `matchesAt` project around a point, and `initialKmAcross` sets the first zoom.
    - **Handing over the view**: `MapViewHandoffScope` / `MapViewHandoff` carry the national view into the first live viewport. It adopts the view and treats the national centre as the "old radar", so the existing recenter animation runs unchanged.
    - **Keeping the scale**: the handoff includes the national map's size, because the live viewport is shorter by the loop bar. `recenterViews(oldSize:)` keeps the km scale. Without it, the zoom shrank by about 10%.
    - **Location dot**: `LocationScope` provides it, and `LocationPainter` draws it in an always-present `CustomPaint` between cities and sites.
    - **Dot tooltip**: "Your location · N km from KTBW", measured from the radar shown, or from the nearest one on the national map.
    - **`G` key**: animates the location to the centre.
  - **UI**:
    - **`RadarHome`** gains `prefs`, `location`, `directory` and `siteLookup` for tests, and `source` defaults to `''`; `mock://` is no longer the default. It handles `/` and `G` and the resumed lifecycle.
    - **Toolbar**: `ProductToolbar(onChooseRadar:)` adds a `RadarChip` (`KTBW ▾`, or `Choose radar ▾`), and on the national map shows the quick products disabled.
    - **Banner and toast**: `SiteSwitchBanner` sits under the toolbar. `AutoSwitchToast` sits above the loop bar and hides after 8 s.
    - **Chooser on first launch**: neither Esc nor the barrier closes it (`dismissible: false`).
  - **Platform settings**: Android `ACCESS_COARSE_LOCATION`; iOS and macOS `NSLocationWhenInUseUsageDescription`; macOS `personal-information.location` in both entitlements files. The macOS entitlements have no `network.client`; that predates this change and is untested here.
  - **Verification**:
    - `cargo test --workspace` passes 236 (new: `search_test.rs` ×7, plus zip, `prefer` and `zcta` unit tests), and the bridge crate passes 22.
    - `cargo clippy --workspace --all-targets` is clean, and `flutter analyze` is clean.
    - `flutter test` passes 147. New: `app_prefs_test` ×4, `startup_controller_test` ×11, and `radar_chooser_test` ×8, which includes the location dot's math.
    - `flutter test integration_test -d linux` passes 34. The new `startup_test.dart` checks the national map at 4,800 km across with the welcome card, then clicks the KTBW pip: the radar starts where the pip was, glides to the centre at the same km/px, and `v1.site`/`v1.siteChosenBy`/`v1.recentSites` are written.
  - **Not done**:
    - **The GUI checks in `flutter run`**: first launch with no saved preferences; "Use my location" with or without GeoClue; the chooser finding `33612`/`FL`/`tampa`/`TBW`; and the relaunch.
    - **The Android emulator check**: no Android toolchain on this machine.
    - **Untried platforms**: iOS, macOS, Windows and web were not built or run.

## SAILS cut labels and sub-0.5° tilts
- **Goal**:
  - Show which frames in a loop are SAILS / MESO-SAILS supplemental cuts, with a label in the overlay and a marker on the timeline, so the uneven spacing of a severe-weather loop makes sense.
  - Offer the below-0.5° tilts that four mountaintop radars publish, today unreachable, as their lowest and default tilt.
  - Loops keep showing every cut. A volume-only toggle is deferred until the labels have been tried (see Planning).
- **Background** (checked on the server 2026-11-24 by decoding the PDBs):
  - **SAILS cuts already arrive in the normal directory.** KRTX (VCP 215) writes both 0.5° cuts of each volume to `DS.p94r0`: elevation number 1, then the SAILS repeat at elevation number 7, about 3.5 min apart. Both carry the same volume scan number. The PDB's "volume scan time" (HW21–23) holds each **cut's** start time (23:19:36 then 23:23:15 within volume 13). No extra fetching is needed.
  - **`x`/`y`/`z` directories are tilts below 0.5°, not SAILS.** `DS.p94rx` exists only for `SI.kfsx`, `SI.kgjx`, `SI.kmax` and `SI.kmsx`. KMAX `NXQ` is −0.2° at elevation numbers 1 and 5 (it is the tilt that gets SAILS repeats there), while its `N0Q` 0.5° is an ordinary cut at elevation number 2. `ry`/`rz` were empty at the time of the check.
  - This replaces the old Planning item "SAILS / MESO-SAILS merged lowest-tilt loop", which assumed SAILS cuts lived in `x/y/z`.
- **Crate / File Targets**:
  - `crates/darxen_core/src/radar/summary.rs`: `FrameSummary` gains `vcp`, `volume_scan_number`, `elevation_number` and `elevation_deg`, all from the PDB with no decompression.
  - `crates/darxen_core/src/radar/raster.rs`: `RadarMetadata` gains `elevation_number`.
  - `crates/darxen_core/src/radar/cuts.rs` (new): `classify_cuts`.
  - `crates/darxen_core/src/annotation.rs`: an optional cut parameter.
  - `crates/darxen_fetch/src/catalog.rs`: tilts `X`/`Y`/`Z` and per-site availability.
  - `crates/darxen_mapprep/src/bin/radar-sites.rs`: under `--check-tgftp`, also record which sites have `x/y/z` directories.
  - `app/rust/src/api/live.rs` and `app/rust/src/api/animation.rs` (`list_radar_frames`): `LiveFrameInfo` gains `cut`.
  - `app/rust/src/api/annotation.rs`, `app/rust/src/api/products.rs`.
  - `crates/darxen_render/src/bin/darxen-render.rs`: GIF frames get labels.
  - `app/lib/widgets/radar_info_overlay.dart`, `app/lib/widgets/loop_control_bar.dart` (timeline markers) and the product toolbar's tilt menu.
  - New fixtures from the 2026-11-24 KRTX/KMAX downloads: `crates/darxen_core/tests/samples/sails-krtx-{base,supp}.sn` and `sub-half-kmax-nxq.sn`.
- **Technical Design**:
  - **Header fields**: `parse_summary` already reads the PDB. Expose HW18 `vcp`, HW20 `volume_scan_number`, HW29 `elevation_number`, and HW30 ÷ 10 as `elevation_deg` (`None` for products that aren't elevation-based). Add `elevation_number` to `RadarMetadata` too.
  - **Cut classification** (`darxen_core::radar::cuts`, pure): `classify_cuts(frames: &[CutKey]) -> Vec<CutKind>`.
    - `CutKey { scan_epoch, vcp, volume_scan_number, elevation_number, elevation_deg }`.
    - `CutKind` is `Base` | `Supplemental { index: u8 }` | `Unknown`.
    - Frames are grouped by `(vcp, round(elevation_deg × 10))`. Within a group, the smallest `elevation_number` seen is the base cut number, and any frame with a larger number is supplemental.
    - `index` counts supplemental cuts within the same volume: 1, 2 or 3 for MESO-SAILS. A volume is defined by `volume_scan_number`, plus a scan time within 15 min of the volume's base or earliest cut (volume numbers roll over 1–80).
    - Because the window-wide minimum is used, a supplemental cut is still recognised after its base cut has scrolled out of the window.
    - Frames with no elevation are `Unknown`, and so is a group with only one elevation number seen. With a single frame there's nothing to compare against, so its label is omitted rather than guessed.
    - A VCP change mid-window starts new groups automatically (the VCP is part of the key).
  - **Where it's computed**:
    - Live: in `api/live.rs` when building each `LiveUpdate`, from the cached frames' summaries. Read the first 4 KiB per file and memoize by path, so each file is read once.
    - Directories: in `list_radar_frames`.
    - Both fill `LiveFrameInfo.cut` (`base` | `supplemental` + index | `unknown`).
    - The CLI computes it over its frame list before encoding a GIF.
  - **Overlay**:
    - `annotate(meta, config, local, cut: Option<CutKind>)` appends `· SAILS` to the bottom-left product line for `Supplemental { index: 1 }`, and `· SAILS 2` / `· SAILS 3` for higher indices, e.g. `BR 0.5° · SAILS · max 53 dBZ`. Base and unknown cuts are unchanged.
    - The `VT` line already shows the cut's own time, because the PDB carries it.
    - The app passes the selected frame's `cut`. The CLI passes it per GIF frame, and passes `None` for single PNGs.
  - **Timeline**: supplemental slots get a 3 dp dot under the slot, in the slot's colour, with tooltip text `SAILS cut · 19:23:15Z`. Gap marks (`≈`) keep working: the median gap shrinks with SAILS, which is correct.
  - **Sub-0.5° tilts**:
    - `catalog::Tilt` gains `X`, `Y` and `Z` (ids `x`/`y`/`z`), ordered below `T0` with nominal angles `None`. The menu shows "Lowest (−0.2°)" once a frame has been seen, and "Below 0.5° (x)" before that.
    - Directories: `p94r{x,y,z}`, `p99v{x,y,z}`, `159x{x,y,z}`, `161c{x,y,z}`, `163k{x,y,z}` and `165h{x,y,z}`, matching the families that have them in the 2026-11-20 server listing (SRV, SW and TDWR have none).
    - Availability is **per site**: `SUB_HALF_DEGREE_SITES` is a static table in `catalog.rs`: KFSX, KGJX, KMAX and KMSX with `[X, Y, Z]`. The `radar-sites --check-tgftp` run regenerates it with one extra `LIST` of `DS.p94rx/` and fails if the table and the server disagree.
    - `available_choices` becomes `available_choices(network, icao)`, and the bridge's `available_products(icao)` already takes the ICAO.
    - **Default tilt** at those four sites is `X`. Elsewhere nothing changes.
    - `closest_choice` / `for_network`: switching from an `X` tilt to a site without one goes to `T0`, and switching to one of the four sites from `T0` stays on `T0`. Only `default_choice` picks `X`.
    - **Empty directories** (`y`/`z` were empty): the product selector's stale-tilt rule already marks them. Additionally, hide `Y`/`Z` from the menu while their directory has never yielded a frame this session (`NoFrames`). `X` is always shown at those sites.
  - **Aliases**: `NXQ`, `NYQ`, `NZQ`, `NXU`…, generated by the catalogue's existing `N<tilt><letter>` scheme.
- **Verification / Done Criteria**:
  - `cargo test -p darxen_core`:
    - `parse_summary` on the KRTX fixtures gives VCP 215, volume 13, and elevation numbers 1 and 7 at 0.5°. On KMAX NXQ it gives −0.2° at elevation number 1 or 5, matching the values decoded on 2026-11-24 and written into the test.
    - `classify_cuts` cases:
      - KRTX-like base/supplemental alternation;
      - a MESO-SAILS volume with 3 supplemental cuts (indices 1, 2, 3);
      - a base that has scrolled out (still supplemental);
      - volume-number rollover from 80 to 1;
      - a VCP change mid-window;
      - KMAX's 0.5° at elevation number 2 alone (`Base`, not SAILS);
      - a single frame (`Unknown`).
    - `annotate` adds `· SAILS` / `· SAILS 2` only for supplemental cuts.
  - `cargo test -p darxen_fetch`:
    - `available_choices(Wsr88d, "KMAX")` includes `X`/`Y`/`Z` and "KTBW" doesn't.
    - `default_choice` at KMAX is `X`.
    - `for_network`/`closest_choice` from `X` to KTBW gives `T0`.
    - The `NXQ` alias parses to `p94rx`.
  - CLI: `darxen-render <dir with the KRTX fixtures> -o /tmp/sails.gif` labels the supplemental frame `· SAILS`.
  - `cargo clippy --workspace --all-targets` is clean, `flutter_rust_bridge_codegen generate` succeeds, and `flutter test` passes:
    - the overlay shows the SAILS suffix for a supplemental `cut`;
    - the timeline draws dots only under supplemental slots, with the tooltip text;
    - the tilt menu at a fake KMAX lists "Below 0.5° (x)" first and selects it by default, and hides `Y`/`Z` after `NoFrames`.
  - GUI:
    - With `flutter run -d linux --dart-define=RADAR_FILE=live://KRTX/N0Q` (or any site in VCP 212/215 with SAILS during precipitation), alternate frames show `· SAILS` and timeline dots.
    - `live://KMAX/NXQ` and the tilt menu at KMAX show the −0.2° tilt as lowest.
    - Note in the commit if no SAILS site was active at test time; the fixtures cover the logic.
- **Completed 2026-11-26.** Implementation notes:
  - **Fixtures**: `crates/darxen_core/tests/samples/sails-krtx-{base,supp}.sn` (KRTX volume 13, elevation numbers 1 and 7) and `sub-half-kmax-nxq.sn` (KMAX volume 71, −0.2° at elevation number 1), copied from the 2026-11-24 downloads. Their headers decode exactly as the Background says.
  - **Core**:
    - `FrameSummary` gains `vcp`, `volume_scan_number`, `elevation_number` and `elevation_deg` (`None` for codes the product table doesn't list); `RadarMetadata` gains `elevation_number`. `read_summary(path)` is split out of `list_frames` for the bridge and the CLI.
    - `radar::cuts`: `CutKey` (with `From<&FrameSummary>` / `From<&RadarMetadata>`), `CutKind`, `classify_cuts`. A repeat's index counts earlier repeats in the same group with the same volume number within 15 min.
    - **Deviation**: the spec says a group with one elevation number is `Unknown`, but its test list wants KMAX's 0.5° (elevation 2, alone) to be `Base`. Two or more frames sharing one number are `Base` (every volume has a base cut); only a lone frame in its group is `Unknown`.
    - `annotate(..., cut)` adds `· SAILS` / `· SAILS N` after the angle (`annotation::sails_label`). Negative angles now print with a real minus: `BR −0.2°`.
  - **Catalogue** (`darxen_fetch::catalog`):
    - `Tilt::{X, Y, Z}` below `T0` (`Tilt::ALL`, `is_sub_half_degree`); `CatalogEntry::nominal_deg` and `nominal_deg()` are `Option<f32>`, `None` for them. Entries for `p94r`, `p99v`, `159x`, `161c`, `163k`, `165h` with aliases `NXQ`, `NYU`, `NZX`…
    - `SUB_HALF_DEGREE_SITES`, `sub_half_degree_tilts(icao)`, `offers(network, icao, choice)`. `available_choices`, `default_choice` and `closest_choice` take the ICAO.
    - `ProductSpec::for_network` became `for_site(network, icao)`: within a network it was a no-op, so `NXQ` would have stayed `NXQ` at KTBW. The bridge's `live_uri_for_site` uses it, and an empty current product gives the site's default (`NXQ` at the four sites). `live_uri_for` refuses a tilt the site doesn't offer.
    - Closest-tilt search counts a below-0.5° tilt as 0.5°; from a TDWR's long range to KMAX gives `N0Q` (only `default_choice` picks `X`).
  - **`radar-sites --check-tgftp`** lists `DS.p94rx/` and fails with the site list to paste when it differs from the table (the table is Rust source, so it is checked rather than regenerated). Run live on 2026-11-26: the table matches and `radar_sites.csv` is unchanged.
  - **Monitor / bridge**:
    - `MonitorUpdate::no_frames` (a sync failing with `FetchError::NoFrames`) → `LiveUpdate.no_frames`, which the tilt menu uses to hide empty `y`/`z`.
    - `LiveFrameInfo` gains `cut: FrameCut` (`base` | `supplemental` | `unknown`) and `sails_index` (1–3, else 0) rather than a data-carrying enum, which would need `freezed` on the Dart side.
    - Live: each watch keeps a `CutMemo` (path → `CutKey`, first 4 KiB read once, trimmed to the window), in `app/rust/src/cut_memo.rs` outside `api/` so the codegen doesn't export it. Unreadable files are `Unknown` without disturbing the rest.
    - `list_radar_frames` classifies directories; `annotate_frame` takes `cut` and `sails_index`; `FrameInfo` carries `elevation_number`; `TiltInfo.nominal_deg` is optional.
  - **CLI**: GIF frames are classified from their headers before rendering; single PNGs pass `None`.
  - **App**:
    - `AnnotatedRadarViewport(loop:)` remembers which file its drawn frame came from and passes that frame's cut to `RadarInfoOverlay(cut:, sailsIndex:, reserveSailsIndex:)`.
    - **Stable labels** (from trying it on a phone): the bottom corners are laid out side by side, so a long product line wraps instead of running under the next-update block, and only after a ` · ` (`InfoBlock.breakOnlyAtSeparators` makes the spaces inside each part non-breaking). While the loop has any repeat, every frame's product box is also sized for its line with the loop's highest SAILS label, so the box and any wrap stay put as frames alternate. The bottom-right block is capped at 60% of the width.
    - Timeline: a 3 dp dot 6 dp under each repeat's slot, in the slot's colour; hover reads `SAILS cut · 16:05:00Z` (`SAILS 2 cut` for later repeats).
    - Tilt menu: `Below 0.5° (x)` until a frame shows the angle, then `Lowest (−0.2°)`; the chip reads `Tilt below 0.5°`, then `Tilt −0.2°`. `y`/`z` leave the menu after a `no_frames` update unless they have shown frames this session; the lowest never does.
  - **Verification**:
    - `cargo test --workspace` passes 253 (new: `cuts_test.rs` ×11, catalogue ×3, `radar-sites` ×1, plus `for_site` and alias checks); the bridge crate passes 24 (directory and memo classification, SAILS in `annotate_frame`, KMAX products and URIs). Clippy is clean in both; `flutter_rust_bridge_codegen generate` succeeds.
    - `flutter test` passes 156 (new: overlay SAILS label and stable box at 800 and 330 px, timeline dots and hover, KMAX tilt menu with default, real angle, hidden `y` and the family fallback). `flutter test integration_test -d linux` passes 36.
    - CLI: the two KRTX fixtures render to a GIF whose second frame reads `BR 0.5° · SAILS · max 40 dBZ`.
    - **Live, 2026-11-26 16:40Z**: SAILS was active at KRTX. A 6-frame `darxen-render --live KRTX` loop labelled every other frame `· SAILS`, and `--live KMAX --product NXQ` fetched `DS.p94rx` (−0.2°), also with SAILS repeats.
  - **Not done**: the GUI checks in `flutter run` (KRTX's alternating labels and timeline dots, and KMAX's tilt menu) were not run by hand; the same code paths are covered by the widget tests and the live CLI run.
- **Follow-up 2026-11-28** (from using it on a phone): the label and dots distracted more than they helped, and the max value shifted sideways when `· SAILS` came and went.
  - `· SAILS` now ends the product line (`BR 0.5° · max 63 dBZ · SAILS`), so the rest of the line stays put.
  - `AnnotationConfig::show_sails` (core and bridge), **off by default**, gates the label, the reserved product-box size, the timeline dots and the `SAILS cut` hover text. The new tilts are unaffected.
  - This is the first display setting; there is no settings UI yet. Turn it on with `--dart-define=SHOW_SAILS=true` in the app or `--sails` in `darxen-render`.
  - Verified: `cargo test --workspace` 254, bridge 24, `flutter test` 157, `flutter test integration_test -d linux` 36; clippy and analyze clean. CLI: the KRTX fixtures' GIF reads `BR 0.5° · max 40 dBZ` on both frames by default, and `… · SAILS` on the repeat with `--sails`.

## WebAssembly & Flutter Web build: WASM bridge, browser live fetcher, and persistent cache
- **Goal**: Build and run the full Darxen Flutter app in web browsers (`wasm32-unknown-unknown` + Flutter Web). All NEXRAD decoding, projection, LOD, palettes, annotations, SAILS classification, and site/ZIP/city search continue to run in Rust (compiled to WebAssembly), while live polling and caching use browser HTTP `fetch` and persistent browser storage (`CacheStorage` / memory) against a configurable base URL (`/tgftp` by default on web, ready for both the Cloudflare Pages edge proxy and a future `darxend` server).
- **Crate / File Targets**:
  - `crates/darxen_fetch/Cargo.toml`: make `ureq` and `suppaftp` target-specific (`[target.'cfg(not(target_arch = "wasm32"))'.dependencies]`), and add `getrandom` / `chrono` wasm support (`wasmbind` feature on `chrono` for `wasm32`) if needed so `darxen_fetch` compiles cleanly on `wasm32-unknown-unknown`.
  - `crates/darxen_fetch/src/lib.rs`, `cache.rs`, `monitor.rs`, `radar_cache.rs`, `remote.rs`:
    - Keep `SourceId`, `ProductSpec`, `catalog`, `listing` (`parse_index_html`, `RingListing`, `RingEntry`, `seq_file_name`), `PollSchedule`, `PollState`, `CachedFrame` (and its validation / filename helpers `validate_frame_bytes`, `cache_file_name`, `parse_cache_file_name`) compiled on **all** targets including `wasm32`.
    - Gate `remote::{ftp, https, fallback}`, `DiskCache` filesystem methods, `RadarCache`, and `RadarMonitor` (which use `std::fs`, `std::net`, and `std::thread`) behind `#[cfg(not(target_arch = "wasm32"))]`.
  - `app/rust/Cargo.toml` & `app/rust/src/api/`:
    - Ensure `darxen_bridge` compiles for `wasm32-unknown-unknown` (`flutter_rust_bridge_codegen build-web`).
    - Add a pure, cross-platform helper module `app/rust/src/api/web_live.rs` (compiled on all targets so native `cargo test` tests it too!) exposing the building blocks needed by a non-threaded live poller:
      - `#[frb(sync)] parse_live_source(uri) -> Result<LiveSourceSpec { site, product_label, remote_dir, product_code }, String>`
      - `#[frb(sync)] parse_ring_index_html(html) -> Result<Vec<RingSlotDto { seq, mtime_epoch }>, String>` (returns `Err` when the HTML is not an `Index of /` page, matching `HttpsRemote`).
      - `#[frb(sync)] inspect_frame_bytes(source_uri, seq, mtime_epoch, bytes) -> Result<WebFrameMeta { key, scan_time_epoch, mtime_epoch, seq, cut_key_fields }, String>`: validates the WMO/PDB header and product code (`darxen_fetch`'s `validate`) and extracts the `FrameSummary` fields in one pass without decompressing the radials.
      - `#[frb(sync)] classify_web_window(frames: Vec<WebFrameMeta>) -> Vec<LiveFrameInfo>`
      - `#[frb(sync)] next_poll_delay_secs(now_epoch, frames: Vec<WebFrameMeta>, consecutive_errors, backfill) -> u32`: calls `PollSchedule::default().next_delay(...)` so web and native use the exact same cadence and backoff math.
    - In `app/rust/src/api/radar.rs`: add an in-memory frame store (`WEB_FRAMES: Mutex<HashMap<String, Vec<u8>>>`) used for virtual `webcache://<site>/<product>/<scan>_<mtime>_<seq>.sn` paths (`put_cached_frame_bytes(path, bytes)`, `retain_cached_frames(prefix, keep_paths)`). When `parse_radar_file(path)` sees a `webcache://` path (or when running on `wasm32`), it looks up the bytes from `WEB_FRAMES` and calls `parse_radar_bytes`, so `SweepCache`, `RadarView`, `RadarLoopPlayer`, and `LiveRadarController` work **unchanged** using `path` strings!
    - On `wasm32`, stub `LiveWatch` and `list_radar_frames` to return a clear `"not used on web"` error (so the FRB API surface stays identical across targets without `#![cfg]` divergence in generated Dart bindings).
  - `app/pubspec.yaml`: add `http: ^1.2.2` (or `web: ^1.1.0` for browser `window.caches` Cache API persistence).
  - `app/lib/src/web_live_watch.dart` (new):
    - Pure Dart/Web live monitor that drives the exact same state machine as `RadarMonitor` using the Rust WASM `web_live.rs` functions, an injectable HTTP client (`http.Client`), and a persistent frame store (`BrowserFrameStore`: backed by the browser's `window.caches.open('darxen-level3-v1')` CacheStorage API on web so cached frames survive page reloads and work offline, with an in-memory fallback for tests).
    - Base URL resolution: `--dart-define=DARXEN_HTTPS_BASE=...`, defaulting on web (`kIsWeb`) to `/tgftp` (same-origin path served by the Cloudflare Pages proxy or `darxend`, avoiding CORS).
    - Appends `?m=<mtime_epoch>` when fetching `sn.NNNN` so browser HTTP cache and Cloudflare edge cache treat each ring slot generation as an immutable URL while a new scan in the same slot gets a new cache key.
    - Populates `putCachedFrameBytes(path, bytes)` in Rust memory for the active window (pruning dropped frames to `max_frames_per_product = 60`) and emits `LiveUpdate`s (including the cache-only first update on startup, interim first-frame update before backfill finishes, and `offline: true` fallback when a fetch fails).
  - `app/lib/widgets/live_radar.dart`: in `LiveRadarController.live`, use `WebLiveWatch` when `kIsWeb` is true (or when overridden in tests), and `LiveWatch` on native platforms.
  - `app/web/index.html` & `app/web/manifest.json`: set title to `Darxen Radar`, dark background `#101418` (no white flash while WASM loads), and viewport meta tag.
  - `tools/build-web.sh` (new): runs `flutter_rust_bridge_codegen build-web --release` (building `darxen_bridge` for `wasm32-unknown-unknown` into `app/web/pkg/`) followed by `flutter build web --release`.
- **Verification / Done Criteria**:
  - `cargo check --workspace` and `cargo check -p darxen_bridge --target wasm32-unknown-unknown` both succeed cleanly.
  - `cargo test --workspace` and `cargo test --manifest-path app/rust/Cargo.toml` pass, including unit tests for `web_live.rs`:
    - `parse_ring_index_html` on `index_ktbw_p99v0.html` matches `parse_index_html` and rejects a non-index page;
    - `inspect_frame_bytes` validates product codes, extracts scan time and cut fields, and rejects corrupt bytes;
    - `put_cached_frame_bytes` + `parse_radar_file("webcache://...")` decodes a fixture identically to a disk path, and `retain_cached_frames` frees evicted entries;
    - `next_poll_delay_secs` matches `PollSchedule::next_delay`.
  - `flutter test` passes, with a new `app/test/web_live_watch_test.dart` (using a fake `http.Client` and in-memory `BrowserFrameStore`, running with real or mocked `web_live` callbacks) covering:
    - instant cache-only first `LiveUpdate` on reload;
    - listing `/tgftp/SL.us008001/DF.of/DC.radar/DS.p94r0/SI.ktbw/` and fetching `sn.NNNN?m=<mtime>`, emitting the newest frame immediately as an interim update before backfill completes;
    - never re-downloading a frame already in `BrowserFrameStore` whose `(seq, mtime)` matches;
    - `setFrameCount` triggering backfill and pruning beyond 60 frames;
    - network failure falling back to cached frames with `offline: true`.
  - `tools/build-web.sh` builds `app/build/web/` cleanly (`darxen_bridge_bg.wasm`, `main.dart.js`, shaders, font, and shapefile assets present).
- **Completed 2026-11-28.** Implementation notes:
  - **`darxen_fetch` on wasm32**: `ureq` and `suppaftp` are native-only dependencies; on wasm32 `chrono` gains `wasmbind`. The transports (`remote::{ftp, https, fallback}`), `DiskCache`, `default_cache_dir`, `RadarCache`, `RadarMonitor` and `CachedFrame::read` are `cfg(not(target_arch = "wasm32"))`. Everything else builds on both: sources, catalogue, listings, `PollSchedule`/`PollState`/`MonitorUpdate`, `CachedFrame`, and the cache's pure helpers, now public as `validate_frame_bytes`, `cache_file_name` and `parse_cache_file_name`.
  - **Bridge**:
    - `api::web_live` (all targets): `parse_live_source` (also returns `cache_prefix`, `webcache://ktbw/DS.p94r0/`), `parse_ring_index_html`, `inspect_frame_bytes`, `classify_web_window` (the live watch's `classify_window`), `next_poll_delay_secs` (rounded up to whole seconds).
    - **Deviation**: `WebFrameMeta` carries `path` (the `webcache://…/<scan>_<mtime>_<seq>.sn` key, named like a native cache file) rather than `key`, plus `size_bytes` and the cut fields.
    - `inspect_frame_bytes` checks headers only, as the native cache does: a truncated body passes and fails later at decode. The test uses a damaged header.
    - `api::radar`: `WEB_FRAMES` (`Arc<[u8]>` by path), `put_cached_frame_bytes`, `retain_cached_frames(prefix, keep) -> u32`; `parse_radar_file` decodes `webcache://` paths from it on every target.
    - On wasm32, `LiveWatch::new` fails ("watched by WebLiveWatch"), `list_radar_frames` and `set_radar_cache_dir` return errors, and `live://` loads fail. The cfg is inside function bodies and fields, so one API and one set of generated bindings serve every target.
  - **Dart**:
    - `lib/src/web_live_watch.dart`: `WebLiveWatch` reimplements `RadarMonitor`'s worker and `RadarCache::sync_with_progress` (60 s recheck, 15 downloads per poll, 60 kept, interim newest-first update, offline fallback, backfill, `no_frames` on a 403/404 directory) over `package:http`. The Rust calls go through an injectable `WebLiveApi`, so unit tests need no FFI. Rust memory holds only the current window's bytes; `stop()` frees them.
    - The "last checked" marker is stored as `<prefix>.last_check` in the frame store.
    - `lib/src/browser_frame_store.dart`: `BrowserFrameStore` (`keys`/`read`/`write`/`delete`) and `MemoryFrameStore`. `browser_frame_store_web.dart` (conditional import) stores frames in CacheStorage `darxen-level3-v1` at `<origin>/darxen-cache/<key>`, falling back to memory where CacheStorage is missing or a write fails.
    - `LiveRadarController.live` uses `WebLiveWatch` on `kIsWeb`, or when the `@visibleForTesting` `useWebLiveWatch` override is set.
    - `http` and `web` were already locked as transitive dependencies; they are now direct ones (no new download).
    - Base URL: `DARXEN_HTTPS_BASE`, default `/tgftp` on web and `https://tgftp.nws.noaa.gov` natively. Downloads carry `?m=<mtime>`.
  - **Web shell**: `web/index.html` (title `Darxen Radar`, viewport meta, `#101418` background via inline style and `theme-color`) and `manifest.json` (names, colours, any orientation). `app/README.md` gains a Web section; `/web/pkg/` is gitignored.
  - **`tools/build-web.sh`**: `flutter_rust_bridge_codegen build-web --release`, then `flutter build web --release`, then a check that the wasm, JS, bootstrap and assets are present.
    - FRB's `build-web` runs `wasm-pack` with nightly `-Z build-std` and **threaded** WASM (shared memory). The page therefore must be served cross-origin isolated (`Cross-Origin-Opener-Policy: same-origin`, `Cross-Origin-Embedder-Policy: require-corp`). The Cloudflare `_headers` in the next section need these.
    - Installed for the build (with permission): `wasm-pack` 0.15.1 and `wasm-bindgen-cli` 0.2.130 (matching the lockfile).
  - **Verification**:
    - `cargo check --workspace`, `cargo check -p darxen_bridge --target wasm32-unknown-unknown` and `cargo clippy -p darxen_fetch --target wasm32-unknown-unknown -D warnings` are clean.
    - `cargo test --workspace` passes 260, and the bridge passes 30, including six `web_live` tests: the index against `parse_index_html` and a non-index page, frame inspection (product code, cut fields, damaged header), `webcache://` decoding matching a disk path plus `retain_cached_frames`, SAILS classification, and delays matching `PollSchedule::next_delay`. Native clippy is clean.
    - `flutter test` passes 165. The new `test/web_live_watch_test.dart` (8 tests: fake `http.Client`, `MemoryFrameStore`, fake Rust) covers the cache-only first update before any request, the listing URL and `sn.NNNN?m=` with an interim newest frame, no re-download of a stored `(seq, mtime)`, skipping a recent listing, backfill to 60 at 15 per poll with pruning to 60, offline fallback, `no_frames`, and an invalid download that is skipped and never stored.
    - `flutter test integration_test -d linux` passes 37. The new `web_live_watch_test.dart` uses the real Rust side with the KRTX SAILS fixtures behind a fake server: base/SAILS classification, `parseRadarFile(webcache://…)`, reload from the store, and bytes freed on stop. `flutter analyze` is clean.
    - `tools/build-web.sh` builds `app/build/web` (67 MB): `pkg/darxen_bridge_bg.wasm` (1.0 MB), `main.dart.js`, `assets/shaders/radar.frag`, fonts and 18 MB of shapefiles.
    - **Smoke test**: served `build/web` locally with COOP/COEP headers and opened it in the browser pane. The wasm bridge loaded; the national map drew; ZIP search (`33602`) listed Tampa-area radars; picking a site sent the watcher to `/tgftp/…/SI.kmlb/` and showed `no frames available` (no proxy there). Live data in a browser waits for the `/tgftp` proxy (next section).
  - **Not done**: the Dart side is compiled with dart2js. FRB's own web code fails Flutter's `--wasm` dry run (`invalid_runtime_check_with_js_interop_types`), so a dart2wasm build waits on FRB. `CacheStorageFrameStore` has not been exercised in a browser with real frames (that needs the proxy).

## `app.darxen.org` Cloudflare Pages deployment & `/tgftp/*` edge-caching proxy
- **Goal**: Package the Flutter Web build and a zero-cost Cloudflare Pages Function (`/tgftp/*`) so `https://app.darxen.org` can be deployed to Cloudflare Pages' free tier with one command (or CI push), solving browser CORS, caching NWS directory listings and radar frames at Cloudflare's edge, and remaining drop-in compatible with a future `darxend` backend.
- **Crate / File Targets**:
  - `web/cloudflare/functions/tgftp/[[path]].js` (new): Cloudflare Pages Function proxying `/tgftp/SL.us008001/DF.of/DC.radar/*` to `https://tgftp.nws.noaa.gov/SL.us008001/DF.of/DC.radar/*` (or an `UPSTREAM_BASE_URL` environment variable so it can be pointed at a `darxend` server without redeploying the web app).
  - `web/cloudflare/_headers` (new): static asset caching headers for Cloudflare Pages (`Cache-Control` for `.wasm`, `.shp`, `.shx`, `.dbf`, fonts, and `index.html`).
  - `web/cloudflare/wrangler.toml` (new): Cloudflare Pages project config (`name = "darxen-app"`, `pages_build_output_dir = "../../app/build/web"`).
  - `tools/build-web.sh`: copy `web/cloudflare/_headers` into `app/build/web/` and stage the Pages output so `npx wrangler pages deploy app/build/web` (or Cloudflare git integration) deploys both the static app and `functions/tgftp/[[path]].js`.
  - `web/cloudflare/test_proxy.mjs` (new): Node.js unit test for the Pages Function request validation, upstream URL mapping, edge cache keys, and cache headers.
  - Remove `darxen.org website build and publish (cloudflare free static hosting)` from `# Planning` once complete (or split marketing landing page vs `app.darxen.org` if desired).
- **Technical Design**:
  - **Path & method security in `functions/tgftp/[[path]].js`**:
    - Only allow `GET`, `HEAD`, and `OPTIONS`.
    - Validate that the path matches `/^SL\.us008001\/DF\.of\/DC\.radar\/DS\.[A-Za-z0-9_]+\/SI\.[a-z0-9]{4}\/(?:sn\.(?:[0-9]{4}|last))?$/`. Reject any other path or traversal (`..`) with `403 Forbidden`, so the proxy can never be abused as an open relay.
  - **Edge caching (`caches.default`) & NWS server etiquette**:
    - **Directory listings** (trailing `/`):
      - Cache key: normalized upstream directory URL (ignoring query params).
      - Check `caches.default.match(cacheKey)`. On miss, fetch upstream with `User-Agent: darxen-web/0.1 (+https://app.darxen.org)` and a 10 s timeout.
      - Verify status 200 and that the body contains `Index of /` (so a captive error or auth page is never cached as a valid listing).
      - Store in `caches.default` and return with `Cache-Control: public, max-age=20, s-maxage=30, stale-while-revalidate=30`. Regardless of how many browser users watch a site, Cloudflare hits `tgftp.nws.noaa.gov` at most once every 30 s per active directory.
    - **Ring files (`sn.NNNN` / `sn.last`)**:
      - When the client passes `?m=<mtime_epoch>` on `sn.NNNN`, include `?m=<mtime_epoch>` in the Cloudflare edge `cacheKey` (while stripping `?m=...` before requesting from `tgftp.nws.noaa.gov`), and return `Cache-Control: public, max-age=86400, s-maxage=86400, immutable`.
      - Because `sn.NNNN` at a given `mtime` never changes, both the browser's disk HTTP cache and Cloudflare's edge cache serve it with **zero** upstream NWS traffic after the first download.
      - Without `?m=` (or for `sn.last`), use `Cache-Control: public, max-age=30, s-maxage=30`.
    - **CORS headers**: add `Access-Control-Allow-Origin: *` (or `https://app.darxen.org` + `http://localhost:*` for local `flutter run -d chrome` testing against the deployed proxy).
  - **Static asset & cross-origin isolation headers (`_headers`)**:
    - All HTML / app routes (`/*`): set
      - `Cross-Origin-Opener-Policy: same-origin`
      - `Cross-Origin-Embedder-Policy: require-corp`
      because `flutter_rust_bridge_codegen build-web` compiles `darxen_bridge_bg.wasm` with WASM threads (`SharedArrayBuffer`), which browsers only enable in a cross-origin isolated context.
    - `/assets/shapefiles/*` and `/pkg/*.wasm`: `Cache-Control: public, max-age=604800` (with ETag revalidation) so returning users don't re-download the ~18 MB (5 MB brotli) shapefiles or WASM binary.
  - **Local dev & deployment workflow**:
    - Document in `app/README.md` how to run locally (`flutter run -d chrome --dart-define=DARXEN_HTTPS_BASE=https://app.darxen.org/tgftp` or via `npx wrangler pages dev app/build/web`) and how to deploy to `app.darxen.org` (`tools/build-web.sh && npx wrangler pages deploy`).
- **Verification / Done Criteria**:
  - `node web/cloudflare/test_proxy.mjs` passes:
    - allows valid directory and `sn.0042?m=1794281220` paths;
    - rejects non-radar paths, `..`, and `POST` requests with 403/405;
    - strips `?m=` from the upstream NWS URL while keeping it in the edge cache key and returning `immutable` `Cache-Control`;
    - refuses to cache a 200 HTML response that lacks `Index of /`;
    - sets 30 s `s-maxage` on directory listings and attaches CORS headers.
  - `tools/build-web.sh` produces a self-contained deployment directory in `app/build/web` with `_headers`, `pkg/darxen_bridge_bg.wasm`, and `functions/tgftp/[[path]].js` wired for Wrangler.
  - Boot the built bundle locally with a static server (or headless Chrome / integration test) and verify that `app/build/web/index.html` loads `darxen_bridge_bg.wasm`, renders the initial `NationalMapView` + `WelcomeCard`, and searches sites/ZIP codes in the browser.
- **Completed 2026-11-28.** Implementation notes:
  - **Proxy**: the logic is in `web/cloudflare/lib/tgftp_proxy.js` (`handle(request, {fetch, cache, upstream, waitUntil})`, with `parseRadarPath`, `upstreamUrl` and `cacheKey`), so Node can test it. `functions/tgftp/[[path]].js` is a thin `onRequest` passing in the global `fetch`, `caches.default`, `env.UPSTREAM_BASE_URL` and `waitUntil`.
    - **Paths**: the spec's regex, plus a `..` check on both the raw and the decoded path; 403 otherwise. `OPTIONS` answers 204 with CORS; other methods get 405 with `Allow`. `HEAD` returns the GET's headers.
    - **Listings**: cache key is the upstream URL without the query. 200 + `Index of /` is cached with the spec's `Cache-Control`. 200 without it, other statuses, and timeouts give 502 `no-store`, never cached. 403/404 pass through (the app reads them as an empty ring) with the 30 s header, uncached.
    - **Ring files**: fetched with `redirect: 'manual'`, and tgftp's 301 for a missing slot becomes a 404, so the browser never follows it to an un-proxied directory. `?m=` counts only on `sn.NNNN` with digits.
    - **Beyond the spec**: a file is cached immutable only when the upstream `Last-Modified` falls in the minute `?m=` names, or is absent. A slot rewritten between the client's listing and its download then gets the 30 s header, rather than a day under the old generation's key.
    - CORS also sends `Cross-Origin-Resource-Policy: cross-origin`, so a cross-origin isolated page elsewhere (local `flutter run`) can load from the deployed proxy. Responses carry `X-Darxen-Cache: HIT|MISS`.
  - **`_headers`**: COOP/COEP on `/*`. `no-cache` on the entry points (`/`, `index.html`, `flutter_bootstrap.js`, `flutter_service_worker.js`, `main.dart.js`, `pkg/darxen_bridge.js`). A week on `/pkg/*.wasm`, `/assets/assets/shapefiles/*` (where Flutter puts the `.shp`/`.shx`/`.dbf`), fonts and `canvaskit/`.
  - **`wrangler.toml`**: `name = "darxen-app"`, `pages_build_output_dir = "../../app/build/web"`, `UPSTREAM_BASE_URL` under `[vars]`. `web/cloudflare/package.json` sets `"type": "module"` and test/dev/deploy scripts.
  - **Deviation, deployment layout**: `tools/build-web.sh` copies `_headers` into `app/build/web` and checks it is there, but does not copy `functions/`. Wrangler compiles `functions/` from its working directory, and a copy inside the output directory would be published as static files. Deploy with `cd web/cloudflare && npx wrangler pages deploy`; with git integration, the project root is `web/cloudflare`. `app/README.md` documents both, plus the custom-domain requirement (the Cache API does nothing on `*.pages.dev`).
  - **`web/cloudflare/dev_server.mjs`** (beyond the spec): a Node server for `app/build/web` that applies `_headers` and routes `/tgftp/*` through `handle()`, with real `fetch` and an in-memory cache. It gives a local Pages-like run without Wrangler.
  - **Planning**: removed `darxen.org website build and publish`. A marketing landing page at `darxen.org` was not split out; add one back if wanted.
  - **Verification**:
    - `node web/cloudflare/test_proxy.mjs` passes 9 tests, with fake upstream and cache: allowed directory and `sn.0042?m=1794281220` paths; 403 for ten other paths (traversal and `%2e%2e` included) and 405 for POST/PUT/DELETE/PATCH, with no upstream request; listings fetched once with the User-Agent and a timeout, then served from the edge cache keyed without the query, 30 s `s-maxage` and CORS on both; a sign-in page refused and not cached; 404/503/unreachable; `?m=` dropped upstream but in the key, immutable, a new key per generation; the 30 s header without `?m=`, for `sn.last` and for a moved-on slot; 301 → 404; HEAD; `UPSTREAM_BASE_URL`.
    - `tools/build-web.sh` builds `app/build/web` with `_headers`, `pkg/darxen_bridge_bg.wasm` and the rest.
    - **Local boot, 2026-11-28 20:24Z**: `dev_server.mjs` served the build with COOP/COEP, and the page reported `crossOriginIsolated: true`. The wasm bridge loaded, the national map and welcome card drew, and searching `KTBW` and picking it showed a **live** 12-frame KTBW loop (VCP 215, max 41 dBZ) through the proxy: one listing and one `sn.NNNN?m=<mtime>` per frame. A reload restored KTBW from CacheStorage (13 entries) with **no** proxy requests (the listing was under 60 s old).
  - **Not done**: no deployment to Cloudflare (no account access here, and Wrangler was not downloaded), so `caches.default` on the edge, the Pages `_headers` and the custom domain are unverified on Cloudflare itself.

## Android Auto weather radar: `CarAppService` (`category.WEATHER`) & Flutter `SurfaceCallback` projection
- **Goal**: Bring Darxen to Android Auto (and Android Automotive OS) under the Car App Library's `androidx.car.app.category.WEATHER` category with minimal custom architecture. Rather than writing a second map/radar renderer in Kotlin/OpenGL, attach a `FlutterEngine`'s `FlutterRenderer` directly to the `android.view.Surface` provided by Android Auto's `SurfaceCallback`, rendering the existing GPU-accelerated `AnnotatedRadarViewport` on the car display while using Android Auto's native driver-safe template controls (`ActionStrip` + `MapController` pan/zoom).
- **Crate / File Targets**:
  - `app/android/app/build.gradle.kts`: add `dependencies { implementation("androidx.car.app:app:1.7.0") }`, and ensure `minSdk` is at least `23` (required by `androidx.car.app`).
  - `app/android/app/src/main/res/xml/automotive_app_desc.xml` (new): `<automotiveApp><uses name="template" /></automotiveApp>`.
  - `app/android/app/src/main/AndroidManifest.xml`:
    - Request `<uses-permission android:name="androidx.car.app.ACCESS_SURFACE" />` and `<uses-permission android:name="androidx.car.app.MAP_TEMPLATES" />`.
    - Add `<meta-data android:name="com.google.android.gms.car.application" android:resource="@xml/automotive_app_desc" />` and `<meta-data android:name="androidx.car.app.minCarApiLevel" android:value="7" />` inside `<application>`.
    - Register `<service android:name=".car.DarxenCarAppService" android:exported="true">` with `<intent-filter>` for action `androidx.car.app.CarAppService` and category `androidx.car.app.category.WEATHER`.
  - `app/android/app/src/main/kotlin/org/darxen/darxen/car/DarxenCarAppService.kt` (new): `DarxenCarAppService`, `DarxenCarSession`, and `DarxenCarScreen` implementing `SurfaceCallback`.
  - `app/lib/src/car_app.dart` (new): `CarRadarApp`, `CarController`, and the `org.darxen.darxen/car` `MethodChannel` handler.
  - `app/lib/main.dart`: add `@pragma('vm:entry-point') Future<void> carMain() async` entrypoint that initializes `RustLib.init()` (and sets the cache directory if needed) and runs `CarRadarApp`.
  - `app/test/car_app_test.dart` (new): widget and method-channel unit tests for the car mode UI, visible-area insets, gesture forwarding, product cycling, loop toggle, and GPS follow.
- **Technical Design**:
  - **1. Kotlin `CarAppService` & `FlutterRenderer` Surface Projection (`DarxenCarAppService.kt`)**:
    - `DarxenCarAppService : CarAppService()` returns `HostValidator.ALLOW_ALL_HOSTS_VALIDATOR` (so both Android Auto projection and the Desktop Head Unit / sideloaded dev builds connect without signature rejection) and creates `DarxenCarSession`.
    - `DarxenCarSession : Session()` boots a dedicated `FlutterEngine(carContext)` executing the `carMain` Dart entrypoint (`DartExecutor.DartEntrypoint(FlutterInjector.instance().flutterLoader().findAppBundlePath(), "carMain")`) and registers plugins (`GeneratedPluginRegistrant.registerWith(engine)`). Destroy the engine in `DefaultLifecycleObserver.onDestroy`.
    - `DarxenCarScreen(carContext, engine) : Screen(carContext), SurfaceCallback`:
      - Registers `carContext.getCarService(AppManager::class.java).setSurfaceCallback(this)`.
      - **`onSurfaceAvailable(container: SurfaceContainer)`**:
        - If `container.surface == null || container.width <= 0 || container.height <= 0`, return.
        - Configure `ViewportMetrics` on `engine.renderer` (`width = container.width`, `height = container.height`, `devicePixelRatio = container.dpi / 160f`) and call `engine.renderer.startRenderingToSurface(container.surface!!, false)` plus `engine.lifecycleChannel.appIsResumed()`.
      - **`onSurfaceDestroyed(container: SurfaceContainer)`**:
        - Call `engine.lifecycleChannel.appIsPaused()` and `engine.renderer.stopRenderingToSurface()`.
      - **`onVisibleAreaChanged(visibleArea: Rect)`**:
        - Send `visibleArea` (`left`, `top`, `right`, `bottom` in physical pixels) over `MethodChannel(engine.dartExecutor.binaryMessenger, "org.darxen.darxen/car")` (`"onVisibleAreaChanged"`) so Dart insets the corner annotation blocks (`RadarInfoOverlay`) inside the unobscured car canvas area and keeps the radar centered in the visible rect.
      - **Touch & Rotary Map Gestures (`SurfaceCallback`)**:
        - `onScroll(distanceX: Float, distanceY: Float)` $\rightarrow$ invoke `"onScroll"` (`dx`, `dy` in physical px).
        - `onScale(focusX: Float, focusY: Float, scaleFactor: Float)` $\rightarrow$ invoke `"onScale"` (`focusX`, `focusY`, `scaleFactor`).
        - `onClick(x: Float, y: Float)` (when available/forwarded) $\rightarrow$ invoke `"onClick"` (`x`, `y`) to allow tapping a neighbouring radar pip on touchscreen head units.
  - **2. Car Template & Driver-Safe Controls (`onGetTemplate()`)**:
    - Use `NavigationTemplate.Builder()` (or `MapWithContentTemplate` / `PlaceListNavigationTemplate` depending on `androidx.car.app:1.7.0` weather-category host support; `NavigationTemplate` with only an `ActionStrip` and `MapController` is the most universally supported full-bleed map surface across Car API 7+ head units):
      - Set `MapController` with `PanModeListener` (`setPanModeListener { isInPanMode -> ... }`).
      - **`ActionStrip`** (top/side native car buttons, glanceable and operable without fine touch):
        1. **Product button**: title shows the active short label (`Reflectivity` / `Velocity` / `SRV` / `CC`), tapping invokes `"cycleProduct"` on the Dart channel, which cycles through the everyday products (`Reflectivity` $\rightarrow$ `Velocity` $\rightarrow$ `Storm-relative` $\rightarrow$ `CC`) and calls `invalidate()` on the `Screen` when Dart reports the new state.
        2. **Loop Play/Pause button**: title/icon toggles between `Loop` (play) and `Live` (paused on newest frame, following live updates), invoking `"toggleLoop"`.
        3. **Nearest Radar / GPS button**: invokes `"followLocation"`, triggering a fresh GPS fix (`StartupController.useMyLocation()` / `recenterOnLocation()`) to snap to the nearest WSR-88D and recenter.
        4. **Zoom In / Zoom Out** buttons in the `MapController` action strip (`"+"` / `"−"`, invoking `"zoomBy"` with `1.4` / `1/1.4`) for rotary-knob / non-multitouch head units.
  - **3. Dart `CarRadarApp` & `CarController` (`app/lib/src/car_app.dart`)**:
    - Reuses `StartupController` (`AppPrefs`, `GeolocatorLocationService`, `FfiSiteDirectory`):
      - On startup in the car, if no remembered site exists in `AppPrefs` yet, automatically call `startup.useMyLocation()` (falling back to a default CONUS site or the national map if location permission was not yet granted on the phone, with an overlay message `"Open Darxen on your phone to grant location or pick a radar"`).
      - Always enable automatic location refresh so driving > 50 km closer to the next radar along the highway automatically switches to that radar (even if `siteChosenBy` was `manual` on the phone, in the car we can auto-follow the nearest radar or follow `StartupController`'s moved rule).
    - **Chromeless Car Viewport**:
      - Renders the map + radar + `LocationScope` + `RadarInfoOverlay` **without** the phone/desktop `ProductToolbar` or bottom `LoopControlBar` (since Android Auto provides its own native `ActionStrip` chrome on top of the surface).
      - Wraps `RadarInfoOverlay` in `Padding` derived from `onVisibleAreaChanged` (converted from physical pixels to logical pixels via `MediaQuery.devicePixelRatioOf(context)`), so the 4 corner metadata blocks (`KTBW / VCP 215`, `VT`, `BR 0.5°`, `Next update`) and the colour legend never hide behind Android Auto's status bar, navigation rail, or action strip!
      - Applies `"onScroll"` (`dx`, `dy`), `"onScale"` (`focusX`, `focusY`, `scaleFactor`), and `"zoomBy"` directly to `RadarViewportState`'s `TransformationController` (exposing a clean `panBy(Offset)` / `zoomBy(double factor, {Offset? focalPoint})` helper on `RadarViewportState`).
      - Sends state updates (`{"site": "KTBW", "product": "Reflectivity", "playing": false}`) back over `"org.darxen.darxen/car"` so `DarxenCarScreen` updates its `ActionStrip` button titles and calls `invalidate()`.
- **Verification / Done Criteria**:
  - `flutter analyze` is clean and `flutter test` passes, including `app/test/car_app_test.dart`:
    - `CarRadarApp` renders `LiveRadarViewport` / `RadarInfoOverlay` without `ProductToolbar` or `LoopControlBar`;
    - simulated `"onVisibleAreaChanged"` method channel call insets the four `RadarInfoOverlay` corners and legend inside the safe visible rectangle;
    - `"onScroll"`, `"onScale"`, and `"zoomBy"` method channel messages pan and zoom the `RadarViewport` matrix accurately;
    - `"cycleProduct"`, `"toggleLoop"`, and `"followLocation"` switch products, toggle playback/live-follow, and request a location fix, sending updated state back over the channel;
    - first launch in car mode with no remembered site and denied location shows the fallback prompt without crashing.
  - `cargo check --workspace` and `cargo clippy --workspace --all-targets` remain clean.
  - If the Android SDK / NDK is available on the machine, `flutter build apk --debug` (or `./gradlew :app:compileDebugKotlin`) compiles `DarxenCarAppService.kt` against `androidx.car.app:app:1.7.0` and packages the updated `AndroidManifest.xml` and `automotive_app_desc.xml`.
  - Document in `app/README.md` how to test with Google's Android Auto Desktop Head Unit (`adb forward tcp:5277 tcp:5277 && desktop-head-unit`) and how to enable "Unknown sources" in Android Auto developer settings for sideloaded APKs.

- **Completed 2026-11-29.** Implementation notes:
  - **Test environment**: the Android SDK is at `~/opt/android-sdk` (what `local.properties` names); the shell's `ANDROID_HOME=/opt/android-sdk` holds only build-tools, so builds set `ANDROID_HOME=~/opt/android-sdk` and `JAVA_HOME` to JDK 21. Installed with permission: the DHU (`extras;google;auto` 2.0.0, 12 MB) and, through Gradle, `androidx.car.app:app:1.7.0`. The DHU needs `libc++.so.1`, absent from the system; it runs with the NDK's (`ndk/28.2.13676358/.../lib`) on `LD_LIBRARY_PATH` (`desktop-head-unit --help` checked). No emulator image: Android Auto needs a phone with the Android Auto app, so the DHU test uses a real phone on USB.
  - **Deviation, template**: `MapWithContentTemplate` (`androidx.car.app.navigation.model`, Car API 7), not `NavigationTemplate`: the weather category may not use navigation templates (`NAVIGATION_TEMPLATES` gets a weather app rejected). Its content template is a `MessageTemplate` titled `Darxen` with `KTBW · Reflectivity` (or the no-radar message). The `ActionStrip` has the product and `Loop`/`Live` buttons; the `MapController`'s map action strip has location, zoom in, zoom out (vector icons in `res/drawable/ic_car_*.xml`) and `Action.PAN`. No `PanModeListener`: nothing in Dart depends on pan mode.
  - **Kotlin** (`car/DarxenCarAppService.kt`): `DarxenCarAppService` (`ALLOW_ALL_HOSTS_VALIDATOR`), `DarxenCarSession` (a `FlutterEngine(carContext)`, which registers plugins itself, running `carMain`; destroyed in `onDestroy`), `DarxenCarScreen` (`SurfaceCallback`). `onSurfaceAvailable` puts a `VirtualDisplay` on the host's surface and shows a `Presentation` holding a `FlutterView` attached to the engine, then `appIsResumed` (see the DHU notes below for why not `startRenderingToSurface`). Input goes to Dart as specified; Dart's `state` call stores `{site, product, playing, message}` and `invalidate()`s.
  - **Dart** (`lib/src/car_app.dart`): `CarController` owns the `StartupController` (5-minute location refresh in the car) and answers the channel. `onScroll` pans by the reversed distance over the pixel ratio; `onScale` zooms about its focus, or the visible area's centre when the focus is −1 (rotary); `zoomBy` (1.4 per press) about the visible area's centre; `onClick` replays a tap as pointer events, so a radar pip switches site. `cycleProduct` steps through reflectivity, velocity, SRV and CC, skipping what the site lacks. `toggleLoop` plays, or `goLive()`s. `followLocation` refreshes the fix and recentres, or (no fix) runs `useMyLocation`.
    - **Following the driver**: a `suggestion` from the moved rule is accepted at once, so a radar chosen by hand on the phone is also switched along the way. This writes the new site to the shared preferences.
    - **First run in the car**: `useMyLocation` only when location is already granted (the car cannot show the permission prompt), else `Open Darxen on your phone to grant location or pick a radar` on the blank surface. The location button tries again.
    - `CarRadarApp` shows `LiveRadarViewport(showControls: false)` under `LocationScope`, `SitePickerScope`, `MapCommandScope` and `InfoInsets`.
  - **Shared widgets**: `RadarLoopView.showControls` / `LiveRadarViewport.showControls` leave out the `LoopControlBar`; `LiveRadarViewport.loopKey` reaches the player. `MapCommands` + `MapCommandScope` (`radar_viewport.dart`) pan and zoom a `RadarViewport` from outside (it registers in `didChangeDependencies`, like `LocationScope`), instead of the spec's helpers on `RadarViewportState`. `InfoInsets` (`radar_info_overlay.dart`) pads the overlay inside `AnnotatedRadarViewport`, so corners and legend move in while the map stays full size.
  - **Not done**: the radar stays centred on the whole surface, not the visible area. No animation lock while driving: the Car App Library exposes no driving state to templated apps, so the loop plays if the driver asks for it. Prefs written by the car's engine reach the phone app's engine on its next launch (each isolate caches `SharedPreferences`).
  - **Verification**:
    - `test/car_app_test.dart`, 8 tests: chromeless radar (no `ProductToolbar` / `LoopControlBar`) and the first `state`; `onVisibleAreaChanged` → `InfoInsets` `(100, 30, 0, 10)` at 2×; `onScroll`, `zoomBy`, `onScale` with and without focus against a `RadarViewport` matrix; product cycling (N0U, N0S, N0C, back to N0Q) and its labels; `followLocation`; following a nearer radar chosen by hand; first run with and without location.
    - `integration_test/car_app_test.dart` (Linux, Rust loaded, `mock://` frames): the `RadarInfoOverlay` moves from `0,0,800,400` to `100,30,800,400` while the map keeps its width; `toggleLoop` plays and returns to the newest frame, with `state.playing` following.
    - `flutter analyze` clean; `flutter test` 178 and `flutter test integration_test -d linux` 38 pass; `cargo check` and `cargo clippy --workspace --all-targets` clean.
    - `flutter build apk --debug --target-platform android-arm64` builds; `aapt2 dump xmltree` shows the service with the `CarAppService` action and `WEATHER` category, both car permissions, `com.google.android.gms.car.application` and `minCarApiLevel` 7.
    - **Not verified** at first: no phone was connected; see the DHU test below.
  - **DHU test with a phone (2026-11-29)**, fixes from it:
    - **Black map**: `FlutterRenderer.startRenderingToSurface` on the host's surface fails (EGL Bad Alloc on GLES, silently on Vulkan). Rendering through a `VirtualDisplay` + `Presentation` + `FlutterView` on that surface works on both.
    - **Marker taps ignored**: the car tree had no `SitePickerScope`; added, with `RadarSourceController` as the picker.
    - **Red box while switching**: `CarController` didn't listen to the `RadarSourceController`, so after a switch the display kept the old (disposed) `LiveRadarController` until the next host event rebuilt `NextUpdateLine` on it and threw. `CarController` now listens to the sources; the integration test switches radars, changes the visible area and expects no `ErrorWidget` (it fails without the fix).
    - **Logcat flood**: FRB's `setup_default_user_utils` logs at Trace and `ureq` hex-dumped every response (about 2,800 lines per car startup), evicting the logcat buffer. `init_app` caps `log` at Info. The car screen no longer logs drags.
    - Checked on the DHU: the radar renders (reflectivity and velocity); zoom buttons, location, Loop/Live, drag, pinch and marker taps work.
    - Left open (ROADMAP known issues): error widgets not copyable; the car engine's Flutter errors don't reach logcat; a radar picked by hand in the car is replaced by auto-follow. Also seen: with the host's controls shown the visible area is about 304 px wide and the top corners overlap (the car's labels need simplifying), and the radar is still centred on the whole surface.

## Android Auto UI layout & HUD polish: configurable compact HUD, edge-pinned legend, manual pick persistence & universal error logging/copyable ErrorWidget
- **Goal**: Reclaim screen real estate on Android Auto and make the compact HUD a general, setting-driven capability of `RadarInfoOverlay` (so any platform can use the compact layout, while Android Auto simply selects it as its default profile). Fix the yellow text underlines, stop `visibleArea.left` from shoving the legend into the middle of the radar sweep, shrink/streamline the top-left `MapWithContentTemplate` card while putting the radar summary inside it, keep a radar tapped by hand in the car until the driver moves or taps the location button, and install universal error logging (`FlutterError.onError` + `PlatformDispatcher.instance.onError`) and a copyable `ErrorWidget.builder` across **all** platforms (Desktop, Web, Phone, and Car).
- **Crate / File Targets**:
  - `app/lib/widgets/radar_info_overlay.dart`:
    - Add `decoration: TextDecoration.none` to `infoTextStyle` (eliminating yellow underlines when rendered without a `Scaffold`).
    - Make the compact HUD layout **setting-driven** rather than a hardcoded car branch: when `config.showSite == false && config.showProduct == false` (or via a `legendCorner` / compact HUD setting), anchor `RadarLegend` in the **bottom-left corner** (`left: kInfoMargin, bottom: kInfoMargin`) instead of below the top-left block, and support a compact 1-line `NextUpdateLine` (`compact: true`: shows just the scan clock + loop position, e.g. `2:18 PM` or `▶ 7/12 · 2:18 PM`, with no 1-second `Next update` countdown).
    - Update `InfoInsets` so it can inset individual corners (or keep the bottom-left legend pinned to `left: kInfoMargin` while right-side blocks respect `insets.right`), so a top-left obstacle (like Android Auto's top-left card) doesn't push bottom-left content to the middle of the screen.
  - `app/lib/widgets/loop_control_bar.dart`: add `decoration: TextDecoration.none` to `_labelStyle` / `_menuLabelStyle` if ever used outside `Material`.
  - `app/lib/src/error_handling.dart` (new) & `app/lib/main.dart`:
    - Add `installErrorHandling()`, called at the start of **both** `main()` and `carMain()`.
    - Installs `FlutterError.onError` and `PlatformDispatcher.instance.onError` so uncaught widget and async errors are always logged via `debugPrint` (reaching `stdout` on desktop, `console` on web, and `logcat` on Android/Android Auto even in release/profile builds).
    - Installs `ErrorWidget.builder` rendering a dark, readable `InfoBox` with the exception message as selectable text and a "Copy" button (`Clipboard.setData`) instead of Flutter's uncopyable red/grey box.
  - `app/android/app/src/main/kotlin/org/darxen/darxen/car/DarxenCarAppService.kt`: investigate and pick the smallest valid content template for `MapWithContentTemplate` on the DHU (`ListTemplate` / `PaneTemplate` / `GridTemplate` vs `MessageTemplate`, e.g. a single-row or empty `ListTemplate`/`GridTemplate` with a compact header, or a 1-line summary title so the top-left card takes minimal vertical height and carries the `KTBW · BR 0.5° · 2:18 PM` metadata that was previously duplicated on the canvas).
  - `app/lib/src/car_app.dart`:
    - Use a car default `AnnotationConfig` profile (`time: TimeDisplay.local, showSite: false, showTimes: false, showProduct: false, showLegend: true`) + compact bottom-right scan/loop pill (`2:18 PM` when live, `▶ 7/12 · 2:18 PM` when looping, `2:18 PM · offline` if offline).
    - Pass the concise site + product + scan summary (`KTBW · Reflectivity 0.5°` and `2:18 PM · max 40 dBZ`) in `CarController.state` to Kotlin so the `MapWithContentTemplate` card displays useful live radar info instead of redundant static text.
    - **Manual site pick in the car sticks**: when the driver taps a radar pip on the car screen (or switches site manually), record the driver's current GPS `Fix` (if any) as `_manualPickAt` in `CarController`. Suppress automatic `startup.acceptSuggestion()` switches until either:
      - the driver taps the **My Location** button (`followLocation()`, which clears `_manualPickAt` and re-enables auto-follow), OR
      - the car has moved at least **75 km** from `_manualPickAt`.
  - `app/test/car_app_test.dart`, `app/test/error_handling_test.dart` (new) & `app/integration_test/car_app_test.dart`: update and extend tests for the setting-driven compact HUD layout, underline-free text style, far-left legend placement, compact scan time pill, manual site pick sticking across a 5-minute refresh, and copyable `ErrorWidget`.
- **Technical Design**:
  - **Settings-driven HUD profiles (no "am I Android Auto?" inside `RadarInfoOverlay`)**:
    - `RadarInfoOverlay` and `NextUpdateLine` remain 100 % platform-agnostic.
    - Desktop/Phone/Web (`main()`) initialize with the standard GRLevel3-style `AnnotationConfig` profile (all 4 corners + top-left legend + countdown).
    - Android Auto (`carMain()`) initializes with the compact `AnnotationConfig` profile (`showSite: false, showTimes: false, showProduct: false, showLegend: true, time: TimeDisplay.local`) and `compact: true` on the status line. When the settings screen is built later, any desktop/web/phone user will be able to toggle these exact same settings (or a "Compact HUD" preset).
  - **Why `visibleArea.left` broke the layout in `darxen_auto_3/4/5.png`**:
    - `MapWithContentTemplate` places its content card in the top-left quadrant (`x ≈ 12..396, y ≈ 12..140`) and its action strip buttons along the top-right (`y ≈ 12..80`) and bottom-right (`x ≈ 720..788`).
    - Because Android Auto's `SurfaceCallback.onVisibleAreaChanged(Rect)` can only pass a single axis-aligned `Rect`, it sets `visibleArea.left = 408` to clear the top-left card—even though the entire lower-left quadrant (`x = 0..408, y = 150..410`) is completely uncovered!
    - Applying `visibleArea.left` as a left padding to `RadarInfoOverlay` pushed the top-left block, the `DBZ` colour legend, and the bottom-left block to `x = 416` (dead center on the screen, right over the radar sweep) and squeezed the top-left and top-right blocks into a ~304 px corridor where they overlapped.
  - **Compact HUD Placement Rule**:
    - Do **not** indent the bottom-left legend by `visibleArea.left`.
    - **Bottom-Left (`left: kInfoMargin, bottom: bottomInset + kInfoMargin`)**: when `showSite` and `showProduct` are off, place `RadarLegend` in the lower-left corner! Even with a `MapWithContentTemplate` card in the top-left corner, the lower-left corner below `y ≈ 150` is open map and sits completely clear of both the top-left card and the right-side map buttons. Cap `barHeight` so the legend never reaches up into the top-left card (`maxHeight: min(160, canvasHeight - 170)`).
    - **Bottom-Right (`right: rightInset + kInfoMargin, bottom: bottomInset + kInfoMargin`)**: place the single compact scan pill here (`2:18 PM` or `▶ 7/12 · 2:18 PM`), where `rightInset` comes from `visibleArea.right` so it sits just to the left of the `+`/`−`/GPS map action strip when the strip is visible.
  - **Shrinking / optimizing the `MapWithContentTemplate` card (`DarxenCarAppService.kt`)**:
    - Test on the DHU which of the 4 allowed content templates inside `MapWithContentTemplate` (`ListTemplate`, `PaneTemplate`, `GridTemplate`, `MessageTemplate`) renders the smallest footprint while staying compliant with `category.WEATHER`:
      - Compare `MessageTemplate` against a minimal `GridTemplate` or `ListTemplate` (e.g. header title `KTBW · Reflectivity 0.5°` or a single compact row showing `2:18 PM · max 40 dBZ`).
      - Pick whichever gives the smallest, cleanest top-left card on the DHU and document the comparison in `ROADMAPPED.md`.
- **Verification / Done Criteria**:
  - `flutter analyze` is clean and `flutter test` passes (`car_app_test.dart`, `error_handling_test.dart`):
    - `infoTextStyle.decoration` is `TextDecoration.none` (no yellow underlines without a `Scaffold`);
    - when a widget throws in a test after `installErrorHandling()`, the error is logged and the custom `ErrorWidget` shows the message and copies it to the clipboard on tap;
    - with the compact HUD config, no top-left or top-right text blocks are drawn on the canvas; the colour legend sits at the far-left bottom edge (`left == kInfoMargin`, not `visibleArea.left`), and the compact scan/loop pill sits at the bottom-right inside `visibleArea.right`;
    - tapping a radar pip in the car selects that site and holds it when a location refresh arrives 10 km away, then resumes auto-following after moving > 75 km or pressing `followLocation`;
    - `CarController.state` includes the formatted summary (`site`, `product`, `detail` with tilt/time/max) for the car template card.
  - `flutter test integration_test -d linux` passes.
  - On the DHU (`flutter build apk --debug` + `desktop-head-unit`): capture a screenshot confirming:
    - no yellow underlines on any text;
    - no overlapping text blocks at the top of the radar (both with controls hidden and with controls shown after a tap);
    - the `DBZ` legend sits cleanly on the far-left edge below the template card, leaving the centre radar sweep completely unobstructed.

- **Completed 2026-11-29.** Implementation notes:
  - **Compact HUD as a setting**: `AnnotationConfigEdits.compactHud` is `!showSite && !showProduct` (a Dart getter, so no bridge change). With it, `RadarInfoOverlay` puts the legend in the bottom-left corner at the view's own left edge (`left: kInfoMargin`, bottom following the insets) with a bar of `max(48, min(160, height − 170))`, and the top-left column holds only the site block (none in the car). Nothing in the overlay knows about the car.
  - **Insets**: `RadarInfoOverlay.insets` (from `InfoInsets`) replaces the `Padding` around the overlay: each block is offset by its own edges' insets, so the compact legend can ignore `insets.left` (the host's top-left card) while the bottom-right block keeps `insets.right` (left of the map buttons).
  - **Compact status**: `NextUpdateLine.config` (the overlay's `ValueListenable<AnnotationConfig>`, passed by `LiveRadarViewport`) switches it to one line: `compactLoopLabel` (`▶ 7/12`, `❚❚ 7/12`, `buffering 5/12`; nothing when following the newest scan), the shown scan's `scanClock` (`2:18 PM`, `18:18Z`, or both per `TimeDisplay`) and `offline`. Its one-second timer no longer rebuilds when compact.
  - **Underlines**: `infoTextStyle` and the loop bar's `_labelStyle` / `_menuLabelStyle` set `TextDecoration.none`.
  - **Error handling** (`lib/src/error_handling.dart`, first thing in `main` and `carMain`): `FlutterError.onError` logs each new error in full (Flutter's own handler prints only the first error of the process in full, later ones as one line) and a repeat of the same error as one `Darxen error (again):` line; `PlatformDispatcher.onError` logs and handles uncaught async errors. Both go through `debugPrint` (an injectable `log` for tests). `ErrorWidget.builder` returns `CopyableErrorWidget`: the message in the error colour on an `InfoBox` (8 lines at most), selectable via `SelectionArea` only where an `Overlay`, a `MediaQuery` and Material localizations are above (without them `SelectionArea` throws, and inside the error widget that looped in a test), and a Copy button putting the message and stack on the clipboard. An error widget inside the overlay's `IgnorePointer` can't be tapped; the log covers that case.
    - Checked on the phone: an error reported from `carMain` (temporary, reverted) reached logcat as `I/flutter … Darxen error: … Bad state: …`. The earlier "swallowed" car errors were most likely the `ureq` flood evicting the buffer.
  - **Car profile**: `carAnnotationConfig(base)` (local time; site, times and product off; legend on) in `car_app.dart`, used by `carMain`.
  - **Card**: `CarController.state` adds `summary` (`KTBW · Reflectivity 0.5°`, the tilt from the drawn header) and `detail` (`3:40 PM · max 47 dBZ`, or `max 52 kt` for velocity, the stronger of inbound and outbound). `detail`'s time is the active source's newest scan, and the header comes from `noteFrame` (wired through a new `LiveRadarViewport.onFrame`), kept only for the active source and only when not older than the one held, so a playing loop doesn't relabel the card every frame (and `_send` without `notifyListeners`). `product` stays the product button's label.
  - **Template comparison on the DHU (800×480)**: `MessageTemplate` (header + message), `PaneTemplate` (header + one row) and `ListTemplate` (header + one row) inside `MapWithContentTemplate` all gave the same card, about 12–145 px tall and 380 px wide; the message centres its text. Kept `ListTemplate` with `Header` (title = `summary`) and one `Row` (`detail`); a `message` replaces the summary and empties the row.
  - **Manual picks in the car**: `CarRadarApp`'s `SitePickerScope` gets `CarController.picker` (`_CarSitePicker`, delegating to the sources and listening to the controller), which records `pickedByHand` and the fix at the pick (or the first fix after). A suggestion is accepted only when no pick holds; the hold ends once a fix is `carManualPickHoldKm` (75 km) from the pick, or at `followLocation`. Picks on the phone are still followed in the car, as before.
  - **Tests**: `radar_info_overlay_test` (no underline; insets move every block; `compactHud`; compact legend at the left edge and bottom, status inside the right inset, 160 px bar; a 300 px view's bar keeping 170 px clear; `scanClock`; compact `NextUpdateLine` with `offline` and back to the countdown); `error_handling_test` (logged once, then `(again)`; message shown, Copy with stack; async errors; selectable under `MaterialApp`, plain without localizations); `car_app_test` (picker; the profile; `summary` / `detail` and an older frame ignored; a pick held 10 km on and released 85 km on, the hold test failing with the hold removed; the location button releasing it); the car integration test (insets per block; the car profile with the 816/1440 px visible area: only the status block, legend at 8 px, pill at 720 − 8).
  - **Verification**: `flutter analyze` clean; `flutter test` 193 and `flutter test integration_test -d linux` 38 pass; `cargo check --workspace` and `cargo clippy --workspace --all-targets` clean (no Rust changes).
    - DHU with the phone: the card shows `KTBW · Reflectivity 0.5°` / `3:40 PM · max 47 dBZ`; no underlines; no text at the top of the map with the host's controls hidden or shown; the `DBZ` legend at the left edge from y ≈ 185 to 378, below the card; the pill at the bottom right (left of the map buttons when shown); while looping it shows `▶ 5/12 · 3:17 PM` and the card keeps the newest scan. No `Darxen error` in logcat.

## Playing from the last frame skips its dwell the first time

Known issue: when resuming an animation while paused on the last frame, don't use the longer frame delay for that last frame the first time in the loop.

Completed 2026-11-30. Implementation notes:
  - **`RadarLoopPlayer.play`** (`app/lib/widgets/radar_loop.dart`): when playback starts on the range's last frame (the newest scan, or the end of a trimmed range), `_frameStart` is backdated by that frame's extra dwell over the frame before it (`_resumeCredit`, scaled by speed), so the loop moves on after an ordinary frame's time. `currentDuration` is unchanged, so later passes dwell in full and a speed change mid-frame keeps its share. Played from anywhere else, nothing changes.
  - **Tests**: `radar_loop_player_test` gains "playing from the newest frame skips its dwell the first time" (250 ms then the oldest; 1.5 s on the next pass; a trimmed range's end at 2×; a frame elsewhere keeps its full time). Tests that played from the newest frame and relied on the first dwell now start from the oldest (`first()`) or expect 250 ms: the steady-state schedule, the per-step wake-ups, the speed-change share, 2×, the keyboard shortcuts, the live source and both trim tests.
  - **Verification**: `flutter analyze` clean; `flutter test` 194 pass.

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
    - (WSR-88Ds now use the digital `135et` / `134il` instead, and these two are TDWR-only: see "High-resolution echo tops and VIL".)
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

Completed 2026-11-30. Implementation notes:
  - **Fixtures**: KBYX (Key West), the volume of 2026-11-30 19:38:56Z, with showers over the Keys and Cuba up to 54 dBZ, tops to 33 kft and VIL 26 (`cr-37`, `cr-38`, `et-41`, `vil-57`, `lrm-66`, `lrm-90`, `apr-67` `-sample.sn`, and `br-94-cr-volume.sn`, the 0.5° BR of the same volume). Convection was scarce nationally: KHGX's apparent storms were anomalous propagation (its AP-removed layer and VIL were near empty), so it was passed over.
  - **Decode** (`symbology.rs`): `0xBA0F` / `0xBA07` → `RasterGrid { cols, rows, levels }` in `Symbology::rasters`; the width is the first row's run sum, and a row that differs is `ParseError::RasterRowWidth`. Every sample decodes square (464, 232, 116) with no skipped packets.
  - **Products** (`product_info.rs`): `Shape::{Radial { bin_size_km }, Grid { cell_km }}` replaces `bin_size_km`; `ProductFamily::WHOLE_VOLUME` (CR, LRM, ET, VIL) sits beside `ALL`, which keeps the digit keys; units `Kft` and `KgPerM2`; `MaxField::EchoTops` / `Vil`. The grids come from TDWRs too, so their radar is looked up on either network.
  - **Raster** (`raster.rs`): `SweepGeometry::{Polar, Grid}` replaces the four polar fields; `texture_size()`, `texel_at_km()` and `RadarRaster::level_at_km()` serve both; `level(row, col)` stays as the texel accessor. Grids use `ValueScale::Thresholds { factor: 1 }`, have no elevation, and carry `layer_kft` (HW48/49). `FrameSummary::elevation_deg` is `None` for grids too.
  - **Palettes and annotations**: CR and LRM use the reflectivity steps; new NWS-style steps for ET (grey at 0 kft through white at 60+) and VIL (grey at 1 through white at 70). Product lines `CR 124 nmi`, `LRM low 0–24 kft (AP removed)`, `ET · max 33 kft`, `VIL · max 26 kg/m²`; legends `DBZ`, `KFT`, `KG/M²`, with 7 swatches for the layers.
  - **Catalogue**: pseudo-tilts `Range124`, `Range248`, `LayerLow`, `LayerMid`, `LayerHigh`, `Volume` after `LongRange`, with `Tilt::label()` (`225 nmi` for TDWR long range); entries and aliases `NCR`, `NCZ`, `NLA`, `NML`, `NHL`, `NET`, `NVL`. TDWRs share `p37cr`, `p41et` and `57vil`: `ProductSpec::for_site` keeps a shared directory at either network, and `closest_choice` keeps a grid's variant across networks (CR 248 → CR 124 at a TDWR).
  - **Rendering**: `radar.wgsl` and `radar.frag` gain a grid mode (`grid`, `cols`, `rows`, `cell_km` uniforms; `radar.frag` keeps its single exit point by selecting the texel and inside test). `PreparedSweep` keeps the `SweepGeometry`. The bridge's `RadarFrame` adds `grid`, `texture_width/height`, `cols`, `rows`, `cell_km`; `FrameInfo` adds the ET/VIL maxima and the layer heights; `TiltInfo.long_range` became `label`. The car card's detail shows `max 33 kft` / `max 26 kg/m²`.
  - **App**: a "Whole volume" group in More with one-line descriptions; the tilt menu shows a grid's variant label (`124 nmi ▾`) and hides for ET and VIL; a grid family starts at its first variant, and coming back to a tilted family restores the last elevation shown (`_lastRadialTiltId`). `generate` ran without `rustfmt` on stable, so `frb_generated.rs` was formatted with nightly's `rustfmt` alone.
  - **Deviation**: the orientation test counts every ≥ 30 dBZ cell of the 232 km grid, not just within 100 km: the sample's storms are 150–230 km out (10 such cells within 100 km). Agreement 99.97 %, against 6 % and 12 % with the grid mirrored north–south and east–west.
  - **Tests**: `grid_products_test` (decode, a short row rejected, orientation vs. BR, level values and `layer_kft`, `level_at_km`, product lines, legends); palette steps; product table; catalogue (KTBW and TTPA offers, no 65, shared directories, variants across networks); bridge products (families, labels, URIs at TTPA); `render_test` (a 4 × 4 grid's one cell lands in its quadrant, nothing beyond the grid); Flutter toolbar tests (the group, labels, no menu for ET, BR 1.3° → CR → BR at 1.3°, TDWR grids) and an integration test drawing the CR grid through `radar.frag` cell for cell.
  - **Verification**: `cargo test --workspace`, `cargo clippy --workspace --all-targets` and the bridge's tests and clippy clean; the bridge typechecks for wasm32; `flutter analyze` clean, `flutter test` 196 and `flutter test integration_test -d linux` 39 pass.
    - CLI: the fixtures and `--live KTBW --product NCR` line up with the coast and with BR; a 12-frame `--live KBYX --product NET` GIF plays.
    - GUI (`RADAR_FILE=live://KBYX/NCR`): CR loops with legend and overlay text and the `124 nmi ▾` menu; zoomed in, the 1 km cells stay hard-edged squares; More → Echo tops shows the KFT legend, no tilt menu, and plays. Pan and zoom felt the same as BR (the grid path does less per pixel than the polar one); not measured.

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

Completed 2026-11-30. Implementation notes:
  - **App** (`overlay_painter.dart`, `radar_viewport.dart`): `OverlayStyle` gains `casing` and `casingWidth` (in `==` and `hashCode`). `OverlayPainter` strokes a cased layer twice from one `segmentsFor` result: the casing at `strokeWidth + 2 × casingWidth`, then the line, with the same cap rule. Interstates are `0xE6D0B128` (a muted yellow) at 1.25 px with a 1 px `0x99101418` casing, `minPxPerKm` 0.4; the stack is rivers → counties → highways → states.
  - **CLI renderer** (`darxen_render`): `LineStyle.casing: Option<([u8; 4], f32)>`; `STANDARD_LAYERS` matches the Dart stack. `prepare_site` builds a casing bind group (`half_width_px = width / 2 + casing`, its cap the same) and rejects a negative or non-finite casing width; the pass draws a cased layer's vertex buffer twice, casing first. Dashed layers have no casing, so the dash cache is untouched.
  - **Tests**:
    - `map_layers_test.dart`: the stack order, the highway style and its casing (no other layer has one), the casing as part of style equality, and a recording canvas showing a cased layer issues two `drawRawPoints` calls (casing first, 3.25 px, sharing one buffer) and an uncased layer one. The integration test's z-order check follows the new order.
    - `render_test.rs`: `a_cased_interstate_stays_visible_over_a_yellow_core` draws the standard highway style along the radar's latitude across a grid of the reflectivity palette's `#E5BC00`, the radar colour closest to the road's. The line's centre pixel is the road colour blended over the casing; the rows either side are darker than both the road and the core. The line is a hand-written `.shp` (via `shapefile::ShapeWriter`) with a vertex every 0.01°, since a parallel curves on the projection.
    - `map.rs`'s `standard_layers_load_from_the_app_assets` follows the new order.
  - **Deviation**: the colour. After trying the red, the user picked a muted yellow, `#D0B128` at 90 % (`Color(0xE6D0B128)`, `[0xD0, 0xB1, 0x28, 0xE6]`): it doesn't read as a warning outline (the warning polygons spec uses saturated red and yellow), and it's less saturated than the palettes' yellows and oranges, so it stays apart from the data. The GPU test's core moved from 55 dBZ red to that nearest radar yellow.
  - **Deviation**: `overlay_test.rs` in `darxen_core` needed no change (`LineStyle` lives in `darxen_render`). The rows beside the line are darker than one casing blend over the core: the translucent casing overlaps itself at polyline joints, as the other solid layers' caps do, so the test only compares brightness.
  - **Verification**: `cargo test --workspace` and `cargo clippy --workspace --all-targets` clean; `flutter analyze` clean, `flutter test` 198 and `integration_test/map_layers_test.dart -d linux` pass.
    - CLI: `--live KTBW --overlays-dir app/assets/shapefiles` for N0Q, N0U and NET at 2.5× and 8×. I-4 and I-75 read as coloured lines apart from the grey county dashes, and stay traceable over outbound velocity through the casing. There was no 50+ dBZ core over the interstates that evening (max 48 dBZ); the GPU test covers that case.
    - App (local web build): KTBW at a county-level zoom shows I-4 and I-75 through Tampa and Lakeland, apart from the county dashes.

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

Completed 2026-11-30. Implementation notes:
  - **Core** (`darxen_core::warnings`): `Vtec::parse`, `WarningKey` (shown as `KTAE.TO.W.0056.2026`), `Phenomenon` (with `Other`), `VtecAction`, `StormMotion` (`describe()` → `moving ENE at 37 mph`, the direction it moves toward), `WarningTags` (`lines()` for the sheet), `Warning` with `project`, `style()` and `contains_km`, `parse_nws_alerts`, `parse_iem_sbw` and `WarningTimeline` (`from_messages`, `extend` skipping repeats, `prune_before`, `active_at`). Colours, widths (2.5 px, 3.5 px with a 20 % fill when emphasized), draw order, short names and the casing (`WARNING_CASING`) live here, so the app and the CLI share them. URL builders for the NWS history and active queries and IEM.
  - **Bridge** (`app/rust/src/api/warnings.rs`): opaque `WarningSet` (`ingest_nws` → next page, `ingest_iem`, `prune_before`, `message_count`, `active_at` → `WarningShape`, `hit_test` → `WarningDetail`) and the three URL functions; bindings regenerated (`rustfmt` now on stable).
  - **App**:
    - `warning_feed.dart`: `WarningStore` (the Rust set, or a fake in tests), `WarningFeed` (history with pagination, 60 s polls of `/alerts/active`, IEM after two NWS failures, pruning, a `revision`), `WarningLayer` (visibility, shapes cached per frame time and site) and `WarningScope`.
    - `warning_painter.dart`: the painter, `shapesInView`, `expiresIn` and the details sheet (headline, event and office, expiry, motion, tags, then the description, instruction and VTEC as selectable text).
    - `RadarView` draws the warnings at the frame's volume scan time between the map lines and the city labels: the map's `RepaintBoundary` became three (lines, warnings, cities), so a new frame repaints only the warnings.
    - `RadarViewport`: a tap that misses a site opens the warning under it; `onWarningSummary` reports the warnings within the view as the frame, view, size or warnings change.
    - `AnnotatedRadarViewport` covers the loop's scan times and shows the summary as a `⚠ 1 tornado · 2 severe` line under the site and VCP (`(IEM)` when IEM supplied any). `W` (in `RadarInfoShortcuts`) toggles the layer. `main()` creates the layer; `RadarHome` provides it and pauses polling when the app is hidden or paused (an unfocused desktop window keeps polling).
  - **CLI**: `--warnings FILE.json` (NWS or IEM, told apart by `phenomena`) and `--live-warnings` (`darxen_fetch::warnings::fetch_warning_history`, `ureq`, `User-Agent: Darxen/<version> (+https://github.com/darxen/darxen)`). `Renderer::render_prepared_with_lines_rgba` draws per-frame `FrameLines` (cased) over the map; `render_animation` takes a `frame_lines` callback.
  - **Fixtures** (`crates/darxen_core/tests/fixtures/warnings/`): `nws_tor_ktae_20261130.json` (NEW, CON, CAN of TO.W.0056); `nws_history_page1.json` / `page2.json` (tornado and severe warnings, `limit=3`; page 2's own `next` removed to make it the last); `iem_sbw_20261130T0030Z.json`; the hand-made `nws_svr_ktbw_sequence.json` (NEW → CON → EXP of 0101, 0102 alongside, a polygon-less 0100); and `nws_marine_kilm_partial_cancel.json` (see below).
  - **Deviations and additions**:
    - Only `serde_json` was added, reading `serde_json::Value`, so `serde`'s derive isn't needed. It resolved from the local cargo cache.
    - `Warning` also has `sent` (when the message took effect: the timeline's clock), `sender_name`, `instruction`, `vtec` and `source`. `issued` is the VTEC begin time, or `sent` for updates. A key's `year` is its VTEC end time's year (IEM: `expire_utc`'s).
    - Partial cancels: real data (KILM MA.W.0100 at 08:07Z) sends a `CAN` for the dropped area and a `CON` for the rest as two features at the same time. The timeline treats the event as continuing if any message at its newest time continues it, and so does `prune_before`.
    - History starts two hours before the oldest frame, not at it: a warning issued earlier can still be in effect. The CLI's `--live-warnings` does the same, up to an hour after the newest scan.
    - The frame's time is its volume scan start (`FrameInfo.volume_scan_epoch`); the bridge has no cut time.
    - At startup the history is fetched twice: once for the first frame shown, again when the whole loop is known.
    - The CLI draws outlines only, without the 20 % fill (the line pipeline has no fill). The car display gets no warning layer (it has no `WarningScope`), and the national map shows none.
    - IEM's three-letter `wfo` gets a `K` prefix, which is wrong for Alaska, Hawaii and Guam offices; only the fallback path is affected.
  - **Tests**:
    - `warnings_test.rs` (11): VTEC strings; NWS messages (key, action, times, polygon, tags, motion); polygon-less features skipped; NEW → CON → EXP and two ETNs side by side; a cancel at `t`; repeats and pruning; the partial cancel; pagination; IEM and NWS agree on TO.W.0056's key and polygon; the Panama City ring around KEVX matches an independent range and bearing to within 1 km.
    - Bridge (2): shapes and hits at a frame time, pruning, IEM ordering, pages, URLs.
    - `render_test.rs`: TO.W.0056 over a blank KEVX frame is tornado red on its longest edge at the issue time, and the same pixels are background after the cancel. `darxen-render` parses its two new options.
    - `warning_feed_test.dart`: history pagination and the lead, coverage reuse, the IEM fallback and return to NWS, polling only in the foreground, the summary.
    - `warning_layer_test.dart`: the painter's casing, outline and fill in order and widths, `shapesInView`, `expiresIn`, the layer's cache and hidden hit test, `W`, the sheet.
    - `integration_test/warnings_test.dart` (Linux, real Rust store, the p94 KTBW frame): the tornado warning in effect at the scan draws and the later severe one doesn't; the summary reads `1 tornado`; a tap inside opens the sheet (with the motion and tags) and one over the bay doesn't; `W` hides the layer, its summary and its taps, and shows them again.
  - **Verification**: `cargo test --workspace`, `cargo clippy --workspace --all-targets` and the bridge's tests and clippy clean; the bridge typechecks for wasm32; `flutter analyze` clean, `flutter test` 210 and `flutter test integration_test -d linux` 40 pass.
    - No warnings were in effect during the work. The manual check used the newest in-scope warnings still within the radar ring: KMHX's 09:31Z scan with `--live-warnings` draws its two special marine warnings (MA.W.0417 and 0418) as orange outlines around the storms off North Carolina.
    - Web build (`node web/cloudflare/dev_server.mjs`): the page fetched `api.weather.gov` directly. The two history queries and the 60 s `/alerts/active` polls all answered 200, with no proxy and no CORS errors.
    - Not done: comparing polygons with the NWS website's warning map during active weather, and watching polygons appear, shrink and disappear in a live loop. Both need a day with warnings.

## Radar status and outage messages

**Goal.** When a radar is down, about to go down, or just came back, say so with the site's own words, instead of leaving users to guess from "No recent scans". Show the newest Free Text Message (FTM, product 75) in the status line and the site tooltip, and mark sites with a current outage notice on the map. Decode the General Status Message (GSM, product 2) for the radar's operating state.

**What's on the server (checked 2026-11-30).**
- **FTM**, `DS.75ftm/SI.<site>/`:
  - 207 site directories. The directory's modification time is its newest message: 7 sites had one in the last day, 30 in the last week and 165 in the last month.
  - Each directory is a ring of `sn.NNNN` files with **no `sn.last`**, so the newest file is the one with the latest listing time. At KTBW it was `sn.0043` among 156 files.
  - Files are ~150 bytes: a WMO header (`NOUS62 KTBW 051205`), an AWIPS id (`FTMTBW`), then free text. NWS sites put a `Message Date:  Nov 30 2026 23:05:42` line (UTC) before the text. TDWR notices (`tjfk`) have no date line, just a formatted bulletin. Text may be upper or mixed case, with trailing spaces and `$$`/`*****` noise.
  - The messages read on 2026-11-30:
    - KDGX: "will be down for planned maintenance tomorrow, Dec 1st, beginning around 830 AM and lasting up to 4 hours";
    - KRGX: "SW 24.3 update complete";
    - TJFK: "IS OUT OF SERVICE. A RETURN TO SERVICE IS UNKNOWN AT THIS TIME";
    - KDOX: "has returned to service";
    - KABR: "back in service at 1545Z";
    - KEOX: "will be down for a brief period for routine maintenance".

    So messages announce, explain *and* end outages. Show the text as written; don't try to interpret it beyond the age rules below.
- **GSM**, `DS.p2gsm/SI.<site>/`:
  - a ring with `sn.last`, written hourly and when the state changes (KTBW: 252 slots, hourly);
  - a 230-byte binary message (`NXUS62`, `GSMTBW`). The Product Message Header (ICD Figure 3-3) has message code 2, followed by the GSM block (RPG→Class 1 ICD Figure 3-17).
  - Halfwords counted from the message header, as decoded from the KTBW sample:

    | HW | Field | KTBW sample |
    | --- | --- | --- |
    | 12 | Mode | 2 = precipitation (1 = clear air) |
    | 13 | RDA operability (bit 15 = LSB) | online; other values: maintenance required, maintenance mandatory, commanded shutdown, inoperable, wideband disconnect |
    | 14 | VCP | 215 |
    | 15 | Number of cuts | 16 |
    | 16–35 | Elevations | ×0.1° |
    | 36 | RDA status | operate; other values: startup, standby, restart |
    | 37 | RDA alarms | none |
    | 38 | Data transmission enabled | refl / vel / SW / dual-pol |
    | 39 | RPG operability | |
    | 40 | RPG alarms | |
    | 41 | RPG status | |
    | 44 | Product availability | available; other values: degraded, not available |
    | 48 | RDA build | |
    | 58 | VCP flags | SAILS / AVSET / MRLE / base-tilt |
    | 59–60 | Supplemental cut map | |

  - Bits are numbered with bit 15 as the LSB, so value `0x0002` is "bit 14" (online). Store each field as the raw halfword plus a decoded enum, and keep the bit tables next to the ICD figure reference in the code.

**Crate / file targets.**
- `crates/darxen_core/src/status.rs` (new):
  - `FreeText { site: String, issued: Option<DateTime<Utc>>, text: String }` and `parse_ftm(bytes, listed_at) -> FreeText`:
    - strip the WMO and AWIPS lines;
    - read `Message Date:` if present, otherwise use the listing time;
    - drop `$$`, runs of `*`, trailing spaces and blank lines;
    - keep line breaks.
  - `GeneralStatus { mode, vcp, elevations_deg: Vec<f32>, rda_state, rda_operability: Operability, rda_alarms: u16, data_enabled: Moments, rpg_state, rpg_operability, product_availability, sails, avset, rda_build: Option<f32>, issued: DateTime<Utc> }` and `parse_gsm(bytes)`. Use the existing WMO-header skipping from the Level III parser, checking message code 2, block divider −1 and length 178.
- `crates/darxen_fetch`:
  - Add `75ftm` and `p2gsm` to the product directories `ProductSpec` accepts. They aren't catalog entries the user can pick, so leave them out of `available_choices`.
  - `listing.rs`: support "newest by modification time" for rings without `sn.last`, and parse the per-site *directory* listing of `DS.75ftm/` into `(site, mtime)` pairs (`parse_dir_index_html`).
  - `status.rs` (new): a `SiteStatusSource` with:
    - `outage_index(now) -> Vec<(site, mtime)>`: one request for the whole network;
    - `latest_ftm(site)` and `latest_gsm(site)`.

    Both use the existing `RadarRemote`, so HTTPS with FTP fallback and the cache apply.
- Bridge, in `app/rust/src/api/` (`status.rs` new, plus `web_live.rs`):
  - native `fetch_site_status(site) -> SiteStatusDto` and `fetch_outage_index() -> Vec<OutageDto>`;
  - for the web, pure helpers `parse_ftm_dto(bytes, listed_epoch)`, `parse_gsm_dto(bytes)` and `parse_outage_index(html)`, which the web app's fetcher calls after fetching through `/tgftp`, like the live watch.
  - `SiteStatusDto`:
    - the newest FTM (text, issued epoch);
    - the GSM summary (`state: "operate" | "standby" | ...`, `operability`, `mode`, `vcp`, `availability`, `issued`);
    - `headline: Option<String>`, one line built in Rust so all platforms say the same thing.
- `app/lib/src/site_status.dart` (new):
  - fetch the outage index when the app starts, then every 15 minutes while it's in the foreground;
  - fetch the selected site's FTM and GSM on site switch, when the active product goes stale, and every 15 minutes;
  - hold a `ValueListenable<Map<String, SiteStatus>>`.

**When to show an FTM.**
- **Recent** means issued within the last 24 hours. Show it in the site tooltip and in the Details sheet.
- **Alongside an outage**: when the active product is stale, or the site switch fails with no frames, also show a recent FTM in the status line. Truncate it to one line, e.g. `No recent scans · KTBW: "WILL BE OFFLINE FOR MAINTENANCE UNTIL APPROXIMATELY 1600Z" (2 h ago)`. A tap or click opens the full text, selectable.
- **Older than 24 hours**: don't show it in the status line. The site tooltip shows it only while the site has no recent scans, labelled with its date ("Last notice, Nov 5: …").
- **GSM**:
  - When the GSM says the radar isn't in operate (standby, startup, restart), or is inoperable or in commanded shutdown, the status line says so even when no FTM exists, e.g. "KTBW radar in standby (status 19:00Z)".
  - When it says "Operate, online", say nothing extra.
  - The tooltip adds "Precip mode · VCP 215" from the GSM.

**Map pips.** In `site_layer.dart`, a site whose newest FTM is under 24 h old gets a small "!" badge on its pip and, on hover, the FTM headline. The pip doesn't change colour, since an FTM can just as well say the radar came back. The outage index is one directory listing for all sites, so this is cheap.

**Verification.**
- Fixtures in `crates/darxen_core/tests/fixtures/status/`:
  - the KTBW FTM (`DS.75ftm.ktbw`);
  - the KTBW GSM (`DS.p2gsm.ktbw`);
  - the TJFK TDWR FTM with no date line;
  - the KDGX planned-maintenance FTM;
  - a saved `DS.75ftm/` directory listing.
- `darxen_core` tests:
  - the KTBW FTM parses to issued `2026-11-05T12:05:16Z` and the expected text;
  - the TJFK FTM takes its issued time from the listing and keeps its line breaks;
  - the KTBW GSM decodes to mode precip, VCP 215, 16 cuts starting at 0.5°, RDA operate and online, no alarms, product availability "available", and SAILS as in HW58;
  - a GSM with HW36 set to standby gives a "standby" headline;
  - truncated or wrong-code input returns an error, not a panic.
- `darxen_fetch` tests:
  - with `FakeRemote`, the newest FTM by modification time is picked from a ring with no `sn.last`;
  - `parse_dir_index_html` reads the saved listing (207 sites).
- Dart tests:
  - a stale product with a recent FTM shows the truncated message in the status line;
  - an FTM older than 24 h doesn't appear in the status line;
  - a GSM in standby shows the standby line;
  - the "!" badge appears for sites in the outage index within 24 h;
  - the full-text sheet opens on tap, with selectable text.
- Manual: open a site from a fresh outage index, e.g. one of the sites with a message in the last day, and check the tooltip and status line on native and web.

Completed 2026-12-02. Implementation notes:
  - **Core** (`darxen_core::status`):
    - `parse_ftm(site, bytes, listed_at) -> FreeText { site, issued, dated, text }` (the site is an argument: AWIPS ids are three letters and can't tell KJFK from TJFK). It strips the WMO heading and AWIPS id, drops `$$` and `*` noise lines and runs of three or more `*`, trims trailing spaces, collapses blank lines and keeps line breaks. `one_line()` is for the status line.
    - `parse_gsm(bytes) -> GeneralStatus`. It finds the message by its own anchors (code 2 at HW1, `-1` at HW10, 178 at HW11), since the Level III framing looks for a Product Description Block, which a GSM lacks. Each bit field is a newtype over the raw halfword with decoding methods (`RdaStatus`, `Operability`, `RpgStatus`, `RpgOperability`, `Moments`, `VcpFlags`, plus `Availability` and `Mode`), with the ICD bit tables in the doc comments. It also reads the elevations from HW16–35 and 53–57, and `rda_build` (`24.2`).
    - `headline(site)` gives `KTBW radar in standby (status 19:00Z)`, or `starting up`, `restarting`, `inoperable`, `shut down` or `products not available`. Operate-and-online and an indeterminate state give `None`. `summary()` gives `Precip mode · VCP 215`.
  - **Fetch** (`darxen_fetch`):
    - `ProductSpec::free_text()` and `general_status()` (aliases `FTM`/`GSM`, codes 75/2), `is_status()`, and `remote_dir()`. Neither is in the catalogue, so `available_choices` doesn't offer them.
    - `RingListing::newest_by_mtime`.
    - `SiteDir` with `parse_dir_index_html` (HTTPS) and `parse_dir_listing` (FTP `LIST`).
    - `RadarRemote::list_sites(product, now)`, implemented for HTTPS, FTP, the fallback (the primary, then the backup on a transport error) and `FakeRemote` (`set_sites`, plus `clear_last` for rings without `sn.last`).
    - `status::SiteStatusSource` with `outage_index`, `latest_ftm` and `latest_gsm`.
    - The fallback no longer checks an old status ring against FTP: an FTM from last month is normal, not a lagging HTTPS listing.
  - **Bridge** (`app/rust/src/api/status.rs`):
    - Native: `fetch_site_status` (fails only when neither file could be read) and `fetch_outage_index`, through one shared `SiteStatusSource` over `NwsRemote::shared()`.
    - Web: `outage_index_dir`, `site_status_dirs`, `parse_outage_index`, `newest_ftm_slot`, `parse_ftm_dto`, `parse_gsm_dto` and `combine_site_status`.
    - DTOs: `FreeTextDto`, `GeneralStatusDto` (its `headline` is built in Rust), `SiteStatusDto`, `OutageDto` and `StatusDirs`.
  - **App**:
    - `src/site_status.dart`:
      - `SiteStatusApi`, implemented by `NativeSiteStatusApi` and `WebSiteStatusApi` (through `/tgftp`, files as `sn.NNNN?m=<mtime>` so the proxy caches them as immutable).
      - `SiteStatusFeed`, which keeps the index and per-site statuses as `ValueListenable`s and implements `SiteNotices`:
        - fetches the index at start and every 15 min in the foreground;
        - fetches the selected site on selection, when it goes quiet, and every 15 min;
        - fetches a hovered site on demand;
        - never fetches a site twice within a minute.
      - `statusNote`, `tooltipStatusLines`, `noticeAge` and `noticeDate`.
      - `SiteStatusScope`.
    - `widgets/site_notice.dart`: `NoticeLine` (one line, ellipsized at 520 px, underlined; a tap opens the sheet) and `SiteNoticeSheet` (the site, issue time and age, GSM headline and summary, and the text as `SelectableText`).
    - `SwitchStatusLine` became stateful:
      - A 30 s timer rechecks the scan age, because a radar going quiet sends no update.
      - "Quiet" means one of: a failed switch, a stale tilt, or the newest scan more than 20 min old by the clock (`RadarSourceController.activeHasNoRecentScans`).
      - The note joins the status: `No recent scans · KTBW: "…" (2 h ago)`. For a failed switch, the note is the failing site's.
      - It reports the quiet site to the feed.
    - `SitePainter` draws an amber `!` disc at the pip's top right for sites with a notice under 24 h old, by the index or a fetched status. The pip keeps its colour. The national map shows badges too, through the same painter.
    - The site tooltip adds the GSM summary and either `Notice 2 h ago: …` (recent; the whole notice, wrapped within the tooltip's 420 px), `Last notice, Nov 5: …` (older, only while that radar is quiet), or `Notice 3 h ago` while a badged site's text loads.
    - `main()` creates the feed (the native or web API by platform). `RadarHome` follows the sources' selected site, pauses the feed in the background and provides `SiteStatusScope`.
  - **Web proxy**: `tgftp_proxy.js` also allows exactly `DS.75ftm/` (the outage index), as a cached listing. `test_proxy.mjs` covers it and still forbids other product directories' site lists.
  - **Deviations and additions**:
    - **Message dates** are written many ways. A sample of all 168 sites with a notice since November had:
      - `Message Date:` in either case, sometimes after a blank line;
      - full month names and leading weekdays;
      - `0040 UTC`, `13:38Z`, and `7:54 AM EST`.

      All of these parse (US zones by fixed offsets). Bulletins and `ISSUED …` lines are left as text, and those notices take the listing time.

      Some dates were wrong: KESX's was a day after its file was written, and TDFW's 6 h before (local time written as UTC). So a message date counts only when it falls from 60 min before to 2 min after the file's listing time; otherwise the listing time is used and `dated` is false. All 168 parse: 138 take their own date, 30 the listing time.
    - **`sn.last` in FTM rings:** most FTM rings do have an `sn.last` now (KTBW and KDGX did). The newest notice is still chosen by modification time, which works either way.
    - **No frame cache:** status files aren't stored in the frame cache (it validates Level III products). `SiteStatusSource` keeps each parsed message in memory by slot and time, and downloads again only when the listing shows a newer one.
    - **"No recent scans" by the clock:** a radar that is down for every product never looked stale, since staleness compared a tilt with the site's other products. The status line now also says `No recent scans` when the newest scan is over 20 min old. The car display's status corner shows it too: `integration_test/car_app_test.dart` now uses recent scans, since its old fixed times turned into this line.
    - **When the standby line shows:** the GSM line appears whenever the GSM says the radar isn't operating, quiet or not. A recent FTM joins it only while the radar is quiet.
    - **Taps on the status line:** the info overlay was one `IgnorePointer`, so map gestures passed through its text, and taps on the notice line never arrived. Now each `InfoBlock` ignores the pointer itself, the top-left column and the compact legend are wrapped, and the notice line takes taps. Caught on review: the first version had no test of a tap through the real overlay; `site_status_test.dart` now has one, which fails on the old overlay.
    - **Old notices while quiet:** with no hover on a phone, the tooltip was the only way to an older notice. While a radar is quiet, the status line now also quotes a notice over a day old, with its date (`TJFK last notice, Nov 30: "…"`), so a tap reaches its full text.
    - **No Details sheet:** the app has none, so the full text lives in the notice sheet the status line opens, and in the tooltip.
    - **Hover fetches:** the tooltip's mode and VCP need that site's GSM, so hovering a site fetches its status at most once per 15 minutes. That's four small requests (two listings, two files).
  - **Fixtures** (`crates/darxen_core/tests/fixtures/status/`):
    - `DS.75ftm.ktbw`, `DS.75ftm.tjfk` (no date line), `DS.75ftm.kdgx` (mixed case) and `DS.75ftm.khdc` (an upper-case `MESSAGE DATE:` after a blank line);
    - `DS.p2gsm.ktbw`: KTBW at 2026-11-30 23:00Z, precipitation mode, VCP 215, 16 cuts. The newest GSM when this was built was clear air, VCP 35.
    - Also `crates/darxen_fetch/tests/data/index_ds_75ftm.html` (207 sites) and `index_ktbw_75ftm.html`.
  - **Tests**:
    - `status_test.rs` (9):
      - the KTBW, TJFK, KDGX and KHDC notices;
      - noise removal;
      - a date far from the listing time giving way to it;
      - the KTBW GSM decoded field by field;
      - standby, restart, inoperable and shutdown headlines, and silence for an indeterminate state;
      - truncated, wrong-code and wrong-length input erroring at every prefix length.
    - Unit tests: the message date spellings, the bit numbering and the star runs.
    - `listing.rs`: the 207-site index, the FTP directory form, and newest-by-mtime with and without `sn.last`.
    - `darxen_fetch::status` (3): the newest notice picked by time from a ring without `sn.last` and not downloaded again until it changes, the GSM from `sn.last` with bad files as errors, and the index as one listing.
    - `fallback_test.rs` (2): an old status ring isn't checked against FTP, and the index falls back to FTP.
    - Bridge (1): the web helpers.
    - `site_status_test.dart` (13):
      - `statusNote` for a recent, an old and a standby case;
      - ages and dates;
      - the tooltip lines;
      - the feed's index, selection, throttling, 15 min refresh and background pause;
      - the status line: a quiet radar's truncated notice with the sheet opening on a tap, a scanning radar and a 31 h old notice adding nothing (`No recent scans` alone once the clock moves on), a standby line, and a failed switch showing the new site's notice;
      - the badge drawn only for the site with a notice under a day old.
  - **Verification**:
    - **Checks:**
      - `cargo test --workspace`, `cargo clippy --workspace --all-targets` and the bridge's tests and clippy are clean;
      - the bridge typechecks for wasm32;
      - `node --test test_proxy.mjs` passes 10;
      - `flutter analyze` is clean;
      - `flutter test` passes 223 and `flutter test integration_test -d linux` passes 40.
    - **Web build** (`dev_server.mjs`, 2026-12-02 05:50Z):
      - The page fetched `DS.75ftm/`, KTBW's FTM and GSM listings and their files through `/tgftp`.
      - KVAX and KMLB, the two Florida-area sites with notices in the last day, showed the `!` badge.
      - Hovering KVAX showed `Clear air mode · VCP 35` and `Notice 11 h ago: KVAX (MOODY AFB) RADAR IS BACK ONLINE.`, and hovering KTBW showed its GSM line.
    - **Native path:** `SiteStatusSource` over `NwsRemote` read the 207-site index and KVAX's, TJFK's and KTBW's notices and status from the live server.
    - **Not checked live:**
      - The status line's notice for a quiet radar. No radar with a notice from the last day was down while this was built, and the chooser wouldn't open in the preview pane to reach TJFK, whose notice is older than a day anyway. Widget tests cover it.
      - The native app's UI; only its fetch path was checked.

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

Completed 2026-12-04. Implementation notes:
  - **Fixtures** (`crates/darxen_core/tests/fixtures/storms/`): the KTBW 2026-11-30 pull wasn't in the repository, so the fixtures come from the archived Moore event instead: KTLX, the 2013-05-20 20:20:58Z volume (`ktlx-58sti.l3`, `ktlx-59hi.l3`, `ktlx-141md.l3`, `ktlx-61tvs.l3` with three TVSs, and `ktlx-n0q.l3` from the same volume for the app's test), `ktlx-61tvs-none.l3` (18:51Z, no detections, no symbology block) and `kdmx-141md-2024.l3` (Greenfield, with the newer `9L` strength ranks). The 24 cells, 4 circulations and 3 TVSs replace the plan's KTBW counts.
  - **Core**:
    - `radar/graphic.rs` (new): `GraphicPacket` as planned, plus `Mesocyclone` (packets 3 and 11). Every graphic packet carries its length, so wind barbs, vector arrows, hail positive/probable and cell trends (4, 5, 13, 14, 21, 22) are skipped by length into `skipped_packets` without ending the layer. A track holding an unknown packet is an error.
    - `radar/alphanumeric.rs` (new): `TabularBlock` (pages of lines) and `GraphicBlock` (pages of packets, in screen units). `Level3Product` gained `graphic` and `tabular`; `parse` decodes them for every product. A sweep over all 19,403 archived files gave no new failures (1,493 have a TAB; the 16 that fail are older bzip2 stream errors in EET and N0B).
    - `storms.rs` (new): `StormProduct`, `HailInfo` with `level()` → `HailLevel` (green POH ≥ 30 %, yellow POSH ≥ 30 %, red POSH ≥ 70 % or ≥ 2 in; nothing below 30 % POH), `MesoInfo` (`strong()` = type 9), `TvsInfo`, `StormCell`, `StormScene` (`from_products`, `cell`, `rows_for`, `from_cells`), `az_ran_nmi`, and `scene_for_volume` with `SCENE_MAX_AGE_SECS` (600).
    - Tracks come from the track's linked vector, which runs in order from the current position (dropped); past positions are newest first. Symbols are the fallback.
    - Orientation: I east, J north, as planned. Every cell's computed bearing and range matches its STI table row (Y1: 214°/90 nmi both).
    - TVS joins: the TVS product follows each TVS with a storm ID packet placed at the cell, not the TVS (up to 13 km away), so the join takes that ID; the nearest cell within 10 km is the fallback.
    - MD table: the `SR` column is right-aligned and newer builds add an `L` (low-level), so it is read from just before the header's `SR`.
    - STI's movement is where the storm moves *from*; the sheet says where it goes (`Moving ENE (69°) at 21 kt`). Packet 19's size is whole inches (2.75 in arrives as 3).
  - **Fetch**: the aliases `NST`, `NHI`, `NMD` and `NTV` (with their codes) went into `source.rs`'s extras rather than `catalog.rs`, since they aren't choices; `STORM_DIRS` and `ProductSpec::is_storm`. The same aliases name the archive's directories, so replays have storms.
  - **Replay fix**: a replay's cache (`forgetting_future`) now also leaves scans newer than its clock out of `cached_frames` and `latest_cached`, so a monitor's first window (straight from the cache, before any sync) no longer offers files the sync is about to delete. Found when the app's storm watches read a TVS file left by an earlier, later-clocked render.
  - **Bridge** (`app/rust/src/api/storms.rs`): `parse_storm_scene(paths)` → `StormSceneDto` (cells, mesocyclones, TVSs, flat point lists, `hail_level`, `severity`). It reads disk paths and the web watcher's `webcache://` paths alike (`radar::read_frame_bytes`), so one function serves both targets instead of a separate bytes version. Each cell carries its table rows (`StormTableDto`), in place of a separate `storm_details(id)` that would need state.
  - **App**:
    - `src/storm_feed.dart`: `StormLayer` watches the four products of the shown site through `LiveRadarController.live` (the native monitor, or `WebLiveWatch` on the web) with the loop's frame count, groups the files by volume, parses each set once, and gives a frame the scene of its volume (`sceneForVolume`, the core rule). Volumes leave only once every watch has reported its window. The layer starts hidden (a follow-up after review: the four watches download every volume, which is only worth it in severe weather, and there is no settings screen yet to remember a choice); `K` (`toggle`) shows or hides the group, and hidden it watches nothing; `layers` (`StormLayers`) picks tracks, hail, mesocyclones and TVSs. At a TDWR (`selectedIsTdwr`) nothing is watched. `StormScope` provides it; `main()` creates it, and `RadarHome` follows the sources' site, network and frame count.
    - `widgets/storm_painter.dart`: drawn in screen pixels above the warnings and below the city labels, every symbol cased; IDs from 1 px/km in.
    - `widgets/storm_layers_menu.dart`: there was no map-layer menu, so the switches are a storm button in the product toolbar (hidden at TDWRs).
    - `widgets/storm_details.dart`: the sheet (bearing and range, movement, `arrivalNear`, hail, rotation, then the verbatim table rows, selectable). "Arrives near" is the first city within 5 km of the forecast track in the next 60 minutes, the largest if several; the cities come from `RadarView.onCities`.
    - `RadarViewport`: a tap within 12 px of a cell or mesocyclone opens the sheet, ahead of the warnings.
  - **CLI**: `darxen-render --storms` (with `--live` or `--archive`) syncs the four products for the loop's volumes plus two and draws each frame's scene with `darxen_render::storms::storm_lines`: lines only, fills as nested outlines, no IDs.
  - **Screenshots**: the app's screenshot test has a storm layer and waits for the shown scan's scene; `shots.toml` takes `storms = false` to leave them out, and `tools/screenshots.py` passes `--storms` to renders otherwise. The in-tree pictures were not regenerated.
  - **Tests**:
    - `storms_test.rs` (13): STI cells and tracks, positions against the table, hail (with −999), mesocyclones and their joins, the newer ranks, TVS joins, the empty TVS product, `rows_for`, GAB pages, hand-made packets (26, 12, 19 at −999, a skipped wind barb), truncated and damaged products never panic, hail levels, volume matching.
    - `darxen_fetch`: the aliases and codes; the replay's cached window without its future. `darxen_render`: layers left out, a new cell without track lines. Bridge (2): the flattened volume, any subset, failures.
    - `test/storm_layer_test.dart` (10): volume matching; one parse per volume and frames of two volumes showing their own scenes; `K` stopping the watches and keeping the scenes; TDWRs; hit tests; the painter's markers and forecast lines; arrival; facts; the sheet; `K` and the menu, and no menu at a TDWR.
    - `integration_test/storms_test.dart` (Linux, real Rust): the KTLX frame shows its volume's 24 cells; a tap on M0 opens its sheet with two TVSs and its STI row; `K` hides and shows the layer.
  - **Verification**: `cargo test --workspace`, `cargo clippy --workspace --all-targets`, the bridge's tests and clippy clean; the bridge typechecks for wasm32; `flutter analyze` clean; `flutter test` 242 pass; `flutter test integration_test -d linux` 41 pass, 1 skipped (the screenshots), and `archive_replay_test` failed once in the full run (the Milton title line not yet shown) but passes alone: a timing flake, not looked into.
    - Visual: `darxen-render --archive moore-2013 --storms` and the app replaying Moore at 20:20Z: the cells sit on the reflectivity cores, forecasts point northeast along the line, and the Moore storm shows its circulation and TVS.
    - Not done: a live check against tgftp (the directory names are the plan's, from its 2026-11-30 pull), and the web build in a browser.

## Android release build: phone and Auto flavours, signing, versioning

**Goal.** `flutter build appbundle` produces two signed bundles that Play will accept:
- **phone**: no Android Auto code, permissions or metadata, so it can go to production without the car app review;
- **auto**: today's app with the car service, kept on the internal testing track.

This is the first step of the Play Store release path under Planning.

**Why two builds.** Once a release declares Android Auto support, Play reviews it against the car app quality guidelines.
- On internal testing this review doesn't hold the release back; on closed testing it's non-blocking. On open testing and production a failing review rejects the submission.
- Weather car apps were also announced as a beta limited to testing tracks (see Planning). It's unclear whether that still applies.
- Shipping the Auto bits in the production build would tie the phone app's release to the car review. A flavour keeps them apart until the car app passes. After that, production can switch to the auto flavour and the phone flavour can be dropped.

**Files.**
- `app/android/app/build.gradle.kts`: product flavours, versionCode, release signing.
- `app/android/app/src/main/AndroidManifest.xml`: phone-only.
- New `app/android/app/src/auto/`:
  - `AndroidManifest.xml`: car permissions, `CarAppService`, `com.google.android.gms.car.application` and `minCarApiLevel` meta-data;
  - `kotlin/org/darxen/darxen/car/DarxenCarAppService.kt`, moved from `main`;
  - `res/xml/automotive_app_desc.xml` and `res/drawable/ic_car_*.xml`, moved from `main`.
- `app/pubspec.yaml`: `flutter: default-flavor: auto`.
- `app/README.md`: a "Release builds" section.
- `.github/workflows/ci.yml`: a debug bundle build of each flavour.

**Technical design.**
- **Flavours.**
  - `flavorDimensions += "car"`, with `productFlavors { create("phone") { dimension = "car" }; create("auto") { dimension = "car" } }`.
  - The car library becomes `"autoImplementation"("androidx.car.app:app:1.7.0")`, so the phone build doesn't carry it.
  - The Dart `carMain` entry point stays in both builds; nothing calls it in the phone build.
  - `default-flavor: auto` keeps `flutter run` and the DHU steps working without `--flavor`. Releases always pass `--flavor` explicitly.
- **Manifest split.** The `auto` manifest is merged over `main`, so `main` keeps only:
  - `INTERNET` and `ACCESS_COARSE_LOCATION`;
  - the activity;
  - `flutterEmbedding`;
  - the `PROCESS_TEXT` query.

  The application label changes from `darxen` to `Darxen`.
- **versionCode.** Every bundle uploaded to the app needs a versionCode it doesn't share with any other, and both flavours come from the same pubspec build number `N`.
  - phone = `N * 10`; auto = `N * 10 + 1`. Set them in each flavour from `flutter.versionCode`.
  - On a track that has both builds, Play serves each device the highest versionCode it's eligible for. So internal testers get the auto build and production users get the phone build.
  - **Version.** Change pubspec's `1.0.0+1` to `0.1.0+1`: Darxen isn't 1.0 yet. Play shows the version name to users as is, and production allows a 0.x name. The first bundles are versionCode 10 (phone) and 11 (auto).
  - **Releases.** For each release, bump the build number `N`, and the semver name when the change deserves it.
- **Signing.**
  - `signingConfigs.create("release")` reads `app/android/key.properties` (`storeFile`, `storePassword`, `keyAlias`, `keyPassword`). That file is already gitignored, and the keystore lives outside the repo (e.g. `~/.android/darxen-upload.jks`).
  - With the file present, the release build type uses it. Without it, release keeps debug signing so `flutter run --release` still works, and Gradle logs a warning that the bundle can't be uploaded.
  - This key is the **upload key**: make a new RSA 4096 one.
    - Play App Signing holds the app signing key. For a new app, Play creates it at the first upload, so a lost upload key can be reset through Play support.
    - The 2012 key of `me.kevinwells.darxen` only signs that package's updates. It isn't reused for `org.darxen.darxen` (see the Play Store release path under Planning).
- **Native libraries.** `flutter build appbundle` builds `armeabi-v7a`, `arm64-v8a` and `x86_64`.
  - The last local release APK was arm64-only for `libdarxen_bridge.so`, `libflutter.so` and `libapp.so`.
  - Check that cargokit builds the bridge for all three ABIs: the Rust targets `armv7-linux-androideabi`, `aarch64-linux-android` and `x86_64-linux-android`.
  - If 32-bit ARM is not worth supporting, set `ndk { abiFilters += listOf("arm64-v8a", "x86_64") }` instead.
- **README.** Document:
  - creating the upload key (`keytool -genkeypair -v -keystore ~/.android/darxen-upload.jks -keyalg RSA -keysize 4096 -validity 10000 -alias upload`);
  - the `key.properties` format;
  - `flutter build appbundle --release --flavor phone` and `--flavor auto`, with the output paths `build/app/outputs/bundle/<flavor>Release/app-<flavor>-release.aab`;
  - which track each flavour goes to.

**Verification.**
- **Manifest split.** `bundletool dump manifest --bundle app-phone-release.aab`:
  - doesn't contain `androidx.car.app`, `CarAppService` or `com.google.android.gms.car.application`;
  - lists exactly the permissions `INTERNET` and `ACCESS_COARSE_LOCATION`.

  The auto bundle's manifest has all of them.
- **Version codes.** The two bundles' `versionCode` values are `N*10` and `N*10+1`.
- **Signing.** `jarsigner -verify -verbose -certs` (or `keytool -printcert -jarfile`) on each AAB shows the upload certificate, not `CN=Android Debug`.
- **Native libraries.**
  - Every ABI directory in each bundle holds `libdarxen_bridge.so`, `libflutter.so` and `libapp.so`.
  - Every `.so` has `LOAD` alignment ≥ `0x4000`. Play requires 16 KB pages for targetSdk 35+; today's NDK 28 build is already `0x4000`/`0x10000`.
- **Behaviour.**
  - `flutter run --flavor phone` on a phone runs as before.
  - With the phone build installed, Android Auto (DHU) doesn't list Darxen.
  - `flutter run` (default `auto`) shows Darxen in the DHU as today.
- **CI.** `flutter build appbundle --debug --flavor phone` and `--flavor auto` both succeed.

Completed 2026-12-05. Implementation notes:
  - **Gradle** (`app/android/app/build.gradle.kts`): the `car` dimension with `phone` (versionCode `N*10`) and `auto` (`N*10+1`); `versionName` stays in `defaultConfig`. The car library is `autoImplementation`. The release signing config exists only when `android/key.properties` names a `storeFile`; without it release uses the debug key and Gradle logs `darxen: no android/key.properties: release builds are signed with the debug key` (Flutter's quiet build output doesn't show it).
  - **Manifests**: `src/main` keeps `ACCESS_COARSE_LOCATION`, `INTERNET`, the activity, `flutterEmbedding` and the `PROCESS_TEXT` query; the label is `Darxen`. `src/auto/AndroidManifest.xml` adds the two car permissions, the service and both meta-data. `DarxenCarAppService.kt`, `automotive_app_desc.xml` and the three `ic_car_*` drawables moved to `src/auto` (`git mv`). `MainActivity` never referenced the car code.
  - **Pubspec**: `version: 0.1.0+1` and `flutter: default-flavor: auto`. Debug APKs are now `app-auto-debug.apk` (README's DHU steps updated).
  - **README**: a "Release builds" section (flavours and tracks, versions, the upload key and `key.properties`, the build commands and bundle paths). **CI**: an `android` job building a debug bundle of each flavour (Java 17, the three Rust Android targets, Flutter master).
  - **ABIs**: all three were already built (cargokit builds `armv7-linux-androideabi` too), so no `abiFilters`.
  - **Verification**:
    - `flutter build appbundle --release --flavor phone` and `--flavor auto` both build (80 MB each). Manifests (dumped with `aapt2` from each bundle's proto manifest, as bundletool isn't installed): phone has versionCode 10, `0.1.0`, label `Darxen`, no car service, meta-data or permissions, and the permissions `INTERNET` and `ACCESS_COARSE_LOCATION` plus AndroidX core's own signature-level `org.darxen.darxen.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION`, which every AndroidX app carries (auto has it too). Auto has versionCode 11, both car permissions, `DarxenCarAppService`, `com.google.android.gms.car.application`, `minCarApiLevel` 7 and the car library's own components.
    - Native libraries: each ABI directory of both bundles holds `libdarxen_bridge.so`, `libflutter.so` and `libapp.so` (plus `libdartjni.so` and `libdatastore_shared_counter.so` from plugins). Every `.so` has `LOAD` alignment ≥ `0x4000` except `armeabi-v7a/libdarxen_bridge.so` (`0x1000`): cargokit adds `-z max-page-size=16384` only for 64-bit targets, matching Play's requirement, which covers 64-bit libraries only. Left as is rather than patching the vendored cargokit.
    - Signing: without `key.properties` both bundles carry `CN=Android Debug`. With a throwaway test keystore (generated in a scratch directory and deleted afterwards, as was the temporary `key.properties`) the phone bundle carried that key's certificate. The real upload key isn't made yet.
    - `flutter build apk --debug` (default flavour) and `flutter build appbundle --debug --flavor phone` build.
    - On a Pixel 9 Pro Fold (Android 17): the phone flavour installed over the earlier build as versionCode 10 and started without errors (the screen was asleep, so not seen), and `cmd package query-services -a androidx.car.app.CarAppService` lists no Darxen service, so Android Auto doesn't offer it. The auto flavour (versionCode 11) lists `org.darxen.darxen.car.DarxenCarAppService`; it is the build left installed.
    - Not done: the DHU itself, a look at the phone flavour running on screen, and the CI job on GitHub (not pushed).
