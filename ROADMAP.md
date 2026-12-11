
# Ready to implement

These three are the cleanup before open testing (the Play release path, step 6). Do them in this order.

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

## "My location" map button: opt back in to location

**Goal.** Fix the Known issue: once a remembered radar opens, there's no way to turn location on again.
- "Use my location" is only on the first-run welcome card.
- `G` only recentres on a location the app already has.

Public testers who said no at first would be stuck. This spec replaces that Known issues line, removed in the same edit (as is the frame-load errors line, replaced by the first spec).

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

# Planning

## Known issues

Misc:
 * loading darxen.org for the first time shows a confusing blank screen before the map loads
 * site names (and other map labels) can render under the product selector toolbar when they're near the top of the map view. Treat the toolbar (and the other overlay corners) as keep-out regions in label placement, or inset the label area.

## New features

TODO:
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
      - The three specs in Ready to implement:
        - frame-load errors with copyable details;
        - back gesture and screen edges, which includes the small-phone and tablet runs, now on the emulator;
        - the "My location" button, so testers who said no to location can opt back in.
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
        - Before opening it: the three specs in Ready to implement (step 3).
        - Each release goes internal → open testing → production, promoting the same build each time.
      - **Production.** The *phone* flavour, starting with a staged rollout. Before switching, read the pre-launch report: Play's automatic crawl on real devices, with crashes, ANRs and accessibility findings.
   7. **Android Auto.**
      - **Opt in:** Play Console → Advanced settings → Form factors → Add form factor → Android Auto.
      - **Review rules by track:** the car quality review doesn't apply on internal testing, is non-blocking on closed testing, and blocks open testing and production.
      - **Weather category:** Android Authority reported in Dec 2024 that the weather category was a beta limited to testing tracks. Google's weather-app page no longer says so; check what the Console says when opting in.
      - **Production:** once the car app passes review and production is open to weather apps, ship the auto flavour to production and retire the phone flavour.
      - **Before submitting:** check against the car app quality guidelines (developer.android.com/docs/quality-guidelines/car-app-quality): driver distraction, and no `NAVIGATION_TEMPLATES` alongside `MAP_TEMPLATES`.
   8. **Later.** A CI release job: tag → both AABs → Gradle Play Publisher or `fastlane supply` to the internal track, with a Play service-account key stored as a GitHub secret.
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
