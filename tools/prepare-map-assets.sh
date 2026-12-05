#!/usr/bin/env bash
# Regenerates app/assets/shapefiles from the raw map archives.
#
#   tools/prepare-map-assets.sh <archive-dir>
#
# <archive-dir> must contain:
#   census/cb_<year>_us_state_500k.zip, census/cb_<year>_us_county_500k.zip
#       (Census cartographic boundary files: clipped to the shoreline, unlike
#       TIGER/Line tl_* files, whose legal boundaries extend offshore)
#   noaa/cities.tar.gz, noaa/hways.tar.gz, noaa/maj_riv.tar.gz      (NWS AWIPS map database)
#
# Each archive is extracted into its own directory under a temporary folder,
# then `darxen-mapprep` writes the simplified assets.
set -euo pipefail

if [[ $# -ne 1 ]]; then
  echo "usage: $0 <archive-dir>" >&2
  exit 2
fi

archives=$(cd "$1" && pwd)
repo=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

for zip in "$archives"/census/cb_*_us_state_500k.zip "$archives"/census/cb_*_us_county_500k.zip; do
  name=$(basename "$zip" .zip)
  mkdir -p "$work/$name"
  unzip -q "$zip" -d "$work/$name"
done
for layer in cities hways maj_riv; do
  mkdir -p "$work/$layer"
  tar -xzf "$archives/noaa/$layer.tar.gz" -C "$work/$layer" --no-same-owner --no-same-permissions
done

cargo run --release --manifest-path "$repo/Cargo.toml" -p darxen_mapprep --bin darxen_mapprep -- \
  "$work" "$repo/app/assets/shapefiles"
