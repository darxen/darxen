
# Ready to implement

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

# Planning

## Known issues

Misc:
 * loading darxen.org for the first time shows a confusing blank screen before the map loads
 * when resuming an animation while paused on the last frame, don't use the longer frame delay for that last frame the first time in the loop.
 * frame load errors aren't copy/pastable, and the UX is rough. Show a short human-readable message (e.g. "Couldn't reach the radar server, showing cached data") with the technical details (error chain, URI, site/product, transport) behind a "Details" expander, as selectable text with a copy button.
 * site names (and other map labels) can render under the product selector toolbar when they're near the top of the map view. Treat the toolbar (and the other overlay corners) as keep-out regions in label placement, or inset the label area.
 * roads blend in with county lines. Give roads a distinct colour (orange or red) so the two layers read apart, and check the result against the radar palettes.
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
 * support for raster products
 * support for storm tracks
 * support for warning/watch polygons
 * support for displaying multiple products within a single viewport (side by side and quad layouts)
 * support for compositing multiple radar frames from nearby sites (including a nationwide collage view)
 * darxen android app build
 * Android Auto: weather radar on the car display, safely and compliantly. Android Auto only lets third-party apps use approved categories and templates (the Car App Library), with a limited set of interactions and no custom drawing while the car is moving. So find out whether a radar map qualifies (e.g. under the weather or navigation/POI categories, or with a map template, or as a parked-only experience), and design within the driver-distraction rules: glanceable, auto-updating, no fiddly controls, nothing animated that demands attention. Depends on the Android build.
 * art assets: app icons (Android adaptive, iOS, desktop), Play Store feature graphic and screenshots. Render real storms in-app for these, using notable events pulled from the Level III archive (NCEI / AWS), which shares the historical source with unbounded frame history.
 * darxen.org homepage: what Darxen is, screenshots, download links (Play Store, desktop builds), and the source link. Reuse the art assets.
 * time-scaled playback for composite views (multiple sites, or several products from one site): a `FrameTiming` implementation where each frame's duration is proportional to the real gap between scans, with long gaps (outages, cadence changes) condensed to a frame or two. Single-site, single-product views stay on `UniformTiming`. Do this alongside compositing.
 * more animation export formats behind the `AnimationEncoder` trait: APNG (full colour), WebP, MP4 (via ffmpeg, for multi-day loops)
 * city names and radar site pips in CLI (`darxen-render`) output, reusing the app's label placement (sites before cities) and the bundled font from the metadata overlay
