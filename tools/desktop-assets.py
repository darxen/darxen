#!/usr/bin/env python3
"""Gives a Velopack channel's downloads friendly names.

`vpk pack` names the files people download after the pack ID
(`org.darxen.darxen.AppImage`, `org.darxen.darxen-win-Setup.exe`). This
renames them to `Darxen-linux.AppImage`, `Darxen-win-Setup.exe` and
`Darxen-win-Portable.zip`, and updates `assets.<channel>.json`, the list
`vpk upload` reads. The update feed (`releases.<channel>.json`) names only
the `.nupkg` packages, which keep their names.

Usage: desktop-assets.py <vpk output dir> <channel>
"""

import json
import sys
from pathlib import Path

PACK_ID = "org.darxen.darxen"


def friendly_name(name: str, channel: str) -> str:
    if name == f"{PACK_ID}.AppImage":
        return f"Darxen-{channel}.AppImage"
    prefix = f"{PACK_ID}-{channel}-"
    if name.startswith(prefix) and not name.endswith(".nupkg"):
        return f"Darxen-{channel}-{name[len(prefix):]}"
    return name


def main(out_dir: Path, channel: str) -> None:
    manifest = out_dir / f"assets.{channel}.json"
    assets = json.loads(manifest.read_text(encoding="utf-8-sig"))
    for asset in assets:
        old = asset["RelativeFileName"]
        new = friendly_name(old, channel)
        if new != old:
            (out_dir / old).rename(out_dir / new)
            asset["RelativeFileName"] = new
            print(f"{old} -> {new}")
    manifest.write_text(json.dumps(assets), encoding="utf-8")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(Path(sys.argv[1]), sys.argv[2])
