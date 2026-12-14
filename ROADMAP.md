
# Ready to implement

These three are the desktop release: Linux and Windows downloads that update themselves, with each update applied the next time Darxen starts. Do them in this order. macOS waits for an Apple Developer account (Planning: "Desktop distribution, later").

**Tools chosen.**
- **Flutter** builds the app folder (`flutter build linux|windows`) and nothing more. It has no installer and no updater.
- **[Velopack](https://docs.velopack.io)** does both.
  - Its `vpk` command line packs the built folder: an `.AppImage` on Linux, and on Windows a `Setup.exe` with a portable `.zip`. It also writes the update feed: `releases.<channel>.json` plus full and delta `.nupkg` packages.
  - Its Rust crate (`velopack`, 1.2.x) checks the feed, downloads in the background and applies a downloaded update on the next start. On Linux it replaces the AppImage in place.
  - It's MIT-licensed and fits `darxen_bridge`, which is already Rust.
- **GitHub Releases** on the public `darxen/darxen` repo stores every build and the feed: free, with no bandwidth bill. The app reads the feed through `https://github.com/darxen/darxen/releases/latest/download/`, which always points at the newest published release.
- **Signing:** none for now. Windows shows a SmartScreen "unknown publisher" warning on the first install, which the install notes explain. Updates don't trigger it again. Azure Artifact Signing ($9.99/month) or the Microsoft Store can come later.

**Versions.**
- The desktop version is `pubspec.yaml`'s version name, e.g. `0.1.1`, and each desktop release bumps it. Velopack needs a semantic version that grows with every release.
- The `+N` build number stays Play's (versionCodes N\*10 and N\*10+1), so one bump can serve both stores.
- The release tag is `v<name>`.

 * **Desktop builds: Windows for the first time, and a named, iconed Linux app**

   **Goal.**
   - `flutter build windows --release` gives a working Darxen, and CI keeps it building.
   - Both desktop builds call themselves "Darxen", with the Darxen icon on the window, the taskbar and the launcher.
   - Today only Linux has ever been built. `app/windows/` is untouched Flutter scaffolding ("darxen", "org.darxen"), and the Linux window has no icon (`art/README.md`: "Not yet: Linux").

   **Files.**
   - `app/windows/runner/Runner.rc`, `app/windows/runner/main.cpp`, `app/windows/CMakeLists.txt`;
   - `app/linux/runner/my_application.cc`, `app/linux/CMakeLists.txt`, a new `app/linux/packaging/`;
   - `tools/render-art.py`, `art/README.md`;
   - `crates/darxen_fetch` (any Windows path fixes);
   - `.github/workflows/ci.yml`;
   - `README.md`.

   **Technical design.**
   1. **Windows metadata.**
      - `Runner.rc`: CompanyName "Darxen", FileDescription "Darxen weather radar", ProductName "Darxen", LegalCopyright "Copyright (C) 2026 the Darxen contributors".
      - Window title "Darxen" (`main.cpp`).
      - The executable stays `darxen.exe` (`BINARY_NAME`). The icon is already rendered: `app/windows/runner/resources/app_icon.ico`.
   2. **Linux identity.**
      - Window title "Darxen" (`my_application.cc`, in both the header-bar and plain-title branches).
      - `render-art.py` gains `linux()`: a hicolor set at `app/linux/packaging/icons/hicolor/<size>x<size>/apps/org.darxen.darxen.png` for 16, 32, 48, 64, 128, 256 and 512. Use the same recipe as the Windows ICO: `small.svg` at 32 and below, otherwise the foreground with the middle 72 dp.
      - `app/linux/packaging/org.darxen.darxen.desktop`:
        - `Name=Darxen`, `GenericName=Weather Radar`, `Comment=Live NEXRAD weather radar`;
        - `Exec=darxen`, `Icon=org.darxen.darxen`;
        - `Categories=Utility;Science;Geography;`;
        - `StartupWMClass=org.darxen.darxen`.
      - `art/README.md`: replace "Not yet: Linux" with these rows. `render-art.py --check` (CI's art job) covers them.
      - Set the window icon from the 256 px PNG, installed next to the binary by `app/linux/CMakeLists.txt`'s `install()` into `data/`. A desktop session would show the hicolor icon anyway, but X11 window lists and a bare `flutter run` won't.
   3. **Windows correctness.** The Rust crates have only ever run on Linux and Android. Under `cargo test --workspace` on `windows-latest`, look for:
      - cache file names joined with `/` or containing `:`;
      - `tempfile`-dependent tests;
      - `darxen_render` tests, which need a GPU adapter. Skip them on Windows CI with a `cfg` gate or an env check if there's no adapter. Don't install a software Vulkan driver on Windows.

      The cache root is already `%LOCALAPPDATA%\darxen` (`default_cache_dir`). `geolocator` has a Windows implementation, so "My location" works there. Linux has none, so the welcome card's chooser stays the way in.
   4. **CI.** Add a `windows` job to `ci.yml`:
      - `windows-latest`, with `subosito/flutter-action` on master and `dtolnay/rust-toolchain`;
      - `Swatinem/rust-cache` on `app/rust`;
      - `cargo test --workspace`, then `flutter build windows --release` from `app/`.

      Add `flutter build linux --release` to an existing ubuntu job (the `flutter` job, after its tests). It needs the README's Linux packages: `clang cmake ninja-build pkg-config libgtk-3-dev`.
   5. **README.** The platforms badge and the requirements table gain Windows: Visual Studio 2022 with "Desktop development with C++", plus the Rust toolchain.

   **Verification.**
   - CI: the new `windows` job and the Linux release build pass.
   - On a Windows machine or VM:
     - `flutter run -d windows` shows the live radar for a chosen site, with loops, warnings, storm cells and the About page;
     - the taskbar and window show the Darxen icon and name;
     - the cache appears under `%LOCALAPPDATA%\darxen`.
   - On Linux: the window title is "Darxen" and the window has the icon.
   - `python3 tools/render-art.py --check` passes.

 * **Desktop releases: Velopack packages on GitHub Releases**

   **Goal.**
   - Pushing a tag `v<name>` builds the Linux AppImage and the Windows installer in CI and publishes them, with the update feed, as one GitHub release.
   - A user downloads `Darxen-linux.AppImage` or `Darxen-win-Setup.exe` from the release page and has a working Darxen.

   **Files.**
   - `.github/workflows/desktop-release.yml` (new);
   - `app/rust/Cargo.toml`, `app/rust/src/desktop.rs` (new);
   - `app/linux/runner/main.cc`, `app/windows/runner/main.cpp`;
   - `docs/releases/<version>.md` (new, one per release);
   - `README.md`, `app/README.md`;
   - `web/site/public/index.html`.

   **Technical design.**
   1. **Startup hook.** Velopack needs `VelopackApp::build().run()` before anything else in the process. On Windows the installer starts the exe with hook arguments, such as `--veloapp-install`, and expects it to exit quickly without opening a window.
      - In `darxen_bridge`, add `#[no_mangle] pub extern "C" fn darxen_desktop_startup()`, which calls `VelopackApp::build().run()`.
      - `velopack` is a dependency only under `[target.'cfg(any(target_os = "linux", target_os = "windows"))'.dependencies]`, so Android and web don't build it.
      - Call it first thing in `main()`, before the Flutter engine or a window exists:
        - **Linux** (`main.cc`): declare it `extern "C"` and call it. The runner already links the bridge (`rust_builder/linux/CMakeLists.txt`).
        - **Windows** (`main.cpp`): `LoadLibraryW(L"darxen_bridge.dll")` and `GetProcAddress`, since there the bridge is only a bundled DLL. If either fails, carry on without updates rather than refusing to start.
      - Check that it's a no-op under `flutter run` and in builds not installed by Velopack (no feed, no locator). If it isn't, catch the locator error inside `darxen_desktop_startup`.
   2. **Pack ID** `org.darxen.darxen`, title "Darxen". Velopack installs Windows per user at `%LOCALAPPDATA%\org.darxen.darxen`, which keeps it separate from the radar cache in `%LOCALAPPDATA%\darxen`, so uninstalling doesn't touch the cache folder. Channels are Velopack's defaults: `linux` and `win`.
   3. **Workflow** `desktop-release.yml`:
      - **Triggers:**
        - `push: tags: ['v*']`;
        - `workflow_dispatch` with `publish: false`, which uploads the packages as workflow artifacts only. Use it to dry-run before the first tag.
      - **Check job:**
        - the tag equals `v` + pubspec's version name;
        - `docs/releases/<name>.md` exists.
      - **Build jobs,** one each on `ubuntu-22.04` and `windows-latest`. Use 22.04 for an older glibc (2.35), so the AppImage runs on more distros. Each job:
        1. Flutter master, Rust, and the .NET SDK, then pin `vpk`: `dotnet tool install -g vpk --version <pinned>`.
        2. Run `flutter build <os> --release --dart-define=DARXEN_COMMIT=$(git rev-parse --short HEAD)`.
        3. Run `vpk download github --repoUrl https://github.com/darxen/darxen --channel <ch>` to fetch the previous release, so `vpk pack` can make a delta.
        4. Pack:
           ```
           vpk pack --packId org.darxen.darxen --packTitle Darxen --packVersion <name>
             --packDir <bundle dir> --mainExe darxen[.exe] --channel <ch>
             --releaseNotes docs/releases/<name>.md
           ```
           Linux also takes `--icon` (the 256 px PNG) and `--categories Utility`. Windows takes `--icon app/windows/runner/resources/app_icon.ico`.
        5. Run `vpk upload github --repoUrl … --token ${{ secrets.GITHUB_TOKEN }} --tag v<name> --releaseName "Darxen <name>" --merge`. Both jobs upload into one draft release.
      - **Publish job:** after both build jobs succeed, `gh release edit v<name> --draft=false --notes-file docs/releases/<name>.md`. A failed build leaves a draft and nothing goes out.
      - Check every `vpk` flag against `vpk pack -h` / `vpk upload github -h` for the pinned version. The flags above come from the 1.x docs.
      - The workflow needs `permissions: contents: write`.
   4. **Release notes** in `docs/releases/<name>.md`: plain text of a few lines, written like the Play changelogs. Velopack puts them in the feed (spec 3 shows them), and the GitHub release shows the same text.
   5. **Install notes.** `README.md` gets an "Install" section:
      - **Linux:** download the AppImage, `chmod +x`, run it. Keep it somewhere you can write to (e.g. `~/Applications`), so updates can replace it without a password. Older distros may need `libfuse2`.
      - **Windows:** run `Setup.exe`. If SmartScreen warns about an unknown publisher, choose "More info" then "Run anyway". It installs for your user only, adds a Start menu entry, and uninstalls from Settings → Apps.

      darxen.org's home page links to `https://github.com/darxen/darxen/releases/latest`, a step towards the Planning homepage item. `app/README.md` gets a "Releasing the desktop app" section: bump the name, write the notes, tag, push, watch the workflow.

   **Verification.**
   - A `workflow_dispatch` dry run produces `Darxen-linux.AppImage`, `Darxen-win-Setup.exe`, `Darxen-win-Portable.zip`, `releases.linux.json`, `releases.win.json` and the `.nupkg` files as artifacts.
   - **Linux** (Arch, and one older distro if handy, e.g. an Ubuntu 22.04 VM): the AppImage starts, shows "Darxen" with its icon, fetches live radar, and its About page shows the version and commit.
   - **Windows:**
     - Setup installs without admin and adds a Start menu entry;
     - the app runs and shows live radar;
     - uninstalling from Settings removes `%LOCALAPPDATA%\org.darxen.darxen` and leaves `%LOCALAPPDATA%\darxen` alone.
   - `flutter run -d linux` still starts normally, with the hook doing nothing.
   - The first real tag (`v0.1.1`) publishes one release with both platforms' files.

 * **Desktop updates: download in the background, apply on the next start**

   **Goal.**
   - An installed desktop Darxen finds a new release by itself and downloads it quietly.
   - It says once that the update is ready, and starts the new version next time.
   - Nothing blocks, interrupts a loop or restarts the app unasked. "Restart now" is there for anyone who wants it.

   **Files.**
   - `app/rust/src/api/update.rs` (new);
   - `app/lib/src/updates.dart` (new);
   - `app/lib/widgets/about_page.dart`;
   - `app/lib/main.dart` (wiring);
   - `docs/store/privacy-policy.md` and `web/site/public/privacy.html`;
   - tests.

   **Technical design.**
   1. **Rust API** (`api/update.rs`). Desktop only: stubs that report `Unavailable` elsewhere, so the Dart side has no platform branches.
      - `update_status() -> UpdateStatus`. The variants are `Unavailable` (not a Velopack install, e.g. `flutter run`), `Idle { current }`, `Checking`, `Downloading { version, percent }`, `Ready { version, notes }` and `Failed { message }`.
      - `check_and_download()` runs on a background thread:
        - `UpdateManager::new(HttpSource::new("https://github.com/darxen/darxen/releases/latest/download"), None, None)`, then `check_for_updates()`, then `download_updates(…, progress)`.
        - If GitHub's `latest/download` redirect doesn't serve the feed and packages, use Velopack's GitHub source instead, if the crate has one.
        - Reuse `UpdateManager::get_update_pending_restart()` at start, so an update downloaded last session shows as `Ready` right away.
      - `restart_to_update()` calls `apply_updates_and_restart`.
      - Progress and status reach Dart through a `StreamSink<UpdateStatus>`, as `LiveUpdate` does.
   2. **Apply on next start.** `VelopackApp`'s `set_auto_apply_on_startup` is on by default. The startup hook (spec 2) applies a downloaded update and restarts into the new version before the window shows. Nothing more is needed for the "next launch" behaviour.
   3. **Linux without write access.** If the directory holding `$APPIMAGE` isn't writable, don't download. Velopack would prompt for a password through `pkexec` at the next start, which is a surprise. Instead, `Ready` becomes `ManualDownload { version, url }`, linking to the release page.
   4. **Timing** (`UpdateController`, a `ChangeNotifier` in `updates.dart`):
      - the first check runs 60 s after start, so it never competes with the first radar load;
      - then every 12 hours while running;
      - no retry storm on failure: the next scheduled check is the retry.
      - The controller holds a typed `UpdatePolicy` (`enabled`, `firstCheckDelay`, `interval`), built per platform from the startup profile. Android, the car and web get `UpdatePolicy.none`.
   5. **UI.**
      - **When an update is ready:** one SnackBar, once per version: "Darxen <version> is ready. It starts next time you open Darxen." with a "Restart now" action.
      - **About page, "Updates" section** (installed desktop builds only):
        - the current version;
        - the state in words: "Up to date (checked 2:14 PM)", "Downloading 0.1.2… 40%", "0.1.2 is ready: it starts next time", or the failure's short message;
        - the release notes, when ready;
        - "Check now", and "Restart now" when an update is ready;
        - a switch, "Check for updates automatically", saved as `v1.desktopUpdates` and on by default. Off stops the scheduled checks; "Check now" still works.
      - No modal dialogs. No badge on the main screen. Plain text, no glyphs.
   6. **Privacy.**
      - The check sends GitHub the user's IP address and Velopack's request: the channel, and the user agent with the version. No location and no identifiers.
      - Add a paragraph to `docs/store/privacy-policy.md` and `privacy.html` with a new "Last updated" date, as `web/site/README.md` requires: "The desktop app checks github.com for new versions…".
      - Play's data safety form is unaffected, since this is desktop only.

   **Tests.**
   - **Rust:** map Velopack's results and errors to `UpdateStatus`. Exercise `check_and_download` against a local feed folder written by `vpk pack` in a test fixture, using Velopack's file source, if the crate exposes one; otherwise cover it in the manual test below.
   - **Dart:** `UpdateController` with a fake bridge (fake clock):
     - the first check after 60 s;
     - one SnackBar per version;
     - "Check now" works with automatic checks off;
     - `ManualDownload` shows the link;
     - `UpdatePolicy.none` never checks.
   - **Widget:** the About page "Updates" section in each state.

   **Verification (end to end, both OSes).**
   1. Install `v0.1.1` from its release.
   2. Publish `v0.1.2`.
   3. Open `0.1.1`. About shows the download, then "ready", and the SnackBar appears once.
   4. Quit and reopen. About shows `0.1.2`, with no prompt in between.
   5. Repeat with "Restart now".
   6. Linux: put the AppImage in a root-owned directory and check you get the download link, not a password prompt.
   7. With the network off, check that a failed check shows its message and the next scheduled check retries.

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
 * **Desktop distribution, later.** After the three desktop specs in Ready to implement:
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
