# darxen app

Flutter radar viewer (`org.darxen.darxen`). Rust code is bridged with
flutter_rust_bridge v2: `rust/` is the `darxen_bridge` crate (a member of the
repository's Cargo workspace), `lib/src/rust/` is generated.

```bash
# Regenerate bindings after changing rust/src/api/ (needs LLVM and clang; see
# the repository's README, "Bridge bindings")
../tools/bindgen.sh

# Run on the Linux desktop with a real product (defaults to a synthetic frame)
flutter run -d linux --dart-define=RADAR_FILE=$PWD/../crates/darxen_core/tests/fixtures/p94r0-sample.sn

# GPU render tests (exact pixel checks + real P94 product)
flutter test integration_test/radar_render_test.dart -d linux
```

## Web

The bridge compiles to WebAssembly (`wasm32-unknown-unknown`). Live data is
fetched by the browser (`lib/src/web_live_watch.dart`) from
`<origin>/tgftp/…`, the same-origin proxy in `web/cloudflare/` (tgftp sends
no CORS headers), and kept in the browser's CacheStorage. The bridge's WASM
threads need `SharedArrayBuffer`, so pages must be served cross-origin
isolated (`Cross-Origin-Opener-Policy: same-origin`,
`Cross-Origin-Embedder-Policy: require-corp`).

```bash
# Build app/build/web, with web/cloudflare/_headers (needs wasm-pack,
# wasm-bindgen-cli matching the locked wasm-bindgen, and nightly Rust with
# rust-src)
../tools/build-web.sh

# Serve the build locally as Pages would: _headers applied, /tgftp/* proxied
# to tgftp by the same code as the Pages Function. Open http://localhost:8788/
node ../web/cloudflare/dev_server.mjs

# Or with Wrangler (closer to the edge; downloads Wrangler)
(cd ../web/cloudflare && npx wrangler pages dev)

# Or flutter run against the deployed proxy
flutter_rust_bridge_codegen build-web
flutter run -d chrome \
  --web-header=Cross-Origin-Opener-Policy=same-origin \
  --web-header=Cross-Origin-Embedder-Policy=require-corp \
  --dart-define=DARXEN_HTTPS_BASE=https://app.darxen.org/tgftp

# Proxy unit tests
node ../web/cloudflare/test_proxy.mjs
```

### Deploying app.darxen.org

`web/cloudflare/wrangler.toml` is the Pages project (`darxen-app`); its output
directory is `app/build/web` and its Functions are `web/cloudflare/functions/`
(`/tgftp/*`). Wrangler reads `functions/` from where it runs, so deploy from
there:

```bash
../tools/build-web.sh
(cd ../web/cloudflare && npx wrangler pages deploy)
```

With Cloudflare's git integration, set the project's root directory to
`web/cloudflare`, the build command to `../../tools/build-web.sh` (the build
image needs Flutter, Rust nightly, wasm-pack and wasm-bindgen-cli) and the
output directory to `../../app/build/web`. Attach `app.darxen.org` as a
custom domain: the proxy's edge cache (`caches.default`) only takes effect on
a custom domain, not on `*.pages.dev`. `UPSTREAM_BASE_URL` (in
`wrangler.toml` or the dashboard) points `/tgftp/*` at another server with
tgftp's layout, such as `darxend`.

## Android emulator

An x86_64 emulator with KVM runs the app at full speed. Use a Google Play
image: Android Auto (see below) only updates from Play.

```bash
# Once: the emulator, a Play image and an AVD
sdkmanager "emulator" "system-images;android-36;google_apis_playstore;x86_64"
avdmanager create avd -n darxen-api36 -d pixel_8 \
  -k "system-images;android-36;google_apis_playstore;x86_64"

# Boot it (detached, so it outlives the shell)
setsid -f emulator -avd darxen-api36 -gpu host -no-snapshot

# Build and install (`auto` is the default flavour)
flutter build apk --debug --target-platform android-x64
adb -s emulator-5554 install -r build/app/outputs/flutter-apk/app-auto-debug.apk
```

`emulator -accel-check` says whether KVM is usable. The window stays blank
for several seconds while the guest starts. In
`~/.android/avd/darxen-api36.avd/config.ini`, check
`PlayStore.enabled=yes`, `hw.gpu.enabled=yes`, a `hw.ramSize` of 4G or so,
and no `disk.dataPartition.path=<temp>` line (that line throws away the
data partition, sign-ins included, on every boot).

If `sdkmanager` stalls or drops the system image download, fetch the zip
with `curl -C -` (rerun it until it finishes). Its URL, size and SHA-1 are
in
`https://dl.google.com/android/repository/sys-img/google_apis_playstore/sys-img2-4.xml`.
Unzip it into `$ANDROID_HOME/system-images/android-36/google_apis_playstore/`
(it holds an `x86_64/` folder).

"Use my location" didn't find a position on the emulator, even after
`adb emu geo fix <lon> <lat>`; use **Choose a radar** there.

## Links

`https://app.darxen.org/KTLX/N0Q` opens in the Android app, if it's
installed. Android checks on install and on update that the site vouches for
the app: `web/cloudflare/assetlinks.json`, which `tools/build-web.sh` puts at
`/.well-known/assetlinks.json`, lists the certificates of the builds that may
take the links, in this order:

- **Play's three**, for installs from Play: `deployment_cert.der` (up to
  Android 16), then `hybrid_classical_cert.der` and `hybrid_pqc_cert.der`
  (Android 17 on). Download `certificates.zip` from Play Console's app
  signing page: its fingerprint buttons leave out the first one.
- **The upload key's**, for release builds installed from here.

`openssl x509 -inform DER -in <file> -noout -fingerprint -sha256` prints a
certificate's fingerprint.

Deploy the web app before releasing an app build that needs a change there.
Debug builds aren't listed; to have one take the links on an emulator:

```bash
adb -s emulator-5554 shell pm set-app-links-user-selection \
  --user 0 --package org.darxen.darxen true app.darxen.org
adb -s emulator-5554 shell am start -a android.intent.action.VIEW \
  -c android.intent.category.BROWSABLE -d https://app.darxen.org/KTLX/N0Q
```

`pm get-app-links org.darxen.darxen` shows what Android made of the site
(`verified`, or an error code), and `pm verify-app-links --re-verify
org.darxen.darxen` has it look again.

## Android Auto

On Android Auto, Darxen is a weather app (`androidx.car.app.category.WEATHER`,
`MapWithContentTemplate`), in the `auto` build flavour only (see Release
builds). `android/app/src/auto/.../car/DarxenCarAppService.kt` starts a
second Flutter engine on the `carMain` entry point (`lib/src/car_app.dart`)
and renders it straight onto the car's surface: the phone's radar, map and
overlay, without its toolbar and loop bar. The host draws the controls (an
action strip with product and loop buttons; location, zoom and pan on the
map) and forwards its touchpad, rotary and touch input over the
`org.darxen.darxen/car` channel. The radar follows the driver: with location
granted on the phone, a radar more than 50 km nearer is switched to. With
no radar remembered and no location permission, the car asks the driver to
open Darxen on the phone, and looks again every 2 seconds and whenever its
screen comes back: the two engines share preferences, but not listeners.

Testing with Google's Desktop Head Unit (DHU) and a phone on USB:

```bash
# Once: the DHU (SDK package extras;google;auto). It needs libc++: the
# system's (`pacman -S libc++` on Arch), or the NDK's on LD_LIBRARY_PATH.
sdkmanager "extras;google;auto"

# Build and install (arm64 phones; `auto` is the default flavour)
flutter build apk --debug --target-platform android-arm64
adb install -r build/app/outputs/flutter-apk/app-auto-debug.apk
```

On the phone, once: open Android Auto's settings (Settings → Connected
devices → Connection preferences → Android Auto), tap **Version** ten times
to enable developer mode, then in the ⋮ menu → **Developer settings** turn
on **Unknown sources** (sideloaded apps are hidden otherwise) and choose
**Start head unit server**. Then:

```bash
adb forward tcp:5277 tcp:5277
LD_LIBRARY_PATH=$ANDROID_HOME/ndk/28.2.13676358/toolchains/llvm/prebuilt/linux-x86_64/lib \
  $ANDROID_HOME/extras/google/auto/desktop-head-unit
```

Darxen is in the DHU's app launcher. `-c $ANDROID_HOME/extras/google/auto/config/rotary.ini`
(or `touchpad.ini`) tries the other input modes. The weather category is in
beta: Play distributes such apps on testing tracks only, and a sideloaded
build needs **Unknown sources** in a real car too.

## Release builds

Android has two flavours of the same app (`org.darxen.darxen`):

* **phone**: no Android Auto code, permissions or meta-data. It goes to
  production without the car app quality review.
* **auto**: the phone app plus the car service. It stays on the internal
  testing track: Play reviews any release that declares Android Auto against
  the car app quality guidelines, and rejects one that fails on open testing
  or production. Once the car app passes, production can switch to `auto` and
  `phone` can go.

`auto` is the default, so `flutter run` and the DHU steps above need no
`--flavor`. Releases always pass it.

**Versions.** `pubspec.yaml`'s `version: <name>+N` gives both: phone has
versionCode `N*10`, auto `N*10+1`, so each upload has its own and a track
with both serves the auto build to the testers who get it. For each release,
bump `N` (and the name when the change deserves it).

**Upload key.** Play App Signing holds the app signing key; the bundles are
signed with an upload key, which Play support can reset if it is lost. Once:

```bash
keytool -genkeypair -v -keystore ~/.android/darxen-upload.jks \
  -keyalg RSA -keysize 4096 -validity 10000 -alias upload
```

and `android/key.properties` (gitignored):

```properties
storeFile=/home/you/.android/darxen-upload.jks
storePassword=…
keyAlias=upload
keyPassword=…
```

Without it, release builds are signed with the debug key (so
`flutter run --release` works) and Gradle warns that they can't be uploaded.

```bash
flutter build appbundle --release --flavor phone \
  --dart-define=DARXEN_COMMIT=$(git rev-parse --short HEAD)
flutter build appbundle --release --flavor auto \
  --dart-define=DARXEN_COMMIT=$(git rev-parse --short HEAD)
```

`DARXEN_COMMIT` puts the commit after the version on the About screen
(`tools/build-web.sh` passes it for the web build). After changing Rust
dependencies, run `tools/update-licenses.sh` to regenerate the bundled
license notices (CI checks they are current).

The bundles are `build/app/outputs/bundle/phoneRelease/app-phone-release.aab`
(production) and `build/app/outputs/bundle/autoRelease/app-auto-release.aab`
(internal testing), each with `armeabi-v7a`, `arm64-v8a` and `x86_64`.

### Releasing with fastlane

fastlane uploads the bundles and their release notes, so a release needs
no copying into Play Console. Run it from `darxen-rust/` (the `Gemfile` is
there; `bundle install` once).

**Key.** Play's API uses a Google Cloud service account invited in Play
Console (Users and permissions) with release permissions for Darxen. Its
JSON key lives wherever `DARXEN_PLAY_KEY` points (`fastlane/Appfile`).
Check it with

```bash
bundle exec fastlane run validate_play_store_json_key json_key:$HOME/.android/darxen-fastlane.json
```

**Each release:**

1. Bump `N` in `pubspec.yaml`'s `version: <name>+N`.
2. Write the release notes, at most 500 characters each:
   `fastlane/metadata/android/en-US/changelogs/<N*10>.txt` (phone) and
   `<N*10+1>.txt` (auto, usually the phone notes plus any car line).
   `bundle exec fastlane android notes` checks them.
3. Commit, then build both bundles and upload them to internal testing:

   ```bash
   bundle exec fastlane android internal
   ```

   They go as two releases, phone then auto: Play refuses one holding
   both, since the auto bundle would shadow the phone one on every
   device. The auto release replaces the phone one, and the phone bundle
   stays in Play's library for step 4.
4. Once it has been tried, promote the phone build to open testing:

   ```bash
   bundle exec fastlane android open_testing
   ```

   This sends the release to Play's review. Only the phone versionCode
   moves; the auto bundle would put the release under the car app review.

Add `validate:true` (`bundle exec fastlane android internal validate:true`)
to have Play check an upload or promotion without publishing it. The lanes
leave the store listing alone. Change it in Play Console, and keep the copy
under `fastlane/metadata/` in step by hand.

## Releasing the desktop app

The Linux AppImage and the Windows installer are built, packed with
[Velopack](https://docs.velopack.io) and published as one GitHub release by
`.github/workflows/desktop-release.yml`. Installed copies update from that
release: each update is applied the next time Darxen starts.

**Each release:**

1. Bump `<name>` in `pubspec.yaml`'s `version: <name>+N`. Velopack needs a
   version that grows with every desktop release; the `+N` stays Play's.
2. Write `docs/releases/<name>.md`: a few plain lines, like the Play
   changelogs. They go in the update feed and on the GitHub release.
3. Commit, push, then tag and push the tag:

   ```bash
   git tag v<name> && git push origin v<name>
   ```

4. Watch the workflow (`gh run watch`). It checks the tag matches the
   version and the notes exist, builds both platforms, and uploads them
   with the update feed to a draft release. Only when both are in does the
   release go public, as the latest.

To try the build without publishing, run the workflow by hand
(`gh workflow run desktop-release.yml`): the packages become workflow
artifacts and nothing is released.

**Testing updates without a release.** Installs check
`https://darxen.org/releases/desktop`, which redirects to the latest GitHub
release's assets. A build made with `DARXEN_UPDATE_URL` set checks that feed
instead; it's read when the Rust library compiles, never at run time, so a
release build can't be pointed elsewhere. Build each version with it (for
example `DARXEN_UPDATE_URL=http://127.0.0.1:8765 flutter build linux
--release --build-name=0.1.1`), pack them into one folder with
`vpk pack … -o feed` (as the workflow does), serve it
(`python3 -m http.server 8765 --bind 127.0.0.1` in `feed`), and run the
older AppImage. The first check is a minute after start ("Check now" in
About is sooner); the download goes to
`/var/tmp/velopack/org.darxen.darxen/packages`.
