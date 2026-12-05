#!/usr/bin/env python3
"""Rebuilds the screenshots in docs/screenshots from docs/screenshots/shots.toml.

Each [[shot]] is drawn by darxen-render (`<name>.png`, or `.gif` with
`frames`), by the app itself (`<name>-app.png`, an integration test that
replays the event as live), or both. Shots of archived events need the event
fetched (`darxen-archive fetch <slug>`); those not fetched are skipped.

    tools/screenshots.py                     # every shot, both views
    tools/screenshots.py ian-2022 moore      # shots of these events, or with these names
    tools/screenshots.py --views render      # darxen-render only
    tools/screenshots.py --list              # the shots, and which can be made

The archive is --archive, else $DARXEN_ARCHIVE's root, else ../archive
beside the repository. Needs Python 3.11+, cargo, and flutter on PATH for
the app's shots (Linux desktop).
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib
from dataclasses import dataclass, field
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
CONFIG = REPO / "docs" / "screenshots" / "shots.toml"
VIEWS = ("render", "app")


@dataclass
class Shot:
    name: str
    event: str | None = None
    input: str | None = None
    site: str | None = None
    product: str = "N0Q"
    at: str | None = None
    size: tuple[int, int] = (1280, 800)
    zoom: float = 1.0
    center_km: tuple[float, float] = (0.0, 0.0)
    frames: int | None = None
    warnings: bool = True
    storms: bool = True
    annotations: bool = True
    legend: bool = True
    views: list[str] = field(default_factory=lambda: list(VIEWS))
    render_args: list[str] = field(default_factory=list)

    def matches(self, wanted: list[str]) -> bool:
        return not wanted or any(w == self.name or w == self.event or (self.event or "").startswith(w + "-") for w in wanted)


KEYS = {
    "name", "event", "input", "site", "product", "at", "size", "zoom", "center-km",
    "frames", "warnings", "storms", "annotations", "legend", "views", "render-args",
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
        views = table.get("views", list(VIEWS))
        if not set(views) <= set(VIEWS):
            sys.exit(f"{path}: shot {table['name']}: views are {VIEWS}")
        if "input" in table and "app" in views:
            sys.exit(f"{path}: shot {table['name']}: the app's view needs an event")
        width, height = table.get("size", (1280, 800))
        shots.append(
            Shot(
                name=table["name"],
                event=table.get("event"),
                input=table.get("input"),
                site=table.get("site"),
                product=table.get("product", "N0Q").upper(),
                at=table.get("at"),
                size=(int(width), int(height)),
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


def app_shots(shots: list[Shot], root: Path, out: Path, dry_run: bool) -> tuple[list[Path], list[str]]:
    """One `flutter test` per event and time (the replay is set once per
    process): the pictures made, and the shots that failed."""
    groups: dict[tuple[str, str], list[Shot]] = {}
    for shot in shots:
        at = shot.at or event_focus(root / shot.event)
        groups.setdefault((shot.event, at), []).append(shot)
    made, failed = [], []
    flutter = shutil.which("flutter") or "flutter"
    with tempfile.TemporaryDirectory(prefix="darxen-shots-") as tmp:
        for i, ((event, at), group) in enumerate(groups.items()):
            sites = event_sites(root / event)
            listing = {
                "shots": [
                    {
                        "name": s.name,
                        "site": (s.site or sites[0]).upper(),
                        "product": s.product,
                        "zoom": s.zoom,
                        "center_km": list(s.center_km),
                        "size": list(s.size),
                        "storms": s.storms,
                        "output": str(out / f"{s.name}-app.png"),
                    }
                    for s in group
                ]
            }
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


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("only", nargs="*", help="shot names or event slugs (`moore` for moore-2013); all when none")
    parser.add_argument("--views", default=",".join(VIEWS), help="render, app, or both (the default)")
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
            print(f"{s.name:<24} {s.event or s.input:<28} {s.product:<5} {','.join(s.views)}{state}")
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

    print(f"{len(made)} pictures in {out}" + (f"; skipped {', '.join(missing)}" if missing else ""))
    if failed:
        print(f"failed: {', '.join(failed)}", file=sys.stderr)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
