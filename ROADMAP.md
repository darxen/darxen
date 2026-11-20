
# Ready to implement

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



# Planning

## Known issues

Misc:
 * when resuming an animation while paused on the last frame, don't use the longer frame delay for that last frame the first time in the loop.

## New features

TODO:
 * unbounded frame history: database-backed archive beyond the 60-frame cache and the server's 251-slot ring, so long loops are possible (e.g. render a multi-day hurricane passage). Thin out or skip trivial clear-air / empty scans. Probably needs a historical source (NCEI / AWS Level III archive) for backfill. GUI: scale the loop window and scrub back to earlier storms.
 * favourite radar sites: star sites in the radar chooser, with a Favourites section above Recent, and favourites shown with a star on their map pips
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
 * time-scaled playback for composite views (multiple sites, or several products from one site): a `FrameTiming` implementation where each frame's duration is proportional to the real gap between scans, with long gaps (outages, cadence changes) condensed to a frame or two. Single-site, single-product views stay on `UniformTiming`. Do this alongside compositing.
 * more animation export formats behind the `AnimationEncoder` trait: APNG (full colour), WebP, MP4 (via ffmpeg, for multi-day loops)
 * city names and radar site pips in CLI (`darxen-render`) output, reusing the app's label placement (sites before cities) and the bundled font from the metadata overlay
