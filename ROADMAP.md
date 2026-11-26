
# Ready to implement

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
 * (maybe) volume-only loop toggle: hide SAILS supplemental cuts for an evenly spaced loop (key, toolbar control, CLI `--no-sails`), with the frame count meaning visible frames. Decide after trying the SAILS labels.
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
