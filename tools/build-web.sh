#!/usr/bin/env bash
# Builds the web app into app/build/web.
#
#   tools/build-web.sh [extra `flutter build web` args…]
#
# 1. `flutter_rust_bridge_codegen build-web --release` compiles darxen_bridge
#    for wasm32-unknown-unknown into app/web/pkg/ (darxen_bridge.js +
#    darxen_bridge_bg.wasm). It runs `wasm-pack` on nightly Rust with
#    `-Z build-std` and the threaded-WASM flags, so it needs `wasm-pack`, the
#    nightly toolchain with `rust-src`, and the wasm32-unknown-unknown target.
# 2. `flutter build web --release` compiles the Dart and copies app/web/
#    (pkg/ included) and the assets into app/build/web/.
# 3. web/cloudflare/_headers (cross-origin isolation, asset caching) is
#    copied in: app/build/web is the Cloudflare Pages output directory. So
#    is assetlinks.json, which lets the Android app open the site's links
#    (app/README.md "Links").
#    The /tgftp/* proxy is a Pages Function, deployed from web/cloudflare
#    (Wrangler reads functions/ from its working directory, and a copy in
#    the output would be published as static files):
#      cd web/cloudflare && npx wrangler pages deploy
#    `node web/cloudflare/dev_server.mjs` serves the build the same way
#    locally.
#
# The bridge's threads use SharedArrayBuffer, so the page must be served
# cross-origin isolated (_headers does it on Pages; `flutter run -d chrome`
# takes the headers as --web-header=…; see app/README.md).
# Live data comes from `<origin>/tgftp/…` unless built with
# --dart-define=DARXEN_HTTPS_BASE=<url>. The About screen shows the commit
# built (DARXEN_COMMIT).
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
app="$root/app"
cd "$app"

# Use the Flutter SDK's own dart: flutter_rust_bridge's build-web runs
# `dart`, and a system Dart (/usr/bin/dart) can be older than the app's SDK
# constraint. The SDK is $FLUTTER_ROOT, else the `flutter` on PATH, else
# ~/flutter.
if [[ -n "${FLUTTER_ROOT:-}" ]]; then
  flutter_bin="$FLUTTER_ROOT/bin"
elif command -v flutter >/dev/null; then
  flutter_bin="$(dirname "$(readlink -f "$(command -v flutter)")")"
elif [[ -x "$HOME/flutter/bin/flutter" ]]; then
  flutter_bin="$HOME/flutter/bin"
else
  echo "build-web: no Flutter SDK found (set FLUTTER_ROOT or put flutter on PATH)" >&2
  exit 1
fi
export PATH="$flutter_bin:$PATH"

flutter_rust_bridge_codegen build-web --release
flutter build web --release \
  --dart-define=DARXEN_COMMIT="$(git -C "$root" rev-parse --short HEAD)" "$@"

out="$app/build/web"
cp "$root/web/cloudflare/_headers" "$out/_headers"
mkdir -p "$out/.well-known"
cp "$root/web/cloudflare/assetlinks.json" "$out/.well-known/assetlinks.json"
for f in _headers .well-known/assetlinks.json pkg/darxen_bridge_bg.wasm pkg/darxen_bridge.js main.dart.js flutter_bootstrap.js \
  assets/AssetManifest.bin assets/assets/shapefiles; do
  if [[ ! -e "$out/$f" ]]; then
    echo "build-web: missing $out/$f" >&2
    exit 1
  fi
done
echo "build-web: $out ($(du -sh "$out" | cut -f1))"
