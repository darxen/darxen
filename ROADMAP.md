
# Ready to implement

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
      - The About screen and license notices: the "About screen and open-source license notices" spec in Ready to implement.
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
 * **Art assets.** Today:
   - The web icons (`app/web/icons/`, `favicon.png`) already use the radar-sweep art from `../favicon.jpeg`.
   - Android (`mipmap-*/ic_launcher.png`), iOS, macOS and Windows still have Flutter's default icon.
   - Linux has none.

   The list for the artist:
   1. **App icon, as a vector master (SVG)** in three layers:
      - foreground: a 108 dp canvas, with what matters inside the central 66 dp circle, since launchers crop it to circles, squircles or rounded squares;
      - background: a plain fill or simple texture;
      - monochrome: a one-colour silhouette for Android 13+ themed icons.

      It must read at 48 dp, and at Android Auto's launcher size. The current art's tick rings and fine radar pixels turn to mush there, so the main design job is a bolder, simpler version.
   2. **Feature graphic**, 1024×500: the Play banner. Keep key detail away from the edges, because Play may overlay a play button or the app name, and use no device frames. For example, the wordmark over a wide `darxen-render` crop of a real storm (Ian's eye, Mayfield's hook) at any size we need.
   3. **Wordmark or logo:** "Darxen" in a chosen typeface, alone and beside the icon. It's reused in the feature graphic, the README header, darxen.org and the social images.
   4. **Notification icon:** a white-on-transparent 24 dp silhouette, because Android draws notification icons as a tinted mask. It's for warning notifications, so not needed yet, but it's easiest to get with the rest. It's usually the monochrome icon, simplified further.
   5. **Social preview images:** about 1200×630 (`og:image` for darxen.org) and 1280×640 (GitHub's social preview). Same recipe as the feature graphic.
   6. **Brand colour or palette:** the web manifest uses `#101418` for background and theme. It also sets the adaptive icon background and Android 12+'s launch screen.

   **What we make from those:**
   - from the master: the Android mipmaps and adaptive XML (`flutter_launcher_icons`, or Android Studio's Image Asset tool), the 512×512 Play icon (32-bit PNG, no own rounding or shadow, since Play applies the mask), the web and maskable icons, Windows `app_icon.ico`, the macOS and iOS icon sets (iOS: no transparency), and a Linux hicolor icon with a `.desktop` file;
   - Android 12+'s launch screen: the icon centred on the brand colour, which fits within the 160 dp circle of the 240 dp splash icon.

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
