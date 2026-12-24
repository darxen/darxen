#!/usr/bin/env bash
# Runs the performance scenarios (app/integration_test/perf_scenarios_test.dart)
# on a profile build (Linux, or an Android phone) and writes the trace to app/build/perf/<label>.json.
# See docs/performance.md.
#
#   tools/perf.sh [label] [--cold] [--android <serial>] [extra `flutter drive` args…]
#
# * label: names the run (default: the commit and the time).
# * --cold: an empty data cache (XDG_CACHE_HOME in a fresh temp directory),
#   so every frame is fetched; otherwise the normal cache is used, and
#   whatever it holds is warm.
# * --android <serial>: on that phone (`adb devices`), screen on and unlocked.
#   This replaces the app installed there, and leaves the test app behind so
#   that its cache is warm for the next run: `adb uninstall org.darxen.darxen`
#   when done. --cold uninstalls it first, with its data.
# * Extra args go to `flutter drive`, e.g.
#   --dart-define=PERF_SITE=KLOT --dart-define=PERF_SKIP=3d,storms
#
# `flutter drive` builds the scenario test into the profile bundle
# (build/linux/x64/auto/profile/bundle/darxen): run `flutter build linux
# --profile` again before timing the app itself.
#
# Rust's spans need DARXEN_PROFILE set in the app's environment: this script
# sets it. Open the trace in https://ui.perfetto.dev; compare two runs with
# tools/perf_compare.py.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
label="$(git -C "$root" rev-parse --short HEAD)-$(date +%Y%m%d-%H%M%S)"
if [[ $# -gt 0 && $1 != --* ]]; then
  label="$1"
  shift
fi
cold=0
android=
args=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    --cold) cold=1 ;;
    --android)
      android="${2:?--android needs a device serial}"
      shift
      ;;
    *) args+=("$1") ;;
  esac
  shift
done

out="$root/app/build/perf/$label.json"
mkdir -p "$(dirname "$out")"

if [[ -n $android ]]; then
  package=org.darxen.darxen
  if [[ $cold == 1 ]] && adb -s "$android" shell pm path "$package" >/dev/null; then
    adb -s "$android" uninstall "$package"
  fi
  # The phone can't write here: the driver gets the whole trace instead.
  cd "$root/app"
  PERF_DRIVER_OUT="$out" flutter drive --profile -d "$android" --flavor phone \
    --keep-app-running \
    --driver=test_driver/perf_driver.dart \
    --target=integration_test/perf_scenarios_test.dart \
    --dart-define=DARXEN_PROFILE=true \
    --dart-define=PERF_LABEL="$label" \
    "${args[@]}"
  adb -s "$android" shell am force-stop "$package"
  echo "perf: trace $out"
  python3 "$root/tools/perf_compare.py" "$out"
  exit
fi

if [[ $cold == 1 ]]; then
  XDG_CACHE_HOME="$(mktemp -d)"
  export XDG_CACHE_HOME
  echo "perf: cold cache in $XDG_CACHE_HOME"
fi

export DARXEN_PROFILE=1
export PERF_DRIVER_OUT="$root/app/build/perf/$label.driver.json"
cd "$root/app"
flutter drive --profile -d linux \
  --driver=test_driver/perf_driver.dart \
  --target=integration_test/perf_scenarios_test.dart \
  --dart-define=DARXEN_PROFILE=true \
  --dart-define=PERF_LABEL="$label" \
  --dart-define=PERF_OUT="$out" \
  "${args[@]}"
echo "perf: trace $out"
python3 "$root/tools/perf_compare.py" "$out"
