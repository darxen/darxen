<p align="center">
  <img src="app/web/icons/Icon-512.png" alt="Darxen" width="128" height="128">
</p>

<h1 align="center">Darxen</h1>

<p align="center">
  <b>A fast, open-source NEXRAD weather radar viewer, written in Rust and Flutter.</b><br>
  Live Level III radar from the National Weather Service on the desktop, on your phone, in your car and in the browser.
</p>

<p align="center">
  <a href="https://github.com/darxen/darxen/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/darxen/darxen/actions/workflows/ci.yml/badge.svg"></a>
  <a href="#license"><img alt="License: MIT OR Apache-2.0" src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg"></a>
  <a href="https://app.darxen.org"><img alt="Web app" src="https://img.shields.io/badge/web%20app-app.darxen.org-2ea44f?logo=googlechrome&logoColor=white"></a>
  <a href="https://www.rust-lang.org"><img alt="Rust 2024" src="https://img.shields.io/badge/rust-2024%20edition-orange?logo=rust"></a>
  <a href="https://flutter.dev"><img alt="Flutter" src="https://img.shields.io/badge/Flutter-02569B?logo=flutter&logoColor=white"></a>
  <a href="https://wgpu.rs"><img alt="wgpu" src="https://img.shields.io/badge/GPU-wgpu-5e3fbe"></a>
  <a href="https://webassembly.org"><img alt="WebAssembly" src="https://img.shields.io/badge/WebAssembly-654FF0?logo=webassembly&logoColor=white"></a>
  <br>
  <img alt="Platforms" src="https://img.shields.io/badge/platforms-Linux%20%7C%20Windows%20%7C%20Android%20%7C%20Android%20Auto%20%7C%20Web-informational">
  <a href="https://www.weather.gov/tg/"><img alt="Data: NOAA NWS Level III" src="https://img.shields.io/badge/data-NOAA%2FNWS%20Level%20III-0a5fa8"></a>
  <a href="https://github.com/darxen/darxen/commits/main"><img alt="Last commit" src="https://img.shields.io/github/last-commit/darxen/darxen"></a>
  <a href="https://github.com/darxen/darxen/issues"><img alt="Issues" src="https://img.shields.io/github/issues/darxen/darxen"></a>
  <a href="https://github.com/darxen/darxen/stargazers"><img alt="Stars" src="https://img.shields.io/github/stars/darxen/darxen?style=flat"></a>
  <a href="https://github.com/darxen/darxen/pulls"><img alt="PRs welcome" src="https://img.shields.io/badge/PRs-welcome-brightgreen.svg"></a>
</p>

---

<p align="center">
  <img src="docs/screenshots/ian-eye-app.png" alt="Hurricane Ian's eye at landfall in the desktop app, with an extreme wind warning" width="49%">
  <img src="docs/screenshots/moore-app.png" alt="The Moore, Oklahoma tornado's hook echo in the desktop app" width="49%">
  <br>
  <img src="docs/screenshots/mayfield.png" alt="The Mayfield, Kentucky tornadic supercell, drawn by darxen-render" width="49%">
  <img src="docs/screenshots/derecho-cedar-rapids-app.png" alt="The 2020 derecho approaching Cedar Rapids in the desktop app" width="49%">
</p>

<p align="center"><sub>Past storms replayed from the public archives: more in <a href="docs/screenshots"><code>docs/screenshots</code></a>.</sub></p>

## Features

- **Live radar for every NEXRAD (WSR-88D) and TDWR site.** Darxen follows the newest scans in the background and polls about once per volume scan. The view updates itself, and a status chip counts down to the next scan.
- **Products:**
  - reflectivity, velocity, storm-relative velocity and spectrum width;
  - the dual-pol products: differential reflectivity, correlation coefficient, specific differential phase and hydrometeor classification;
  - the whole-volume products: composite reflectivity, low / mid / high layer reflectivity, echo tops and vertically integrated liquid.
  - Every tilt is shown with its real angle, and SAILS / MESO-SAILS supplemental cuts and sub-0.5° tilts are labelled. The everyday products are one click or one key away.
- **Smooth loops:**
  - Every frame is preloaded on the GPU.
  - A loop bar has play, pause, step, scrub, speed, loop length and trim handles.
  - Keyboard shortcuts cover the same controls.
- **A real map:**
  - states, counties, rivers, highways and cities, with level-of-detail geometry, from a single site out to the whole country;
  - every radar site drawn as a clickable pip.
  - Click a pip to re-project and switch to that site.
- **Links:** on the web, the address names the radar and product (`app.darxen.org/KTLX/N0Q`), and Back and Forward move between radars. Copy link in the menu gives the same address from the desktop and Android apps. On Android, these links open in the app.
- **Storm-based warnings:**
  - tornado, severe thunderstorm, flash flood, extreme wind, snow squall and special marine warning polygons from the NWS API;
  - each loop frame shows the warnings in effect at its scan time, so polygons appear, shrink and disappear as the loop plays;
  - tap a polygon for the warning's text, and `W` hides the layer.
- **Storm cells:**
  - the radar's own storm tracking: each cell's past track and 15-minute forecasts, hail markers, mesocyclones and tornado vortex signatures;
  - every loop frame shows the detections of its own volume scan;
  - tap a cell for its movement, the next town in its path, its hail and rotation, and the radar's table rows about it; `K` or the toolbar's storm menu shows the layer (it is off by default, saving the downloads) or picks its parts.
- **Radar status and outage notices:**
  - each radar's own free text messages (planned maintenance, outages, back in service) and its general status (operate, standby, mode, VCP);
  - sites with a notice in the last day get a `!` badge on the map, and the site tooltip shows the notice and the scan mode;
  - when a radar goes quiet, the status line quotes its recent notice (a tap opens the full text), and says when the radar is in standby or shut down.
- **Finding your radar:**
  - the nearest site from your location;
  - search by ICAO id, site name, city, state or ZIP code;
  - recent sites.
  - The app reopens on the last site and product you used.
- **Annotations:**
  - site, VCP and mode, scan and product times (local, UTC or both), the elevation, the maximum value, and a colour legend;
  - built once in Rust, so the app and the CLI show the same text.
- **Fast, polite fetching:**
  - HTTPS from the NWS Telecommunications Gateway, falling back to FTP automatically;
  - an on-disk cache that only downloads what's new;
  - built-in rules for the NWS server.
- **Archived events, replayed as live:**
  - `darxen-archive` downloads notable storms (Ian, Milton, Moore, Mayfield, …) from the public NOAA archive mirrors on AWS and Google Cloud;
  - the app and `darxen-render` open one at its own time, with the toolbar, tilts, site switching, the loop and IEM's warnings working as they would live, and a simulated clock that can stand still or run faster;
  - replayed data carries an "Archive" tag, so it can't pass for live.
- **Headless CLI renderer:** `darxen-render` draws any product, a directory of products, or a live site to a PNG, or a loop to an animated GIF, on the GPU with `wgpu`, with warning polygons from a saved file or the NWS API, and storm cells (`--storms`).
- **Everywhere:**
  - Linux and Windows desktops, and Android;
  - **Android Auto**, in the car app weather category;
  - the browser at **[app.darxen.org](https://app.darxen.org)**, with all decoding compiled to WebAssembly.

## Install

- **In the browser:** **[app.darxen.org](https://app.darxen.org)**, nothing to install.
- **Linux:** download `Darxen-linux.AppImage` from the [latest release](https://github.com/darxen/darxen/releases/latest), make it executable (`chmod +x Darxen-linux.AppImage`) and run it. Keep it somewhere you can write to, such as `~/Applications`, so it can update itself; anywhere else, it tells you when a new version is out instead. Older distributions may need `libfuse2`.
- **Windows:** run `Darxen-win-Setup.exe` from the [latest release](https://github.com/darxen/darxen/releases/latest). It isn't signed yet, so SmartScreen may warn about an unknown publisher: choose **More info**, then **Run anyway**. It installs for your user only (no administrator needed), adds a Start menu entry, and uninstalls from Settings → Apps.

Both desktop versions update themselves: a new release is downloaded in the background and applied the next time Darxen starts (About Darxen has "Restart now", and a switch to turn the checks off).

## Quick start

Try it in the browser at **[app.darxen.org](https://app.darxen.org)**, or build it yourself.

### Prerequisites

| For | You need |
| --- | --- |
| Rust crates and CLI | [Rust](https://rustup.rs) stable (edition 2024) |
| The app | [Flutter](https://docs.flutter.dev/get-started/install), the `stable` channel. |
| Windows desktop | [Visual Studio 2022](https://visualstudio.microsoft.com/vs/) with "Desktop development with C++" (the standalone Build Tools do), plus the Rust toolchain above (see Flutter's [Windows setup](https://docs.flutter.dev/platform-integration/windows/setup)). The location plugin fetches a NuGet package, so NuGet needs nuget.org as a source: `dotnet nuget add source https://api.nuget.org/v3/index.json -n nuget.org` if yours has none |
| Linux desktop | `clang`, `cmake`, `ninja-build`, `pkg-config`, `libgtk-3-dev` (see Flutter's [Linux setup](https://docs.flutter.dev/platform-integration/linux/setup)) and a Vulkan- or GL-capable GPU driver |
| Android / Android Auto | Android SDK and NDK. Cargokit installs the Rust Android targets through `rustup` on the first build. |
| Web | nightly Rust with `rust-src`, `wasm-pack`, and `wasm-bindgen-cli` matching `Cargo.lock` |

### Run the app

```bash
git clone https://github.com/darxen/darxen.git
cd darxen/app
flutter run -d linux        # or: -d windows, -d <android device>
```

On first launch Darxen offers to find the nearest radar from your location, or you can search for one or click a site on the map. To open a local Level III file instead, pass it with `--dart-define`:

```bash
flutter run -d linux --dart-define=RADAR_FILE=$PWD/../crates/darxen_core/tests/fixtures/p94r0-sample.sn
```

<details>
<summary><b>Keyboard shortcuts</b></summary>

| Keys | Action |
| --- | --- |
| <kbd>1</kbd>–<kbd>8</kbd> | Reflectivity, Velocity, Storm-relative velocity, Spectrum width, ZDR, CC, KDP, HCA |
| <kbd>`</kbd> | Back to the previous product |
| <kbd>PgUp</kbd> / <kbd>PgDn</kbd> | Next / previous tilt |
| <kbd>Space</kbd> | Play / pause |
| <kbd>←</kbd> / <kbd>→</kbd> | Step a frame |
| <kbd>Home</kbd> / <kbd>End</kbd> | Oldest / newest frame |
| <kbd>-</kbd> / <kbd>+</kbd> | Slower / faster |
| <kbd>[</kbd> / <kbd>]</kbd> | Fewer / more frames |
| <kbd>I</kbd> / <kbd>O</kbd> / <kbd>X</kbd> | Trim in / trim out / clear trim |
| <kbd>T</kbd> | Cycle local / UTC / both times |
| <kbd>L</kbd> | Toggle the legend |
| <kbd>S</kbd> | Toggle radar site pips |

</details>

### Render from the command line

```bash
# The newest base reflectivity from Tampa Bay, with the map, as a PNG
cargo run --release -p darxen_render --bin darxen-render -- \
  --live KTBW --product N0Q --overlays-dir app/assets/shapefiles -o ktbw.png

# The last 12 scans as an animated GIF
cargo run --release -p darxen_render --bin darxen-render -- \
  --live KTBW --frames 12 --overlays-dir app/assets/shapefiles -o ktbw.gif

# A file you already have
cargo run --release -p darxen_render --bin darxen-render -- sample_data/p94r0-sample.sn -o sample.png

# Hurricane Ian's eye at landfall, from the archive (fetched below)
cargo run --release -p darxen_render --bin darxen-render -- \
  --archive ../archive/ian-2022 --at 2022-09-28T19:05Z --product N0Q --live-warnings \
  --overlays-dir app/assets/shapefiles -o ian.png

# Every option
cargo run --release -p darxen_render --bin darxen-render -- --help
```

### Replay a past storm

Events are listed in `../archive/events.toml` (the archive lives beside the repository, outside git):

```bash
cargo run --release -p darxen_fetch --bin darxen-archive -- list
cargo run --release -p darxen_fetch --bin darxen-archive -- fetch ian-2022 milton-2024
cargo run --release -p darxen_fetch --bin darxen-archive -- probe KTBW 2022-09-28T19:00Z 2022-09-28T20:00Z
```

For the 3D view's reflectivity volume, add `--level2` to fetch the sites' Level II volumes too (about 1 GB for Ian's six hours). The replay reads them from disk, the newest by its clock.

Then open one in the app on the desktop, stopped at a time or running ten times as fast:

```bash
cd app && flutter run -d linux \
  --dart-define=DARXEN_ARCHIVE=$PWD/../../archive/milton-2024 \
  --dart-define=DARXEN_CLOCK=2024-10-09T21:10Z@10x
```

`tools/screenshots.py` draws the repository's screenshots from these events (see [Development](#development)).

### Build for the web

```bash
tools/build-web.sh                   # builds app/build/web
node web/cloudflare/dev_server.mjs   # serves it at http://localhost:8788 with the /tgftp proxy
```

See [`app/README.md`](app/README.md) for the browser's cross-origin isolation requirements and deployment to Cloudflare Pages.

## Architecture

All radar logic lives in Rust: decoding, palettes, projection, map geometry, annotations and loop timing. The Flutter app, the CLI and the WebAssembly build all draw from the same code, so they agree pixel for pixel on what a product looks like.

```mermaid
flowchart LR
    NWS[("NWS tgftp<br/>HTTPS / FTP")]
    subgraph Rust
        fetch["darxen_fetch<br/>remote · cache · monitor"]
        core["darxen_core<br/>parse · palette · projection<br/>map overlays · annotations"]
        render["darxen_render<br/>wgpu · PNG / GIF"]
        bridge["darxen_bridge<br/>flutter_rust_bridge"]
        mapprep["darxen_mapprep<br/>shapefiles → map assets"]
    end
    subgraph Flutter app
        ui["Desktop · Android<br/>Android Auto"]
        web["Web (WASM)"]
    end
    proxy["Cloudflare Pages<br/>/tgftp proxy"]

    NWS --> fetch --> core
    core --> render
    core --> bridge
    fetch --> bridge --> ui
    NWS --> proxy --> web
    bridge -. wasm32 .-> web
    mapprep -. build time .-> core
```

| Crate / directory | What it does |
| --- | --- |
| [`crates/darxen_core`](crates/darxen_core) | Parses NEXRAD Level III products: WMO header, Product Description Block, symbology packets, radial and raster data, bzip2. Also holds the product table and palettes, the azimuthal-equidistant radar projection, map overlay geometry, the embedded radar site and ZIP code tables, overlay text and legends, and the loop playback schedule. |
| [`crates/darxen_fetch`](crates/darxen_fetch) | Live data from `tgftp.nws.noaa.gov`. It parses the server's `sn.0000`…`sn.0250` ring listings and fetches over HTTPS (`ureq` + rustls), falling back per request to FTP. `RadarCache` keeps validated frames on disk, and `RadarMonitor` keeps the newest scans synced about once per volume scan. `archive` downloads past events from the AWS and Google Cloud mirrors (the `darxen-archive` CLI), and `ArchiveRemote` with `replay`'s simulated clock serves them as if live. |
| [`crates/darxen_render`](crates/darxen_render) | Headless `wgpu` renderer (WGSL shaders for sweeps and map lines), CPU-drawn annotations, and GIF export, as the `darxen-render` CLI. |
| [`crates/darxen_mapprep`](crates/darxen_mapprep) | Offline tools that turn Census and NWS shapefiles into simplified map layers, and build the radar site and ZIP code tables. |
| [`crates/darxen_perf`](crates/darxen_perf) | Profiling spans and counters for the other crates, off by default, exported as a Chrome trace. See [Measuring performance](#measuring-performance). |
| [`app/`](app) | The Flutter app: map, loop bar, product toolbar, site picker and chooser. [`app/rust`](app/rust) is the `darxen_bridge` crate, and `app/android` holds the Android Auto `CarAppService`. |
| [`web/cloudflare`](web/cloudflare) | The `app.darxen.org` Pages Function. It proxies `/tgftp/*`, because tgftp sends no CORS headers, and caches listings and frames at the edge. |
| [`tools/`](tools) | `prepare-map-assets.sh` (regenerates the map layers), `build-web.sh`, `screenshots.py`, and `perf.sh` with `perf_compare.py` (performance scenarios). |
| [`doc/`](doc) | The WSR-88D Interface Control Documents for the Level III formats, plus notes on the NWS server. |

### Being a good citizen on the NWS server

The NWS Telecommunications Gateway is a shared public service. Its access notice asks clients not to poll more often than the data changes, not to open many sessions at once, and not to list directories constantly. `darxen_fetch` is built around that:
- it lists a directory only when a new scan is due;
- it has at most 8 requests out at once over HTTPS (usually 1 to 3), and one session over FTP;
- it never downloads a frame it has already cached.

The web build goes through an edge cache, so however many browsers watch a site, the server sees about two listings a minute per directory.

## Development

```bash
cargo test --workspace                  # GPU tests skip themselves without an adapter
cargo clippy --workspace --all-targets
(cd app && flutter test)                # unit and widget tests
(cd app && flutter test integration_test/radar_render_test.dart -d linux)   # GPU render tests
(cd web/cloudflare && npm test)         # tgftp proxy
```

The pictures in [`docs/screenshots`](docs/screenshots) are drawn from archived storms, both by `darxen-render` and by the app itself, as listed in [`docs/screenshots/shots.toml`](docs/screenshots/shots.toml). After a UI change, rebuild them with one command (the events must be fetched first: see [Replay a past storm](#replay-a-past-storm)):

```bash
tools/screenshots.py                    # every shot; about a minute per event for the app's
tools/screenshots.py moore greenfield   # some events' (or shots by name)
tools/screenshots.py --views render     # darxen-render's only
tools/screenshots.py --views android    # the Play Store's, from the Android app on a USB phone
```

The Play Store's phone and tablet pictures (`docs/screenshots/play/`) come from the Android app's profile build on a phone connected with `adb`. One phone draws every size, since the pictures are rendered offscreen at each shot's size and density. Install the phone build first (`cd app && flutter run --flavor phone --profile`, then quit it). The script copies just the scans each shot's loop can show (the newest 14 of each product at its time) into the app's own storage, skipping files already there, and runs `flutter drive` once per event and time. Pass `--device` (or set `$ANDROID_SERIAL`) when more than one device is connected.

### Measuring performance

Profiling is built into the app, the bridge and the Rust crates, and is off by default. `tools/perf.sh` drives the real app on a Linux profile build through a fixed set of steps (startup, pan, zoom, loop, product and site switches, storms, 3D) and records frame times, CPU, memory, requests and the time to each new picture:

```bash
tools/perf.sh before                # with whatever the cache holds; writes app/build/perf/before.json
tools/perf.sh before-cold --cold    # with an empty cache
tools/perf_compare.py app/build/perf/before.json app/build/perf/after.json
```

To profile the app as you use it on the desktop, build it with `flutter build linux --profile`, start it with `DARXEN_PROFILE=1` in the environment, and press <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>P</kbd> to write a trace to `~/.cache/darxen/perf/`. Traces open in [Perfetto](https://ui.perfetto.dev). `DARXEN_PROFILE=1` also makes `darxen-render` print a table of its timings.

[`docs/performance.md`](docs/performance.md) covers the web, the event names, the limits of the scenarios, and the baseline measurements.

### Bridge bindings and roadmap

After changing the bridge API in `app/rust/src/api/`, regenerate the bindings:

```bash
tools/bindgen.sh
```

It needs LLVM with clang, and `flutter_rust_bridge_codegen` in the version `app/pubspec.yaml` has (`cargo install flutter_rust_bridge_codegen --version 2.13.0 --locked`). Building the app needs neither, as the bindings are committed. Use the script rather than `flutter_rust_bridge_codegen generate` alone: where libclang doesn't find clang's own headers, the generator writes some wrong types and still says "Done!". The script passes it their directory, and fails if one is missing.

The settings are in `app/flutter_rust_bridge.yaml`. Calls use the CST and DCO codecs, which carry large lists (textures, map files) with fewer copies. For a function that returns thousands of small objects, SSE is about 3× faster: mark it `#[frb(serialize)]`, as `project_cities` is.

What's next lives in [`ROADMAP.md`](ROADMAP.md). Finished work and its design notes are in [`ROADMAPPED.md`](ROADMAPPED.md).

## Data and disclaimer

Radar data comes from the National Weather Service and is in the public domain. Darxen is not affiliated with or endorsed by NOAA or the NWS. It is a viewer, not a source of official forecasts or warnings: for life-safety decisions, follow your local NWS office and official alerts.

The bundled map layers and site tables come from U.S. Government sources. The bundled font is Noto Sans Mono, under the SIL Open Font License. See [`THIRD-PARTY.md`](THIRD-PARTY.md) for details.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or <https://opensource.org/licenses/MIT>)

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
