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
#
# The bridge's threads use SharedArrayBuffer, so the page must be served
# cross-origin isolated:
#   Cross-Origin-Opener-Policy: same-origin
#   Cross-Origin-Embedder-Policy: require-corp
# (`flutter run -d chrome` takes them as --web-header=…; see app/README.md).
# Live data comes from `<origin>/tgftp/…` unless built with
# --dart-define=DARXEN_HTTPS_BASE=<url>.
set -euo pipefail

app="$(cd "$(dirname "$0")/../app" && pwd)"
cd "$app"

flutter_rust_bridge_codegen build-web --release
flutter build web --release "$@"

out="$app/build/web"
for f in pkg/darxen_bridge_bg.wasm pkg/darxen_bridge.js main.dart.js flutter_bootstrap.js \
  assets/AssetManifest.bin assets/assets/shapefiles; do
  if [[ ! -e "$out/$f" ]]; then
    echo "build-web: missing $out/$f" >&2
    exit 1
  fi
done
echo "build-web: $out ($(du -sh "$out" | cut -f1))"
