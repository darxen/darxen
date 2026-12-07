
# Ready to implement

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

# Planning

## Known issues

Misc:
 * loading darxen.org for the first time shows a confusing blank screen before the map loads
 * frame load errors aren't copy/pastable, and the UX is rough. Show a short human-readable message (e.g. "Couldn't reach the radar server, showing cached data") with the technical details (error chain, URI, site/product, transport) behind a "Details" expander, as selectable text with a copy button.
 * site names (and other map labels) can render under the product selector toolbar when they're near the top of the map view. Treat the toolbar (and the other overlay corners) as keep-out regions in label placement, or inset the label area.
 * Darxen's Android Auto app doesn't appear in a real car (tested with a Pioneer head unit), only on the Desktop Head Unit. Android Auto lists a templated Car App Library app only if it trusts how the app was installed: Play has to vouch for it, which means an account on the phone owns it in its Play library with a matching signing key. Android Auto's "Unknown sources" developer setting doesn't cover templated apps, and `adb install -i com.android.vending` doesn't help, because Android Auto reads the install's initiating package (`com.android.shell`), not the recorded installer. The DHU skips these checks. Fix: install through a Play internal testing track (see the Play Store item under New features).
 * once a remembered radar opens there's no way to opt back in to location: "Use my location" is only on the first-run welcome card, and `G` only recentres an existing fix. After saying no to the browser's prompt (the web asks once per load until the grant is permanent or refused), the user is stuck, and Firefox's site-permissions panel lists location only after the site has asked. Add a "My location" map button: with a fix it recentres (like `G`); without one it calls `request()` (opting back in) and shows the dot; when the browser has blocked the site it says so ("Location is blocked for this site; allow it from the address bar").

## New features

TODO:
 * archive viewing in the app: replaying past events is only a developer feature today (`--dart-define=DARXEN_ARCHIVE=…`, `darxen-archive fetch`). Give it a UI: an event browser (title, date, radars, a thumbnail from `docs/screenshots`), opening one replays it as live with the clock and speed controls, and a way back to live data. Bring back a label saying that what's shown is an archive, which was hidden on 2026-12-05 so store screenshots look like live data: it was the info box's last line, `Archive · Hurricane Ian landfall` (`archiveTag` in `app/lib/src/replay.dart`, removed with it). A browser could show it as a banner or chip instead. Events would need to be downloaded on demand (or a few bundled) rather than fetched by hand.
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
 * warning notifications: alert the user when a warning (tornado first; severe and flash flood opt-in) is issued for, or updated to cover, their location or a saved place. Decide it on the device, so no location leaves the phone: the worker fetches the national active warnings (`/alerts/active?event=Tornado%20Warning,…`, filtered by event type to keep it small, with no `point=` or `area=`) and tests the location against the polygons with the warning layer's own point-in-polygon. Android needs a periodic background worker for this; the web can only notify while a tab is open (Notifications API), unless we add a push service. Respect battery: poll only when the user opted in, and back off when there's no convective weather nearby. Don't replace official alerting: say so in the settings text, since Wireless Emergency Alerts and NOAA Weather Radio already do this. Android Auto: check whether the Car App Library's notification rules allow a heads-up for a tornado warning at the car's location. Depends on warning polygons, the location service and the settings screen.
 * precise location: ask for `ACCESS_FINE_LOCATION` alongside `ACCESS_COARSE_LOCATION`, so Android 12+'s prompt offers "Precise" or "Approximate" and the user picks. Approximate fixes can be off by a few kilometres, which makes the location dot's error circle large, and matters more for warning notifications. Keep working with an approximate-only grant. Geolocator's `LocationAccuracy` follows the grant; on the web the browser decides. No policy or data-safety change, since location stays on the device either way, but the policy's permission list already says "precise or approximate".
 * support for displaying multiple products within a single viewport (side by side and quad layouts)
 * support for compositing multiple radar frames from nearby sites (including a nationwide collage view)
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
      - The About screen and license notices: done (ROADMAPPED: "About screen and open-source license notices"). Checked on the phone; left: a look on the web.
      - The frame-load error UX from Known issues.
      - A check of edge-to-edge insets and predictive back, both enforced at targetSdk 35+ (the toolbar and loop bar against the status and gesture bars).
      - A run on a small phone and on a tablet.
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
      - **Contact:** email and website.
      - **Graphics:** the icon and feature graphic come from the "App icon and Play art" spec in Ready to implement (into `fastlane/metadata/android/en-US/images/`). Play wants a 512×512 icon, a 1024×500 feature graphic, 2–8 phone screenshots (≥1080 px on the short side, so the listing can be featured), and 7" and 10" tablet screenshots.
   6. **Tracks.**
      - **Internal testing.** The *auto* flavour, plus the phone flavour once it exists. Internal testing is the quickest way to get Darxen into a real car (Known issues).
      - **Closed testing.** The *phone* flavour, run for the 14 days if the account needs it.
      - **Production.** The *phone* flavour, starting with a staged rollout. Before switching, read the pre-launch report: Play's automatic crawl on real devices, with crashes, ANRs and accessibility findings.
   7. **Android Auto.**
      - **Opt in:** Play Console → Advanced settings → Form factors → Add form factor → Android Auto.
      - **Review rules by track:** the car quality review doesn't apply on internal testing, is non-blocking on closed testing, and blocks open testing and production.
      - **Weather category:** Android Authority reported in Dec 2024 that the weather category was a beta limited to testing tracks. Google's weather-app page no longer says so; check what the Console says when opting in.
      - **Production:** once the car app passes review and production is open to weather apps, ship the auto flavour to production and retire the phone flavour.
      - **Before submitting:** fix the virtual-display leak in Known issues, and check against the car app quality guidelines (developer.android.com/docs/quality-guidelines/car-app-quality): driver distraction, and no `NAVIGATION_TEMPLATES` alongside `MAP_TEMPLATES`.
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
