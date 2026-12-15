# Darxen art

Darxen's icon and store art, as editable masters and one render script.
Every output in the tree is made by `tools/render-art.py` from the files
here, so a new pass of the art only swaps the masters and re-runs it.

![Contact sheet](contact-sheet.png)

The contact sheet (`--sheet`, above) shows, from the top:
- the launcher icon under circle, squircle and rounded-square masks, at 192, 96 and 48 px;
- the themed (monochrome) icon;
- `small.svg` at 32 and 16 px, at 4× and 1:1;
- the Play icon, rounded as Play shows it;
- the feature graphic.

## Re-rendering

```bash
python3 tools/render-art.py               # writes every output and lists them
python3 tools/render-art.py --check       # CI: a fresh render matches the committed files
python3 tools/render-art.py --sheet art/contact-sheet.png
```

**Dependencies.** The script needs Python 3 with Pillow, and `rsvg-convert` (Arch: `librsvg`; Debian: `librsvg2-bin`).

**`--check`.** It compares each image's size, colour mode and alpha, and text files exactly. It doesn't compare pixels, since anti-aliasing differs between librsvg versions.

**Brand colour: `#101418`.** It is:
- the adaptive icon's background layer;
- the splash screen;
- the fill of every square icon;
- the web manifest's theme colour.

It's defined in the script (`BRAND`); there's no SVG for it.

## Masters

| File | What it is |
| --- | --- |
| `icon/foreground.svg` | The full-colour disc on the 108 × 108 adaptive-icon canvas. The disc has radius 33, centred: the 66 dp safe circle. Its parts: the echo raster, an 80° sweep trail behind 3 o'clock, a vignette, and a grid of rings at R/3, 2R/3 and the rim, with 8 spokes. The banner overrides its `.grid` and `.rim` stroke widths. |
| `icon/monochrome.svg` | The themed-icon layer (Android 13+; only its alpha is used). It has radius 30, 2 rings and 8 spokes, a solid sweep wedge, and no echoes. |
| `icon/small.svg` | The icon for 32 px and below. It has the disc, echoes and rim, with one ring at R/2 and 4 spokes, at stroke 3. There's no sweep or vignette. |
| `icon/radar.png` | The echo raster: NWS reflectivity, the 2014 `background.png`. |
| `feature-graphic/feature-graphic.svg` | The 1024 × 500 Play banner: the 2014 banner without its disc, with "NEXRAD" mirrored (reads DARXEN) as a path. The script draws `foreground.svg` onto it with thinner strokes: the 108-unit canvas at 447 px, top-left (607, 28). |
| `feature-graphic/radar.png` | The banner's raster, the 2014 `banner_background.png`. |
| `legacy/2014/` | The 2014 Inkscape sources (`launcher.svg`, `feature_banner.svg`), their PNG exports, and the two rasters they link, for reference. The only change is that the banner's absolute href to `background.png` is now relative. |
| `darxen-icon.jpeg` | The 2026 radar-sweep concept that the web icons used before this art. No longer rendered. |

## Outputs

| Output | Size | Format | From | Rule it follows |
| --- | --- | --- | --- | --- |
| `app/android/app/src/main/res/mipmap-anydpi-v26/ic_launcher.xml` | | XML | script | Adaptive icon: background `@color/ic_launcher_background`, foreground and monochrome mipmaps |
| `…/res/values/ic_launcher_background.xml` | | XML | script | `#101418` |
| `…/res/mipmap-{mdpi,hdpi,xhdpi,xxhdpi,xxxhdpi}/ic_launcher_foreground.png` | 108 dp: 108, 162, 216, 324, 432 px | RGBA | foreground | Adaptive icon (below) |
| `…/res/mipmap-*/ic_launcher_monochrome.png` | 108 dp | RGBA | monochrome | Themed icons, Android 13+ |
| `…/res/mipmap-*/ic_launcher.png` | 48 dp: 48, 72, 96, 144, 192 px | RGBA | foreground, middle 72 dp | Launcher icon before API 26 |
| `…/res/values-v31/styles.xml`, `values-night-v31/styles.xml` | | XML | script | Android 12+ splash: brand background, the foreground as its 240 dp icon |
| `…/res/drawable/launch_background.xml`, `drawable-v21/…` | | XML | script | The launch screen before Android 12: brand colour, `ic_launcher` centred |
| `fastlane/metadata/android/en-US/images/icon.png` | 512 × 512 | RGBA | foreground, middle 90 dp on the brand colour | Play icon |
| `fastlane/metadata/android/en-US/images/featureGraphic.png` | 1024 × 500 | RGB | feature graphic + foreground | Play feature graphic |
| `app/web/icons/Icon-192.png`, `Icon-512.png` | 192, 512 | RGBA | foreground, middle 72 dp | Web manifest icons |
| `app/web/icons/Icon-maskable-192.png`, `Icon-maskable-512.png` | 192, 512 | RGBA | foreground, full 108 dp on the brand colour (disc 61%) | Web maskable icons |
| `app/web/favicon.png`, `web/site/public/favicon.png` | 32 | RGBA | small, middle 72 dp | Favicons |
| `web/site/public/icons/Icon-192.png`, `app/assets/icon/darxen-192.png` | 192 | RGBA | foreground, middle 72 dp | darxen.org; the About screen (`appIconAsset`) |
| `app/windows/runner/resources/app_icon.ico` | 16, 24, 32, 48, 64, 256 | ICO | small ≤ 32, else foreground; middle 72 dp | Windows |
| `app/linux/packaging/icons/hicolor/<px>x<px>/apps/org.darxen.darxen.png` | 16, 32, 48, 64, 128, 256, 512 | RGBA | small ≤ 32, else foreground; middle 72 dp | Linux: the hicolor theme set the `.desktop` file names (`Icon=org.darxen.darxen`); the 256 px one is also the window icon |
| `app/ios/Runner/Assets.xcassets/AppIcon.appiconset/*.png` | as its `Contents.json` lists | RGB | small ≤ 32, else foreground; middle 90 dp on the brand colour | iOS: full squares, no alpha |
| `app/macos/Runner/Assets.xcassets/AppIcon.appiconset/*.png` | as its `Contents.json` lists | RGBA | the same, on an 824/1024 rounded square (radius 185.4/1024), centred on transparent | macOS |
| `art/contact-sheet.png` | | RGB | everything | For comparing passes (`--sheet`) |

## Requirements

- **Adaptive icon.**
  - Layers are 108 × 108 dp. Launchers show the middle 72 dp through a mask of their choice, so keep what matters inside the central 66 dp circle.
  - The monochrome layer is used for Android 13+ themed icons.
- **Play icon.** 512 × 512, a 32-bit PNG of at most 1 MB. Play adds the rounded mask and the shadow, so the icon has neither.
- **Feature graphic.**
  - 1024 × 500, JPEG or a 24-bit PNG with no alpha, at most 15 MB.
  - Play may overlay a play button or the app name, so keep the main content away from the bottom and the edges.
  - No device frames.
- **Android 12+ splash.** With an icon background, the icon is 240 dp and must fit a 160 dp circle. The 108 dp foreground scales so the disc is about 147 dp.
- **Android Auto** uses the launcher icon; nothing extra is needed.
- **Web maskable icons.** What matters must fit inside the central 80% circle.
- **iOS.** Full squares with no alpha (the App Store rejects alpha); iOS rounds them itself.

## Credits

**Licence.** The art is the project's own work (2014, by Katie Wells), under the repository's licence (MIT or Apache-2.0).

**Radar imagery.** The echoes in it are NWS radar data: a U.S. Government work in the public domain, credited in `THIRD-PARTY.md`.
