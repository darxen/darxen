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
