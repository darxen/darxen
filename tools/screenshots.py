#!/usr/bin/env python3
"""Rebuilds the screenshots in docs/screenshots from docs/screenshots/shots.toml.

Each [[shot]] is drawn by darxen-render (`<name>.png`, or `.gif` with
`frames`), by the app itself (`<name>-app.png`, an integration test that
replays the event as live), or both. Shots of archived events need the event
fetched (`darxen-archive fetch <slug>`); those not fetched are skipped.

The `android` view (only for shots that list it) is the Play Store's: the
same test in the Android app on a USB-connected phone, written to
`play/<name>.png`. The events' files are pushed to the app's own external
directory first (only those not already there), so the app must be
installed.

    tools/screenshots.py                     # every shot, render and app views
    tools/screenshots.py ian-2022 moore      # shots of these events, or with these names
    tools/screenshots.py --views render      # darxen-render only
    tools/screenshots.py --views android     # the store's, from the phone
    tools/screenshots.py --list              # the shots, and which can be made

The archive is --archive, else $DARXEN_ARCHIVE's root, else ../archive
beside the repository. Needs Python 3.11+, cargo, and flutter on PATH for
the app's shots (Linux desktop), and adb for the phone's.
"""

from __future__ import annotations

import argparse
import base64
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib
from dataclasses import dataclass, field
from datetime import datetime, timedelta, timezone
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
CONFIG = REPO / "docs" / "screenshots" / "shots.toml"
VIEWS = ("render", "app", "android")
DEFAULT_VIEWS = ("render", "app")
PACKAGE = "org.darxen.darxen"
# The app's external files directory: `adb shell` can write it, and the app
# reads it without a storage permission. The app makes it when it starts, so
# that the app owns it; uninstalling the app deletes it.
DEVICE_FILES = f"/storage/emulated/0/Android/data/{PACKAGE}/files"
DEVICE_ARCHIVE = f"{DEVICE_FILES}/archive"


@dataclass
class Shot:
    name: str
    event: str | None = None
    input: str | None = None
    site: str | None = None
    product: str = "N0Q"
    at: str | None = None
    size: tuple[int, int] = (1280, 800)
    dpr: float = 1.0
    insets: tuple[int, int] = (0, 0)
    zoom: float = 1.0
    center_km: tuple[float, float] = (0.0, 0.0)
    frames: int | None = None
    warnings: bool = True
    storms: bool = True
    annotations: bool = True
    legend: bool = True
    views: list[str] = field(default_factory=lambda: list(DEFAULT_VIEWS))
    render_args: list[str] = field(default_factory=list)

    def matches(self, wanted: list[str]) -> bool:
        return not wanted or any(w == self.name or w == self.event or (self.event or "").startswith(w + "-") for w in wanted)


KEYS = {
    "name", "event", "input", "site", "product", "at", "size", "zoom", "center-km",
    "frames", "warnings", "storms", "annotations", "legend", "views", "render-args", "dpr", "insets",
}


def load_shots(path: Path) -> list[Shot]:
    config = tomllib.loads(path.read_text())
    defaults = config.get("defaults", {})
    shots = []
    for raw in config.get("shot", []):
        table = {**defaults, **raw}
        unknown = set(table) - KEYS
        if unknown:
            sys.exit(f"{path}: shot {raw.get('name')}: unknown keys {sorted(unknown)}")
        if "name" not in table or ("event" in table) == ("input" in table):
            sys.exit(f"{path}: every shot needs a name and one of event or input: {raw}")
        views = table.get("views", list(DEFAULT_VIEWS))
        if not set(views) <= set(VIEWS):
            sys.exit(f"{path}: shot {table['name']}: views are {VIEWS}")
        if "input" in table and set(views) & {"app", "android"}:
            sys.exit(f"{path}: shot {table['name']}: the app's views need an event")
        width, height = table.get("size", (1280, 800))
        top, bottom = table.get("insets", (0, 0))
        shots.append(
            Shot(
                name=table["name"],
                event=table.get("event"),
                input=table.get("input"),
                site=table.get("site"),
                product=table.get("product", "N0Q").upper(),
                at=table.get("at"),
                size=(int(width), int(height)),
                dpr=float(table.get("dpr", 1.0)),
                insets=(int(top), int(bottom)),
                zoom=float(table.get("zoom", 1.0)),
                center_km=tuple(float(v) for v in table.get("center-km", (0, 0))),
                frames=table.get("frames"),
                warnings=table.get("warnings", True),
                storms=table.get("storms", True),
                annotations=table.get("annotations", True),
                legend=table.get("legend", True),
                views=list(views),
                render_args=list(table.get("render-args", [])),
            )
        )
    names = [s.name for s in shots]
    if len(set(names)) != len(names):
        sys.exit(f"{path}: shot names repeat")
    return shots


def archive_root(arg: str | None) -> Path:
    if arg:
        return Path(arg).resolve()
    env = os.environ.get("DARXEN_ARCHIVE", "").strip()
    if env:
        root = Path(env).resolve()
        return root.parent if (root / "event.json").exists() else root
    return (REPO.parent / "archive").resolve()


def event_focus(event_dir: Path) -> str:
    return json.loads((event_dir / "event.json").read_text())["focus"]


def event_sites(event_dir: Path) -> list[str]:
    return json.loads((event_dir / "event.json").read_text())["sites"]


def run(cmd: list[str], cwd: Path, dry_run: bool, tries: int = 3) -> bool:
    """Runs `cmd`, trying again after a failure (IEM's warnings, a busy
    archive); whether it succeeded."""
    print("+", " ".join(cmd), flush=True)
    if dry_run:
        return True
    for attempt in range(1, tries + 1):
        if subprocess.run(cmd, cwd=cwd).returncode == 0:
            return True
        if attempt < tries:
            print(f"failed; trying again ({attempt + 1}/{tries})", file=sys.stderr, flush=True)
            time.sleep(5 * attempt)
    return False


def render(shot: Shot, root: Path, out: Path, renderer: Path, dry_run: bool) -> Path | None:
    target = out / f"{shot.name}.{'gif' if (shot.frames or 1) > 1 else 'png'}"
    cmd = [str(renderer)]
    if shot.event:
        cmd += ["--archive", str(root / shot.event), "--product", shot.product]
        if shot.at:
            cmd += ["--at", shot.at]
        if shot.site:
            cmd += ["--site", shot.site]
        if shot.warnings:
            cmd += ["--live-warnings"]
        if shot.storms:
            cmd += ["--storms"]
    else:
        cmd += [str(REPO / shot.input)]
    if shot.frames:
        cmd += ["--frames", str(shot.frames)]
    cmd += [
        "--size", f"{shot.size[0]}x{shot.size[1]}",
        "--zoom", str(shot.zoom),
        "--center-km", f"{shot.center_km[0]},{shot.center_km[1]}",
        "--overlays-dir", str(REPO / "app" / "assets" / "shapefiles"),
        "--time", "utc",
        "-o", str(target),
    ]
    if not shot.annotations:
        cmd += ["--no-annotations"]
    if not shot.legend:
        cmd += ["--no-legend"]
    cmd += shot.render_args
    return target if run(cmd, REPO, dry_run) else None


def by_replay(shots: list[Shot], root: Path) -> dict[tuple[str, str], list[Shot]]:
    """The shots grouped by event and time: the replay is set once per
    process, so each group is one run of the app."""
    groups: dict[tuple[str, str], list[Shot]] = {}
    for shot in shots:
        at = shot.at or event_focus(root / shot.event)
        groups.setdefault((shot.event, at), []).append(shot)
    return groups


def shot_listing(group: list[Shot], sites: list[str], output) -> dict:
    """The integration test's shot list (see screenshots_test.dart)."""
    return {
        "shots": [
            {
                "name": s.name,
                "site": (s.site or sites[0]).upper(),
                "product": s.product,
                "zoom": s.zoom,
                "center_km": list(s.center_km),
                "size": list(s.size),
                "dpr": s.dpr,
                "insets": list(s.insets),
                "storms": s.storms,
                "output": str(output(s)),
            }
            for s in group
        ]
    }


def app_shots(shots: list[Shot], root: Path, out: Path, dry_run: bool) -> tuple[list[Path], list[str]]:
    """One `flutter test` per event and time: the pictures made, and the
    shots that failed."""
    groups = by_replay(shots, root)
    made, failed = [], []
    flutter = shutil.which("flutter") or "flutter"
    with tempfile.TemporaryDirectory(prefix="darxen-shots-") as tmp:
        for i, ((event, at), group) in enumerate(groups.items()):
            listing = shot_listing(group, event_sites(root / event), lambda s: out / f"{s.name}-app.png")
            spec = Path(tmp) / f"shots-{i}.json"
            spec.write_text(json.dumps(listing, indent=2))
            ok = run(
                [
                    flutter, "test", "integration_test/screenshots_test.dart", "-d", "linux",
                    f"--dart-define=DARXEN_ARCHIVE={root / event}",
                    f"--dart-define=DARXEN_CLOCK={at}",
                    f"--dart-define=DARXEN_SHOTS={spec}",
                ],
                REPO / "app",
                dry_run,
                tries=2,
            )
            if ok:
                made += [Path(s["output"]) for s in listing["shots"]]
            else:
                failed += [f"{s['name']} (app)" for s in listing["shots"]]
    return made, failed


def choose_device(wanted: str | None, adb_devices: str) -> str:
    """The phone to use: `wanted` (--device or $ANDROID_SERIAL), else the
    only one in `adb devices`' output. Exits with the reason when there's
    none, or more than one."""
    if wanted:
        return wanted
    ready, other = [], []
    for line in adb_devices.splitlines()[1:]:
        parts = line.split()
        if len(parts) >= 2:
            (ready if parts[1] == "device" else other).append(f"{parts[0]} ({parts[1]})")
    if len(ready) == 1:
        return ready[0].split()[0]
    if not ready:
        why = f"; not ready: {', '.join(other)}" if other else ""
        sys.exit(f"no Android device connected (adb devices){why}")
    sys.exit(f"more than one Android device: {', '.join(ready)}; pick one with --device or $ANDROID_SERIAL")


def adb(device: str, *args: str, capture: bool = True) -> str:
    result = subprocess.run(["adb", "-s", device, *args], capture_output=capture, text=True)
    if result.returncode != 0:
        sys.exit(f"adb {' '.join(args)} failed: {(result.stderr or result.stdout or '').strip()}")
    return result.stdout if capture else ""


def phone_version_code() -> int:
    """The phone flavour's versionCode: ten times the pubspec's build number."""
    for line in (REPO / "app" / "pubspec.yaml").read_text().splitlines():
        if line.startswith("version:"):
            return int(line.split("+", 1)[1]) * 10
    sys.exit("app/pubspec.yaml has no version")


def check_installed(device: str, flavor: str) -> None:
    """Stops unless the app is installed and `flutter drive` can update it in
    place: when an install fails it uninstalls, deleting the pushed events."""
    dump = adb(device, "shell", "dumpsys", "package", PACKAGE)
    codes = [int(w.split("=", 1)[1]) for w in dump.split() if w.startswith("versionCode=")]
    if not codes:
        sys.exit(f"{PACKAGE} isn't installed on {device}: install it first (cd app && flutter run --flavor {flavor})")
    wanted = phone_version_code() + (1 if flavor == "auto" else 0)
    if max(codes) > wanted:
        sys.exit(
            f"{device} has versionCode {max(codes)} installed, newer than the {flavor} build's {wanted}: "
            f"flutter drive would uninstall it, deleting the pushed events. Uninstall it first "
            f"(adb uninstall {PACKAGE}), or pass --flavor auto"
        )
    if not has_files_dir(device):
        # Made by adb instead, it would belong to the shell, unreadable by the app.
        adb(device, "shell", "am", "start", "-W", "-n", f"{PACKAGE}/.MainActivity")
        adb(device, "shell", "am", "force-stop", PACKAGE)
        if not has_files_dir(device):
            sys.exit(f"{PACKAGE} didn't make {DEVICE_FILES} when started: is the installed build older than this checkout?")


def has_files_dir(device: str) -> bool:
    return subprocess.run(["adb", "-s", device, "shell", "test", "-d", DEVICE_FILES]).returncode == 0


# A replay shows each product's scans up to the simulated now, and the loop
# is 12 frames: a few more in case of a gap.
FRAMES_PER_PRODUCT = 14
# A file is named for when it was archived, a little after its scan started
# (the time the replay goes by): take the files just after `at` too.
ARCHIVE_LAG = timedelta(minutes=10)


def parse_time(text: str) -> datetime:
    """`2022-09-28T19:05Z` (or with seconds, or an offset) as UTC."""
    return datetime.fromisoformat(text.replace("Z", "+00:00")).astimezone(timezone.utc)


def archived_time(path: Path) -> datetime | None:
    """`KTLX_N0Q_20130520_185100.l3`'s time."""
    parts = path.stem.split("_")
    try:
        return datetime.strptime("_".join(parts[-2:]), "%Y%m%d_%H%M%S").replace(tzinfo=timezone.utc)
    except ValueError:
        return None


def needed_files(event_dir: Path, times: list[datetime]) -> list[Path]:
    """The event's files that replays at `times` can show: in each product's
    directory, the newest FRAMES_PER_PRODUCT at or before each time and any
    up to ARCHIVE_LAG after it, and every file that isn't a scan
    (`event.json`)."""
    wanted: set[Path] = set()
    scans: dict[Path, list[tuple[datetime, Path]]] = {}
    for path in event_dir.rglob("*"):
        if not path.is_file():
            continue
        when = archived_time(path) if path.suffix == ".l3" else None
        if when is None:
            wanted.add(path)
        else:
            scans.setdefault(path.parent, []).append((when, path))
    for files in scans.values():
        files.sort()
        for at in times:
            before = [p for when, p in files if when <= at]
            wanted.update(before[-FRAMES_PER_PRODUCT:])
            wanted.update(p for when, p in files if at < when <= at + ARCHIVE_LAG)
    return sorted(wanted)


def push_event(device: str, event_dir: Path, times: list[datetime], dry_run: bool) -> int:
    """Copies the files the replays at `times` need (needed_files) that the
    phone doesn't have (by size) to DEVICE_ARCHIVE/<slug>: how many it
    copied."""
    remote = f"{DEVICE_ARCHIVE}/{event_dir.name}"
    listing = adb(device, "shell", f"test -d {remote} && find {remote} -type f -exec stat -c '%s %n' {{}} + ; true")
    there = {}
    for line in listing.splitlines():
        size, _, name = line.partition(" ")
        if name.startswith(remote + "/"):
            there[name[len(remote) + 1:]] = int(size)
    missing: dict[str, list[Path]] = {}
    for path in needed_files(event_dir, times):
        rel = path.relative_to(event_dir).as_posix()
        if there.get(rel) != path.stat().st_size:
            missing.setdefault(str(Path(rel).parent), []).append(path)
    count = sum(len(files) for files in missing.values())
    if not count:
        print(f"{event_dir.name}: already on {device}", flush=True)
        return 0
    print(f"{event_dir.name}: pushing {count} files to {remote}", flush=True)
    if dry_run:
        return count
    dirs = [remote if d == "." else f"{remote}/{d}" for d in missing]
    adb(device, "shell", "mkdir", "-p", *dirs)
    for target, (_, files) in zip(dirs, missing.items()):
        for i in range(0, len(files), 200):
            adb(device, "push", *(str(f) for f in files[i:i + 200]), target + "/")
    return count


def android_shots(
    shots: list[Shot], root: Path, out: Path, device: str, flavor: str, dry_run: bool
) -> tuple[list[Path], list[str]]:
    """One `flutter drive` on the phone per event and time: the pictures
    made, and the shots that failed."""
    groups = by_replay(shots, root)
    if not dry_run:
        check_installed(device, flavor)
    for event in sorted({event for event, _ in groups}):
        push_event(device, root / event, [parse_time(at) for e, at in groups if e == event], dry_run)
    made, failed = [], []
    flutter = shutil.which("flutter") or "flutter"
    for (event, at), group in groups.items():
        listing = shot_listing(group, event_sites(root / event), lambda s: out / "play" / f"{s.name}.png")
        inline = base64.b64encode(json.dumps(listing).encode()).decode()
        ok = run(
            [
                flutter, "drive",
                "--driver", "test_driver/screenshots.dart",
                "--target", "integration_test/screenshots_test.dart",
                "-d", device, "--flavor", flavor, "--profile",
                # Otherwise it uninstalls the app afterwards, deleting the pushed events.
                "--keep-app-running",
                f"--dart-define=DARXEN_ARCHIVE={DEVICE_ARCHIVE}/{event}",
                f"--dart-define=DARXEN_CLOCK={at}",
                f"--dart-define=DARXEN_SHOTS_JSON={inline}",
            ],
            REPO / "app",
            dry_run,
            tries=2,
        )
        if not dry_run:
            adb(device, "shell", "am", "force-stop", PACKAGE)
        if ok:
            made += [Path(s["output"]) for s in listing["shots"]]
        else:
            failed += [f"{s['name']} (android)" for s in listing["shots"]]
    return made, failed


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("only", nargs="*", help="shot names or event slugs (`moore` for moore-2013); all when none")
    parser.add_argument("--views", default=",".join(DEFAULT_VIEWS), help="render, app, android: default render,app")
    parser.add_argument("--device", help="the Android device's serial: default $ANDROID_SERIAL, or the only one")
    parser.add_argument("--flavor", choices=("phone", "auto"), default="phone", help="the Android build (phone)")
    parser.add_argument("--config", default=str(CONFIG), help=f"default {CONFIG.relative_to(REPO)}")
    parser.add_argument("--archive", help="the archive root (holding events.toml and the events)")
    parser.add_argument("--out", help="where the pictures go: default beside the config")
    parser.add_argument("--list", action="store_true", help="list the shots and stop")
    parser.add_argument("--dry-run", action="store_true", help="print the commands only")
    args = parser.parse_args()

    views = [v.strip() for v in args.views.split(",") if v.strip()]
    if not views or not set(views) <= set(VIEWS):
        parser.error(f"--views: {VIEWS}")
    config = Path(args.config).resolve()
    out = Path(args.out).resolve() if args.out else config.parent
    root = archive_root(args.archive)
    shots = [s for s in load_shots(config) if s.matches(args.only)]
    if not shots:
        sys.exit(f"no shots match {args.only}")

    def fetched(shot: Shot) -> bool:
        return shot.event is None or (root / shot.event / "event.json").exists()

    if args.list:
        for s in shots:
            state = "" if fetched(s) else f"  (not fetched: darxen-archive fetch {s.event})"
            print(f"{s.name:<32} {s.event or s.input:<20} {s.product:<5} {','.join(s.views)}{state}")
        return 0

    missing = sorted({s.event for s in shots if not fetched(s)})
    for event in missing:
        print(f"skipping {event}: not in {root} (darxen-archive fetch {event})", file=sys.stderr)
    shots = [s for s in shots if fetched(s)]
    out.mkdir(parents=True, exist_ok=True)
    made: list[Path] = []
    failed: list[str] = []

    to_render = [s for s in shots if "render" in views and "render" in s.views]
    if to_render:
        if not run(["cargo", "build", "--release", "-p", "darxen_render", "--bin", "darxen-render"], REPO, args.dry_run, 1):
            return 1
        renderer = REPO / "target" / "release" / "darxen-render"
        for shot in to_render:
            target = render(shot, root, out, renderer, args.dry_run)
            if target:
                made.append(target)
            else:
                failed.append(f"{shot.name} (render)")

    in_app = [s for s in shots if "app" in views and "app" in s.views]
    if in_app:
        pictures, broken = app_shots(in_app, root, out, args.dry_run)
        made += pictures
        failed += broken

    on_phone = [s for s in shots if "android" in views and "android" in s.views]
    if on_phone:
        wanted = args.device or os.environ.get("ANDROID_SERIAL", "").strip() or None
        listed = "" if wanted else subprocess.run(["adb", "devices"], capture_output=True, text=True).stdout
        device = choose_device(wanted, listed)
        pictures, broken = android_shots(on_phone, root, out, device, args.flavor, args.dry_run)
        made += pictures
        failed += broken

    print(f"{len(made)} pictures in {out}" + (f"; skipped {', '.join(missing)}" if missing else ""))
    if failed:
        print(f"failed: {', '.join(failed)}", file=sys.stderr)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
