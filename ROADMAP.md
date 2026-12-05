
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
 * Android Auto: weather radar on the car display, safely and compliantly. Android Auto only lets third-party apps use approved categories and templates (the Car App Library), with a limited set of interactions and no custom drawing while the car is moving. So find out whether a radar map qualifies (e.g. under the weather or navigation/POI categories, or with a map template, or as a parked-only experience), and design within the driver-distraction rules: glanceable, auto-updating, no fiddly controls, nothing animated that demands attention. Depends on the Android build.
 * **Play Store release path.** Publish the phone app to production. Android Auto follows on testing tracks, then production once it passes the car review. This replaces the old "darxen android app build" line: the Android build exists and runs on phones and the DHU. Steps, in order:
   1. **Play Console setup.**
      - **Account type.** It's a personal account from 2012. The rule that needs 12 testers for 14 days in a closed test only applies to personal accounts created after 13 Nov 2023, so production access isn't gated. A closed test is still worth running.
      - **The app.** Create it as a new app, `org.darxen.darxen`. The package name is permanent once uploaded.
        - The 2012 app, `me.kevinwells.darxen` (last versionCode 11, version 0.4.2, signing key still held), isn't on the store any more: its listing returns 404.
        - Publishing the rewrite as an update to it would keep its history and reviews, but would also keep the personal package name forever and mean importing the 2012 key into Play App Signing (PEPK export).
        - Recommended (not yet confirmed): a new listing under the darxen.org name. Keep the old key safe; it's only needed if the old listing is ever touched again.
      - **Signing.** Enroll in Play App Signing, with the upload key from the release-build spec.
   2. **Release build.** The "Android release build: phone and Auto flavours, signing, versioning" spec in Ready to implement covers it.
      - **Target SDK.** It already targets API 36, which is required for new apps from 31 Aug 2026.
      - **16 KB pages.** Native libs are 16 KB-aligned.
   3. **Must-haves before testers.**
      - The license notices item below: an About/Licenses screen.
      - The frame-load error UX from Known issues.
      - A check of edge-to-edge insets and predictive back, both enforced at targetSdk 35+ (the toolbar and loop bar against the status and gesture bars).
      - A run on a small phone and on a tablet.
   4. **Policy forms.**
      - **Privacy policy URL** (required for every app): a `darxen.org/privacy` page. It should say:
        - location stays on the device and only picks the nearest radar; no request carries it today;
        - the app contacts tgftp.nws.noaa.gov, the darxen.org proxy and api.weather.gov;
        - there's no analytics, ads or account;
        - the proxy's host may log IP addresses.
      - **Data safety:** "no data collected or shared", because coarse location isn't sent off the device. Revisit when warning notifications poll `/alerts/active?point=`: that sends location to the NWS.
      - **Content rating:** the IARC questionnaire (no objectionable content).
      - **Target audience:** 13+, not designed for children.
      - **Ads:** none.
      - **App access:** no login.
      - **Government source:** Play's misrepresentation policy wants apps showing government information to name the source and say they aren't affiliated with it, in the store description. Reuse the THIRD-PARTY.md wording: "Data from the National Weather Service (weather.gov). Darxen is not affiliated with or endorsed by NOAA or the NWS."
   5. **Store listing.** Keep the text in the repo, in `fastlane/metadata/android/en-US/` layout, so it's reviewed like code and can be uploaded with `fastlane supply` later.
      - **Text:** title (30 chars), short description (80), full description (4000).
      - **Category:** Weather.
      - **Contact:** email and website.
      - **Graphics:** see the art assets item: a 512×512 icon, a 1024×500 feature graphic, 2–8 phone screenshots (≥1080 px on the short side, so the listing can be featured), and 7" and 10" tablet screenshots.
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
 * art assets: app icons (Android adaptive, iOS, desktop), Play Store feature graphic and screenshots. Today Android has the stock Flutter `ic_launcher.png` in each `mipmap-*`; `app/web/icons/` has the web set.
   - **Icon.**
     - A candidate image is at `../favicon.jpeg` (2048² radar-sweep art). Turn it into an adaptive icon: a foreground layer within the 66 dp safe zone over a dark background layer, plus a monochrome layer for Android 13 themed icons. Generate the mipmaps with `flutter_launcher_icons` or Android Studio's Image Asset tool.
     - The Play icon is a 512×512 32-bit PNG without its own rounding or shadow, since Play adds the mask.
     - Fine detail like the tick rings disappears at 48 dp, so check it at launcher size.
   - **Screenshots.**
     - Store phone and tablet screenshots come from the Android app, through the "Store screenshots from the Android app" spec in Ready to implement. The desktop `-app.png` and `darxen-render` pictures stay for the README and darxen.org.
     - Car (DHU) screenshots aren't part of a Play listing for Android Auto; only Automotive OS asks for them. Take them by hand with the DHU's `screenshot` command, for the README and darxen.org.
   - **Feature graphic.** 1024×500, no device frames. A wide crop of an archive render (Ian's eye, or Mayfield's hook) with the wordmark.
   - The unbounded frame history item can reuse the `ArchiveSource` for backfill.
 * darxen.org homepage: what Darxen is, screenshots, download links (Play Store, desktop builds), and the source link. Reuse the art assets.
 * open-source license notices in shipped builds (see `THIRD-PARTY.md`):
   - an About / Licenses screen in the app (`showLicensePage`), with the Noto Sans Mono OFL and the public-domain data credits added through `LicenseRegistry.addLicense`, and the Rust crate licenses generated by `cargo-about`;
   - `darxen-render --licenses`, since the binary embeds the font;
   - a `cargo-deny` license check in CI.
 * time-scaled playback for composite views (multiple sites, or several products from one site): a `FrameTiming` implementation where each frame's duration is proportional to the real gap between scans, with long gaps (outages, cadence changes) condensed to a frame or two. Single-site, single-product views stay on `UniformTiming`. Do this alongside compositing.
 * more animation export formats behind the `AnimationEncoder` trait: APNG (full colour), WebP, MP4 (via ffmpeg, for multi-day loops)
 * city names and radar site pips in CLI (`darxen-render`) output, reusing the app's label placement (sites before cities) and the bundled font from the metadata overlay
