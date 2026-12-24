#!/usr/bin/env bash
# Regenerates the Flutter–Rust bindings: run it after changing
# app/rust/src/api/. Settings: app/flutter_rust_bridge.yaml.
#
# Needs flutter_rust_bridge_codegen (the version in app/pubspec.yaml) and
# LLVM with clang.
#
# The generator reads a C header with libclang, which doesn't find clang's
# own headers (stdbool.h) everywhere. It then says "Done!" all the same, with
# the wrong types in the bindings. So this passes the directory, and fails if
# a header is still missing.
set -euo pipefail

cd "$(dirname "$0")/../app"

if ! command -v clang >/dev/null; then
  echo "bindgen: clang not found (install LLVM and clang)" >&2
  exit 1
fi

log="$(mktemp)"
trap 'rm -f "$log"' EXIT
flutter_rust_bridge_codegen generate \
  --llvm-compiler-opts="-I$(clang -print-resource-dir)/include" "$@" 2>&1 | tee "$log"

if grep -q 'emitted a SEVERE error' "$log"; then
  echo "bindgen: ffigen reported errors (above): don't use these bindings" >&2
  exit 1
fi
