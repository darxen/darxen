#!/usr/bin/env python3
"""Renders Darxen's icons and store art from the masters in art/.

    python3 tools/render-art.py               write every output (and list them)
    python3 tools/render-art.py --check       re-render to a temp dir and compare
    python3 tools/render-art.py --sheet F.png also write a contact sheet

Needs Python 3 with Pillow, and rsvg-convert (Arch: librsvg; Debian:
librsvg2-bin). Each SVG is rendered to PNG at its exact pixel size, then
composited, masked and written with Pillow. art/README.md maps every output
to its master and the platform rule it follows.

--check compares only each image's size, colour mode and whether it has
alpha (anti-aliasing differs between librsvg versions), and text outputs
exactly. It exits 1 on a mismatch or a missing file.
"""

import argparse
import json
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image, ImageDraw

ROOT = Path(__file__).resolve().parent.parent
ART = ROOT / "art"
ICON = ART / "icon"
APP = ROOT / "app"
RES = APP / "android/app/src/main/res"

# The background layer, the splash and every square icon's fill (also the
# web manifest's theme colour).
BRAND = "#101418"
BRAND_RGB = (0x10, 0x14, 0x18)

# At this size and below, icons come from small.svg.
SMALL_MAX_PX = 32

# The adaptive-icon canvas is 108 dp. Launchers show the middle 72; square
# icons (Play, iOS, macOS) show the middle 90, so the 66 dp disc fills 73%.
CANVAS_DP = 108
LAUNCHER_DP = 72
SQUARE_DP = 90

ANDROID_DENSITIES = {"mdpi": 1, "hdpi": 1.5, "xhdpi": 2, "xxhdpi": 3, "xxxhdpi": 4}

# The feature graphic's disc: the 108-unit canvas at 447 px, top-left
# (607, 28), centring the disc where the 2014 banner had it.
BANNER_ICON_PX = 447
BANNER_ICON_AT = (607, 28)
# Thinner strokes at banner size (icon units).
BANNER_CSS = """
.grid { stroke-width: 0.5 !important; }
.rim { stroke-width: 0.8 !important; }
"""

# macOS: Apple's grid, an 824/1024 rounded square of the brand colour.
MAC_SQUARE = 824 / 1024
MAC_RADIUS = 185.4 / 1024


def beside_images(svg: Path, tmp: Path) -> Path:
    """A folder in `tmp` holding copies of the images next to `svg`. librsvg
    loads images only from the SVG's own folder, so an edited copy of a
    master is written there with its relative hrefs unchanged."""
    folder = tmp / svg.parent.name
    if not folder.exists():
        folder.mkdir()
        for image in svg.parent.glob("*.png"):
            shutil.copy(image, folder)
    return folder


def rsvg(svg: Path, px: int, box_dp: float, tmp: Path, css: str | None = None) -> Image.Image:
    """`svg` rendered at `px` x `px`, showing its middle `box_dp` units."""
    text = svg.read_text()
    inset = (CANVAS_DP - box_dp) / 2
    if svg.parent == ICON:
        text = text.replace('viewBox="0 0 108 108"', f'viewBox="{inset} {inset} {box_dp} {box_dp}"', 1)
    src = beside_images(svg, tmp) / f"{svg.stem}-{px}-{box_dp}.svg"
    src.write_text(text)
    out = src.with_suffix(".png")
    cmd = ["rsvg-convert", "-w", str(px), "-h", str(px), "-o", str(out), str(src)]
    if css:
        sheet = tmp / "override.css"
        sheet.write_text(css)
        cmd[1:1] = ["-s", str(sheet)]
    subprocess.run(cmd, check=True)
    return Image.open(out).convert("RGBA")


class Renderer:
    def __init__(self, out: Path, tmp: Path):
        self.out = out
        self.tmp = tmp
        self.written: list[Path] = []

    def icon(self, px: int, box_dp: float) -> Image.Image:
        """The disc on transparent, from small.svg at small sizes."""
        master = ICON / ("small.svg" if px <= SMALL_MAX_PX else "foreground.svg")
        return rsvg(master, px, box_dp, self.tmp)

    def on_brand(self, px: int, box_dp: float = SQUARE_DP) -> Image.Image:
        """A full square of the brand colour with the disc on it (RGBA)."""
        square = Image.new("RGBA", (px, px), BRAND_RGB + (255,))
        square.alpha_composite(self.icon(px, box_dp))
        return square

    def mac(self, px: int) -> Image.Image:
        """Apple's rounded square of the brand colour, centred on transparent."""
        side = round(px * MAC_SQUARE)
        canvas = Image.new("RGBA", (px, px), (0, 0, 0, 0))
        mask = Image.new("L", (side, side), 0)
        ImageDraw.Draw(mask).rounded_rectangle((0, 0, side - 1, side - 1), radius=px * MAC_RADIUS, fill=255)
        tile = self.on_brand(side)
        tile.putalpha(mask)
        at = (px - side) // 2
        canvas.alpha_composite(tile, (at, at))
        return canvas

    def wrote(self, path: Path) -> None:
        if path not in self.written:
            self.written.append(path)

    def save(self, rel: str, image: Image.Image, mode: str = "RGBA", **kw) -> None:
        path = self.out / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        image.convert(mode).save(path, optimize=True, **kw)
        self.wrote(path)

    def text(self, rel: str, body: str) -> None:
        path = self.out / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(body)
        self.wrote(path)

    # -- The outputs ----------------------------------------------------------

    def android(self) -> None:
        res = RES.relative_to(ROOT)
        for name, scale in ANDROID_DENSITIES.items():
            layer = round(CANVAS_DP * scale)
            self.save(f"{res}/mipmap-{name}/ic_launcher_foreground.png", rsvg(ICON / "foreground.svg", layer, CANVAS_DP, self.tmp))
            self.save(f"{res}/mipmap-{name}/ic_launcher_monochrome.png", rsvg(ICON / "monochrome.svg", layer, CANVAS_DP, self.tmp))
            # API < 26: the middle 72 dp at 48 dp, on transparent.
            self.save(f"{res}/mipmap-{name}/ic_launcher.png", rsvg(ICON / "foreground.svg", round(48 * scale), LAUNCHER_DP, self.tmp))
        self.text(f"{res}/mipmap-anydpi-v26/ic_launcher.xml", ADAPTIVE_ICON)
        self.text(f"{res}/values/ic_launcher_background.xml", BACKGROUND_COLOR)
        self.text(f"{res}/values-v31/styles.xml", splash_styles(night=False))
        self.text(f"{res}/values-night-v31/styles.xml", splash_styles(night=True))
        for drawable in ("drawable", "drawable-v21"):
            self.text(f"{res}/{drawable}/launch_background.xml", LAUNCH_BACKGROUND)

    def play(self) -> None:
        images = "fastlane/metadata/android/en-US/images"
        # 32-bit RGBA, square, unrounded: Play adds the mask and shadow.
        self.save(f"{images}/icon.png", self.on_brand(512))
        self.save(f"{images}/featureGraphic.png", self.feature_graphic(), mode="RGB")

    def feature_graphic(self) -> Image.Image:
        src = ART / "feature-graphic/feature-graphic.svg"
        out = self.tmp / "feature-graphic.png"
        subprocess.run(["rsvg-convert", "-w", "1024", "-h", "500", "-o", str(out), str(src)], check=True)
        banner = Image.open(out).convert("RGBA")
        disc = rsvg(ICON / "foreground.svg", BANNER_ICON_PX, CANVAS_DP, self.tmp, css=BANNER_CSS)
        banner.alpha_composite(disc, BANNER_ICON_AT)
        # No alpha: flatten onto black, the banner's background.
        flat = Image.new("RGB", banner.size, (0, 0, 0))
        flat.paste(banner, mask=banner.getchannel("A"))
        return flat

    def web(self) -> None:
        for px in (192, 512):
            self.save(f"app/web/icons/Icon-{px}.png", self.icon(px, LAUNCHER_DP))
            # Maskable: the full canvas on the brand colour; the disc is 61%
            # of the width, inside the 80% safe circle.
            self.save(f"app/web/icons/Icon-maskable-{px}.png", self.on_brand(px, CANVAS_DP))
        favicon = self.icon(32, LAUNCHER_DP)
        self.save("app/web/favicon.png", favicon)
        self.save("web/site/public/favicon.png", favicon)
        icon192 = self.icon(192, LAUNCHER_DP)
        self.save("web/site/public/icons/Icon-192.png", icon192)
        # The About screen (`appIconAsset`).
        self.save("app/assets/icon/darxen-192.png", icon192)

    def windows(self) -> None:
        sizes = [16, 24, 32, 48, 64, 256]
        images = [self.icon(px, LAUNCHER_DP) for px in sizes]
        path = self.out / "app/windows/runner/resources/app_icon.ico"
        path.parent.mkdir(parents=True, exist_ok=True)
        images[-1].save(path, format="ICO", sizes=[(s, s) for s in sizes], append_images=images[:-1])
        self.wrote(path)

    def linux(self) -> None:
        # The hicolor theme set the .desktop file's `Icon=` names; the 256 px
        # one is also the window icon (app/linux/CMakeLists.txt installs it).
        for px in (16, 32, 48, 64, 128, 256, 512):
            self.save(f"app/linux/packaging/icons/hicolor/{px}x{px}/apps/org.darxen.darxen.png", self.icon(px, LAUNCHER_DP))

    def apple(self) -> None:
        # iOS: opaque full squares (the App Store rejects alpha).
        ios = "app/ios/Runner/Assets.xcassets/AppIcon.appiconset"
        for entry in json.loads((ROOT / ios / "Contents.json").read_text())["images"]:
            px = round(float(entry["size"].split("x")[0]) * int(entry["scale"].rstrip("x")))
            self.save(f"{ios}/{entry['filename']}", self.on_brand(px), mode="RGB")
        mac = "app/macos/Runner/Assets.xcassets/AppIcon.appiconset"
        files = {}
        for entry in json.loads((ROOT / mac / "Contents.json").read_text())["images"]:
            files[entry["filename"]] = round(float(entry["size"].split("x")[0]) * int(entry["scale"].rstrip("x")))
        for name, px in files.items():
            self.save(f"{mac}/{name}", self.mac(px))

    def all(self) -> None:
        self.android()
        self.play()
        self.web()
        self.windows()
        self.linux()
        self.apple()

    # -- The contact sheet ----------------------------------------------------

    def sheet(self, path: Path) -> None:
        """Android masks at 192/96/48, the themed row, the small sizes, the
        Play icon rounded as Play shows it, and the feature graphic."""
        bg = (0x2a, 0x2e, 0x33, 255)
        rows: list[list[Image.Image]] = []
        masks = {
            "circle": lambda d, s: d.ellipse((0, 0, s - 1, s - 1), fill=255),
            "squircle": lambda d, s: d.rounded_rectangle((0, 0, s - 1, s - 1), radius=s * 0.38, fill=255),
            "rounded": lambda d, s: d.rounded_rectangle((0, 0, s - 1, s - 1), radius=s * 0.2, fill=255),
        }
        for draw in masks.values():
            row = []
            for px in (192, 96, 48):
                # The launcher shows the middle 72 of the 108 dp layers.
                layer = Image.new("RGBA", (px, px), BRAND_RGB + (255,))
                layer.alpha_composite(rsvg(ICON / "foreground.svg", px, LAUNCHER_DP, self.tmp))
                mask = Image.new("L", (px, px), 0)
                draw(ImageDraw.Draw(mask), px)
                layer.putalpha(mask)
                row.append(layer)
            rows.append(row)
        themed = []
        for px in (192, 96, 48):
            tile = Image.new("RGBA", (px, px), (0, 0, 0, 0))
            mask = Image.new("L", (px, px), 0)
            ImageDraw.Draw(mask).ellipse((0, 0, px - 1, px - 1), fill=255)
            tile.paste((0x1f, 0x35, 0x2a, 255), mask=mask)
            glyph = rsvg(ICON / "monochrome.svg", px, LAUNCHER_DP, self.tmp).getchannel("A")
            tile.paste((0xb8, 0xf0, 0xc8, 255), mask=glyph)
            themed.append(tile)
        rows.append(themed)
        small = [self.icon(32, LAUNCHER_DP), self.icon(16, LAUNCHER_DP)]
        rows.append([im.resize((im.width * 4, im.height * 4), Image.NEAREST) for im in small] + small)
        play = self.on_brand(512)
        mask = Image.new("L", play.size, 0)
        ImageDraw.Draw(mask).rounded_rectangle((0, 0, 511, 511), radius=512 * 0.2, fill=255)
        play.putalpha(mask)
        graphic = self.feature_graphic().convert("RGBA")
        pad = 16
        grid_w = max(sum(im.width for im in r) + pad * (len(r) + 1) for r in rows)
        grid_h = sum(max(im.height for im in r) + pad for r in rows) + pad
        width = grid_w + play.width + pad
        height = max(grid_h, play.height + 2 * pad) + graphic.height + pad
        sheet = Image.new("RGBA", (max(width, graphic.width + 2 * pad), height), bg)
        y = pad
        for r in rows:
            x = pad
            for im in r:
                sheet.alpha_composite(im, (x, y))
                x += im.width + pad
            y += max(im.height for im in r) + pad
        sheet.alpha_composite(play, (grid_w, pad))
        sheet.alpha_composite(graphic, (pad, max(grid_h, play.height + 2 * pad)))
        sheet.convert("RGB").save(path, optimize=True)
        print(path.relative_to(ROOT) if path.is_relative_to(ROOT) else path)


ADAPTIVE_ICON = """<?xml version="1.0" encoding="utf-8"?>
<!-- Written by tools/render-art.py: don't edit. -->
<adaptive-icon xmlns:android="http://schemas.android.com/apk/res/android">
    <background android:drawable="@color/ic_launcher_background" />
    <foreground android:drawable="@mipmap/ic_launcher_foreground" />
    <monochrome android:drawable="@mipmap/ic_launcher_monochrome" />
</adaptive-icon>
"""

BACKGROUND_COLOR = f"""<?xml version="1.0" encoding="utf-8"?>
<!-- Written by tools/render-art.py: don't edit. -->
<resources>
    <color name="ic_launcher_background">{BRAND}</color>
</resources>
"""

LAUNCH_BACKGROUND = """<?xml version="1.0" encoding="utf-8"?>
<!-- Written by tools/render-art.py: don't edit. The launch screen before
     Android 12: the brand colour with the icon centred. -->
<layer-list xmlns:android="http://schemas.android.com/apk/res/android">
    <item android:drawable="@color/ic_launcher_background" />
    <item>
        <bitmap android:gravity="center" android:src="@mipmap/ic_launcher" />
    </item>
</layer-list>
"""


def splash_styles(night: bool) -> str:
    """Android 12+: the system splash in the brand colour with the disc. The
    108 dp foreground scales to the 240 dp splash icon (disc about 147 dp,
    inside the 160 dp circle). NormalTheme still comes from values/ and
    values-night/."""
    parent = "@android:style/Theme.Black.NoTitleBar" if night else "@android:style/Theme.Light.NoTitleBar"
    return f"""<?xml version="1.0" encoding="utf-8"?>
<!-- Written by tools/render-art.py: don't edit. -->
<resources>
    <style name="LaunchTheme" parent="{parent}">
        <item name="android:windowBackground">@drawable/launch_background</item>
        <item name="android:windowSplashScreenBackground">@color/ic_launcher_background</item>
        <item name="android:windowSplashScreenAnimatedIcon">@mipmap/ic_launcher_foreground</item>
        <item name="android:windowSplashScreenIconBackgroundColor">@color/ic_launcher_background</item>
    </style>
</resources>
"""


def describe(path: Path) -> tuple:
    """What --check compares: size, mode and alpha for images; text exactly."""
    if path.suffix in (".png", ".ico"):
        with Image.open(path) as im:
            sizes = tuple(sorted(im.info.get("sizes", ()))) if path.suffix == ".ico" else ()
            return (im.size, im.mode, "A" in im.getbands(), sizes)
    return (path.read_text(),)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--check", action="store_true", help="compare a fresh render with the committed files")
    parser.add_argument("--sheet", type=Path, help="also write a contact sheet here")
    args = parser.parse_args()
    if not shutil.which("rsvg-convert"):
        print("render-art: rsvg-convert is missing (Arch: librsvg; Debian: librsvg2-bin)", file=sys.stderr)
        return 1
    with tempfile.TemporaryDirectory() as tmp_name:
        tmp = Path(tmp_name)
        out = tmp / "out" if args.check else ROOT
        renderer = Renderer(out, tmp)
        renderer.all()
        if args.sheet:
            renderer.sheet(args.sheet.resolve())
        if not args.check:
            for path in renderer.written:
                print(path.relative_to(ROOT))
            return 0
        problems = 0
        for fresh in renderer.written:
            rel = fresh.relative_to(out)
            committed = ROOT / rel
            if not committed.exists():
                print(f"{rel}: missing", file=sys.stderr)
                problems += 1
            elif describe(committed) != describe(fresh):
                print(f"{rel}: differs (size, mode or alpha): run tools/render-art.py", file=sys.stderr)
                problems += 1
        print(f"{len(renderer.written)} outputs, {problems} problems")
        return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
