# darxen app

Flutter radar viewer (`org.darxen.darxen`). Rust code is bridged with
flutter_rust_bridge v2: `rust/` is the `darxen_bridge` crate (a member of the
repository's Cargo workspace), `lib/src/rust/` is generated.

```bash
# Regenerate bindings after changing rust/src/api/
flutter_rust_bridge_codegen generate

# Run on the Linux desktop with a real product (defaults to a synthetic frame)
flutter run -d linux --dart-define=RADAR_FILE=$PWD/../crates/darxen_core/tests/fixtures/p94r0-sample.sn

# GPU render tests (exact pixel checks + real P94 product)
flutter test integration_test/radar_render_test.dart -d linux
```

## Web

The bridge compiles to WebAssembly (`wasm32-unknown-unknown`). Live data is
fetched by the browser (`lib/src/web_live_watch.dart`) from
`<origin>/tgftp/…`, a same-origin proxy to tgftp (which sends no CORS
headers), and kept in the browser's CacheStorage.

```bash
# Build app/build/web (needs wasm-pack, wasm-bindgen-cli matching the locked
# wasm-bindgen, and nightly Rust with rust-src)
../tools/build-web.sh

# Run in Chrome. The bridge's threads need SharedArrayBuffer, so the page must
# be cross-origin isolated; point the live fetcher at a /tgftp proxy.
flutter_rust_bridge_codegen build-web
flutter run -d chrome \
  --web-header=Cross-Origin-Opener-Policy=same-origin \
  --web-header=Cross-Origin-Embedder-Policy=require-corp \
  --dart-define=DARXEN_HTTPS_BASE=https://<proxy>/tgftp
```
