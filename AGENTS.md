# Darxen (`darxen-rust`) Agent Context

Darxen is a modern NEXRAD Level III weather radar parser, fetcher, headless WGPU renderer, and cross-platform Flutter application (`org.darxen.darxen`).

## Roadmap & Workflow

* **`ROADMAP.md`**: Contains `# Ready to implement` (prioritized, fully specified tasks ready for immediate coding) and `# Planning` (known issues and rough feature ideas).
* **`ROADMAPPED.md`**: Archive of completed features (`# Completed`).
* **Concurrent Sessions Rule**: A Planning session and a Coding session may work in this repository simultaneously. **Always re-read `ROADMAP.md` immediately before editing it** so you do not overwrite changes made by the other session.

## Workspace Architecture

This Cargo workspace (`resolver = "3"`, Rust 2024 edition for core crates) contains:

* **`crates/darxen_core`**: Core library for parsing NEXRAD Level III radar files (WMO headers, Product Description Blocks, symbology packets, radial/raster data, bzip2 decompression), color palettes, the supported-product table (`radar::product_info`), map projections, map overlay geometry (`Dxm` binary map format, shapefiles, radar site metadata), the overlay text/legend content shared by the app and CLI (`annotation`), and the loop playback schedule (`animation`).
* **`crates/darxen_fetch`**: Live NEXRAD Level III data fetching from the NWS `tgftp.nws.noaa.gov` server, directory listing parsers (FTP `LIST` lines and HTTPS index pages), and a persistent on-disk radar cache (`RadarCache`). The default `NwsRemote` fetches over HTTPS (`ureq` + rustls, one kept-alive connection) and falls back per request to FTP (`suppaftp`) when HTTPS fails or its listing lags behind FTP's; `DARXEN_TRANSPORT=https|ftp` forces one, and `DARXEN_HTTPS_BASE` overrides the HTTPS host.
  * *NWS server constraints*: Minimize `LIST`/`ls` calls, max 20 concurrent sessions, drop idle sessions before 5 minutes, provide a valid contact email as anonymous FTP password.
* **`crates/darxen_render`**: Headless `wgpu` renderer (`radar.wgsl`, `lines.wgsl`) for rendering NEXRAD sweeps and map overlays to PNG (`darxen-render` CLI binary in `src/bin/darxen-render.rs`), with annotations drawn on the CPU by `annotate` (`ab_glyph`, using the app's bundled `app/assets/fonts/NotoSansMono-Regular.ttf`; keep its layout constants in sync with `app/lib/widgets/radar_info_overlay.dart`), and animated GIF export by `animation` (`render_animation`, `GifEncoder`).
* **`crates/darxen_mapprep`**: Tooling to preprocess Census/NWS shapefiles into optimized `.dxm` map overlay assets (invoked via `tools/prepare-map-assets.sh`).
* **`app/` & `app/rust` (`darxen_bridge`)**: Flutter desktop/mobile UI (`app/lib/`) bridged to Rust via `flutter_rust_bridge` v2 (`app/rust/src/api/`). Note: `darxen_core` and `darxen_bridge` compile with `opt-level = 3` even in dev profiles because FFI buffer decoding and projection loops are hot.

## Reference Materials (Parent Directory & `doc/`)

* `doc/*.pdf` and `../icd-product-specification.txt` / `../icd-rpg-to-class-1-user.txt`: Official WSR-88D NEXRAD ICD specifications for product codes, packet codes, and binary layouts.
* `../system-teardown-and-specification.md`: Architectural teardown of the legacy C (`../darxen-c`) and Android (`../darxen-android`) implementations.
* `../grlevel3_screenshots/`: Visual reference targets for radar rendering and metadata overlays.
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
# Regenerate Flutter-Rust bridge bindings after editing app/rust/src/api/
flutter_rust_bridge_codegen generate

# Run Flutter unit/widget tests
flutter test

# Run Linux desktop GPU integration test
flutter test integration_test/radar_render_test.dart -d linux
```
