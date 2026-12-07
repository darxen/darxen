#!/usr/bin/env bash
# Regenerates the third-party license notices bundled with Darxen:
#
#   app/assets/licenses/rust.json        the app's Rust crates (cargo-about's JSON,
#                                        licenses only; the license page reads it)
#   app/assets/licenses/darxen.txt       LICENSE-MIT, then LICENSE-APACHE
#   crates/darxen_render/licenses/rust.txt  darxen-render's crates (--licenses)
#
# Run it after changing Rust dependencies. `--check` regenerates into a
# temporary directory and fails if anything differs (CI runs it).
#
# Needs cargo-about: cargo install --locked --features cli cargo-about
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

check=false
case "${1:-}" in
  --check) check=true ;;
  "") ;;
  *) echo "usage: $0 [--check]" >&2; exit 2 ;;
esac

if ! command -v cargo-about >/dev/null; then
  echo "cargo-about isn't installed: cargo install --locked --features cli cargo-about" >&2
  exit 1
fi

if $check; then
  out="$(mktemp -d)"
  trap 'rm -rf "$out"' EXIT
else
  out="$root"
fi
mkdir -p "$out/app/assets/licenses" "$out/crates/darxen_render/licenses"

# Only what the license page shows: each text and the crates under it.
cargo about generate --format json --all-features \
  --manifest-path app/rust/Cargo.toml |
  python3 -c '
import json, sys
about = json.load(sys.stdin)
licenses = [
    {
        "name": l["name"],
        "id": l["id"],
        "text": l["text"],
        "used_by": [
            {"crate": {"name": u["crate"]["name"], "version": u["crate"]["version"]}}
            for u in l["used_by"]
        ],
    }
    for l in about["licenses"]
]
json.dump({"licenses": licenses}, sys.stdout, indent=1, ensure_ascii=False)
print()
' > "$out/app/assets/licenses/rust.json"
cargo about generate --all-features \
  --manifest-path crates/darxen_render/Cargo.toml \
  -o "$out/crates/darxen_render/licenses/rust.txt" about.hbs
{
  cat LICENSE-MIT
  printf '\n%s\n\n' "$(printf -- '-%.0s' {1..78})"
  cat LICENSE-APACHE
} > "$out/app/assets/licenses/darxen.txt"

if $check; then
  status=0
  for f in app/assets/licenses/rust.json app/assets/licenses/darxen.txt \
    crates/darxen_render/licenses/rust.txt; do
    if ! diff -q "$f" "$out/$f" >/dev/null 2>&1; then
      echo "$f is out of date: run tools/update-licenses.sh" >&2
      status=1
    fi
  done
  exit $status
fi
