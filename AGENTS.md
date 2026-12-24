# Darxen (`darxen-rust`) Agent Context

Darxen is a modern NEXRAD Level III weather radar parser, fetcher, headless WGPU renderer, and cross-platform Flutter application (`org.darxen.darxen`).

## Roadmap & Workflow

* **`ROADMAP.md`**: Contains `# Ready to implement` (prioritized, fully specified tasks ready for immediate coding) and `# Planning` (known issues and rough feature ideas).
* **`ROADMAPPED.md`**: Archive of completed features (`# Completed`).
* **Concurrent Sessions Rule**: A Planning session and a Coding session may work in this repository simultaneously. **Always re-read `ROADMAP.md` immediately before editing it** so you do not overwrite changes made by the other session.

## Workspace Architecture

This Cargo workspace (`resolver = "3"`, Rust 2024 edition for core crates) contains:

* **`crates/darxen_core`**: Core library for parsing NEXRAD Level III radar files (WMO headers, Product Description Blocks, symbology packets, radial/raster data, bzip2 decompression), color palettes, the supported-product table (`radar::product_info`), map projections, map overlay geometry (`Dxm` binary map format, shapefiles, radar site metadata), the overlay text/legend content shared by the app and CLI (`annotation`), and the loop playback schedule (`animation`).
* **`crates/darxen_fetch`**: Live NEXRAD Level III data fetching from the NWS `tgftp.nws.noaa.gov` server, directory listing parsers (FTP `LIST` lines and HTTPS index pages), and a persistent on-disk radar cache (`RadarCache`). The default `NwsRemote` fetches over HTTPS (`ureq` + rustls, up to 8 requests at once, shared out by `lane.rs` so newest scans never wait for backfill) and falls back per request to FTP (`suppaftp`) when HTTPS fails or its listing lags behind FTP's; `DARXEN_TRANSPORT=https|ftp` forces one, and `DARXEN_HTTPS_BASE` overrides the HTTPS host.
  * *NWS server constraints*: Minimize `LIST`/`ls` calls, max 20 concurrent sessions, drop idle sessions before 5 minutes, provide a valid contact email as anonymous FTP password.
* **`crates/darxen_render`**: Headless `wgpu` renderer (`radar.wgsl`, `lines.wgsl`) for rendering NEXRAD sweeps and map overlays to PNG (`darxen-render` CLI binary in `src/bin/darxen-render.rs`), with annotations drawn on the CPU by `annotate` (`ab_glyph`, using the app's bundled `app/assets/fonts/NotoSansMono-Regular.ttf`; keep its layout constants in sync with `app/lib/widgets/radar_info_overlay.dart`), and animated GIF export by `animation` (`render_animation`, `GifEncoder`).
* **`crates/darxen_mapprep`**: Tooling to preprocess Census/NWS shapefiles into optimized `.dxm` map overlay assets (invoked via `tools/prepare-map-assets.sh`).
* **`crates/darxen_perf`**: Profiling spans, instants and counters (`darxen_perf::span(cat, name)`), used by the fetch, render and bridge crates. Off by default (one atomic load per hook); its Dart counterpart is `Perf` in `app/lib/src/perf.dart`, and both write to one trace. See *Performance Work*.
* **`app/` & `app/rust` (`darxen_bridge`)**: Flutter desktop/mobile UI (`app/lib/`) bridged to Rust via `flutter_rust_bridge` v2 (`app/rust/src/api/`). Note: `darxen_core` and `darxen_bridge` compile with `opt-level = 3` even in dev profiles because FFI buffer decoding and projection loops are hot.

## Code Style & API Design

### Rust
* **Domain types over bare tuples & magic numbers**: Model domain concepts with named structs, newtypes, or enums rather than bare tuples or raw integers explained only by comments (e.g., `struct Movement { from_deg: f32, speed_kt: f32 }` or `Degrees`/`Knots` newtypes, `struct StormId([u8; 2])` with `Display`, `enum MesoKind` rather than `kind: u16` or `Option<(f32, f32)>`).
* **Units in names or types**: Always encode physical units in field names (`_km`, `_deg`, `_kt`, `_in`) or dedicated unit types (`Degrees`, `Knots`, `Km`)—never only in doc comments.
* **Inherent methods on owned types**: Put operations as methods on the types we own (`product.graphics()`, `point.distance_to(other)`, `point.az_ran_nmi()`) rather than module-local free functions. Do not hesitate to add clean methods to existing structs in `darxen_core` instead of working around them locally.
* **Intentional field visibility (`pub` vs private)**: Reserve `pub` fields for plain passive data / DTO / config structs that have no invariants to uphold. Keep fields private with constructors and read-only accessors on types that maintain invariants, own internal state, or represent validated domain objects.
* **Use established crates over hand-rolled boilerplate**: It is encouraged to pull in well-maintained crates (e.g., `clap` for CLI argument parsing in `darxen-render` / `darxen-mapprep`) instead of hand-rolling parsers or utilities—provided they compile cleanly for our target platforms (including `wasm32-unknown-unknown` for crates used by `darxen_bridge`) and use permissive compatible licenses (MIT, Apache-2.0, BSD, Zlib, MPL-2.0).

### Flutter / Dart
* **Keep logic and geometry out of `build()`**: Put state machines, coordinate math, and formatting in plain testable Dart classes/functions (`ChangeNotifier`, pure helpers) rather than inside widget `build()` methods.
* **Typed config over string maps**: Prefer immutable typed config/state classes (`@immutable`) over untyped `Map<String, dynamic>` bags, except right at platform-channel boundaries.
* **Platform profiles, not scattered platform checks**: Express UI variations (like the compact car HUD) as typed configuration options with platform-specific default profiles rather than `if (isCar)` / `if (kIsWeb)` branches inside shared widgets.
* **No emoji or icon-like glyphs in passive UI text**: Avoid embedding emojis or control symbols (`▶`, `❚❚`, `⚠`, etc.) in non-interactive text labels and map overlays—they look clickable or redundant with actual controls, and render inconsistently across fonts/platforms. Use plain text for passive status overlays, and reserve Material `Icons` / vector icons for actual buttons and interactive controls.

## Performance Work

`docs/performance.md` explains the instrumentation, the event names, the 2026-12-21 baseline and the runs since; open findings are under *Performance* in `ROADMAP.md`.

* **Measure before and after**: Run `tools/perf.sh <label>` (add `--cold` for an empty cache) close together in time and compare with `tools/perf_compare.py before.json after.json`. Live weather and network vary, so repeat a run before trusting a small difference.
* **Instrument new slow paths**: Wrap new requests, decodes and other heavy work in `darxen_perf::span` or `Perf.span`, reusing the existing categories, and send Dart HTTP through `Perf.httpClient` so requests are counted. Add new names to the table in `docs/performance.md`.
* **`flutter drive` replaces the profile bundle with the test**: Run `flutter build linux --profile` again before timing the app itself. Measure idle CPU that way too, since the test harness redraws continuously.

## Reference Materials (Parent Directory & `doc/`)

* `doc/*.pdf` and `../icd-product-specification.txt` / `../icd-rpg-to-class-1-user.txt`: Official WSR-88D NEXRAD ICD specifications for product codes, packet codes, and binary layouts.
* `../system-teardown-and-specification.md`: Architectural teardown of the legacy C (`../darxen-c`) and Android (`../darxen-android`) implementations.
* `sample_data/` & `crates/darxen_core/tests/fixtures/`: Real NEXRAD Level III product samples for testing.

## Common Build & Verification Commands

Run Rust commands from `darxen-rust/`:
```bash
# Typecheck, test, and lint all workspace crates
cargo check --workspace
cargo test --workspace
cargo clippy --workspace --all-targets

# Run the headless WGPU renderer CLI
cargo run -p darxen_render --bin darxen-render -- --help
```

Run Flutter / FFI commands from `darxen-rust/app/`:
```bash
# Regenerate Flutter-Rust bridge bindings after editing app/rust/src/api/.
# Use this script, not `flutter_rust_bridge_codegen generate` alone, which can
# write wrong types and still say "Done!". Needs LLVM and clang.
../tools/bindgen.sh

# Run Flutter unit/widget tests
flutter test

# Check Dart formatting (80 columns, from analysis_options.yaml; the
# generated lib/src/rust/ is left out). Drop -o none and the exit flag to fix.
dart format -o none --set-exit-if-changed lib/main.dart lib/widgets lib/src/*.dart test integration_test test_driver

# Run Linux desktop GPU integration test
flutter test integration_test/radar_render_test.dart -d linux

# Run the performance scenarios (Linux profile build; trace in build/perf/)
../tools/perf.sh <label>
```
