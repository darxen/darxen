
# Ready to implement

## SAILS cut labels and sub-0.5° tilts
- **Goal**:
  - Show which frames in a loop are SAILS / MESO-SAILS supplemental cuts, with a label in the overlay and a marker on the timeline, so the uneven spacing of a severe-weather loop makes sense.
  - Offer the below-0.5° tilts that four mountaintop radars publish, today unreachable, as their lowest and default tilt.
  - Loops keep showing every cut. A volume-only toggle is deferred until the labels have been tried (see Planning).
- **Background** (checked on the server 2026-11-24 by decoding the PDBs):
  - **SAILS cuts already arrive in the normal directory.** KRTX (VCP 215) writes both 0.5° cuts of each volume to `DS.p94r0`: elevation number 1, then the SAILS repeat at elevation number 7, about 3.5 min apart. Both carry the same volume scan number. The PDB's "volume scan time" (HW21–23) holds each **cut's** start time (23:19:36 then 23:23:15 within volume 13). No extra fetching is needed.
  - **`x`/`y`/`z` directories are tilts below 0.5°, not SAILS.** `DS.p94rx` exists only for `SI.kfsx`, `SI.kgjx`, `SI.kmax` and `SI.kmsx`. KMAX `NXQ` is −0.2° at elevation numbers 1 and 5 (it is the tilt that gets SAILS repeats there), while its `N0Q` 0.5° is an ordinary cut at elevation number 2. `ry`/`rz` were empty at the time of the check.
  - This replaces the old Planning item "SAILS / MESO-SAILS merged lowest-tilt loop", which assumed SAILS cuts lived in `x/y/z`.
- **Crate / File Targets**:
  - `crates/darxen_core/src/radar/summary.rs`: `FrameSummary` gains `vcp`, `volume_scan_number`, `elevation_number` and `elevation_deg`, all from the PDB with no decompression.
  - `crates/darxen_core/src/radar/raster.rs`: `RadarMetadata` gains `elevation_number`.
  - `crates/darxen_core/src/radar/cuts.rs` (new): `classify_cuts`.
  - `crates/darxen_core/src/annotation.rs`: an optional cut parameter.
  - `crates/darxen_fetch/src/catalog.rs`: tilts `X`/`Y`/`Z` and per-site availability.
  - `crates/darxen_mapprep/src/bin/radar-sites.rs`: under `--check-tgftp`, also record which sites have `x/y/z` directories.
  - `app/rust/src/api/live.rs` and `app/rust/src/api/animation.rs` (`list_radar_frames`): `LiveFrameInfo` gains `cut`.
  - `app/rust/src/api/annotation.rs`, `app/rust/src/api/products.rs`.
  - `crates/darxen_render/src/bin/darxen-render.rs`: GIF frames get labels.
  - `app/lib/widgets/radar_info_overlay.dart`, `app/lib/widgets/loop_control_bar.dart` (timeline markers) and the product toolbar's tilt menu.
  - New fixtures from the 2026-11-24 KRTX/KMAX downloads: `crates/darxen_core/tests/samples/sails-krtx-{base,supp}.sn` and `sub-half-kmax-nxq.sn`.
- **Technical Design**:
  - **Header fields**: `parse_summary` already reads the PDB. Expose HW18 `vcp`, HW20 `volume_scan_number`, HW29 `elevation_number`, and HW30 ÷ 10 as `elevation_deg` (`None` for products that aren't elevation-based). Add `elevation_number` to `RadarMetadata` too.
  - **Cut classification** (`darxen_core::radar::cuts`, pure): `classify_cuts(frames: &[CutKey]) -> Vec<CutKind>`.
    - `CutKey { scan_epoch, vcp, volume_scan_number, elevation_number, elevation_deg }`.
    - `CutKind` is `Base` | `Supplemental { index: u8 }` | `Unknown`.
    - Frames are grouped by `(vcp, round(elevation_deg × 10))`. Within a group, the smallest `elevation_number` seen is the base cut number, and any frame with a larger number is supplemental.
    - `index` counts supplemental cuts within the same volume: 1, 2 or 3 for MESO-SAILS. A volume is defined by `volume_scan_number`, plus a scan time within 15 min of the volume's base or earliest cut (volume numbers roll over 1–80).
    - Because the window-wide minimum is used, a supplemental cut is still recognised after its base cut has scrolled out of the window.
    - Frames with no elevation are `Unknown`, and so is a group with only one elevation number seen. With a single frame there's nothing to compare against, so its label is omitted rather than guessed.
    - A VCP change mid-window starts new groups automatically (the VCP is part of the key).
  - **Where it's computed**:
    - Live: in `api/live.rs` when building each `LiveUpdate`, from the cached frames' summaries. Read the first 4 KiB per file and memoize by path, so each file is read once.
    - Directories: in `list_radar_frames`.
    - Both fill `LiveFrameInfo.cut` (`base` | `supplemental` + index | `unknown`).
    - The CLI computes it over its frame list before encoding a GIF.
  - **Overlay**:
    - `annotate(meta, config, local, cut: Option<CutKind>)` appends `· SAILS` to the bottom-left product line for `Supplemental { index: 1 }`, and `· SAILS 2` / `· SAILS 3` for higher indices, e.g. `BR 0.5° · SAILS · max 53 dBZ`. Base and unknown cuts are unchanged.
    - The `VT` line already shows the cut's own time, because the PDB carries it.
    - The app passes the selected frame's `cut`. The CLI passes it per GIF frame, and passes `None` for single PNGs.
  - **Timeline**: supplemental slots get a 3 dp dot under the slot, in the slot's colour, with tooltip text `SAILS cut · 19:23:15Z`. Gap marks (`≈`) keep working: the median gap shrinks with SAILS, which is correct.
  - **Sub-0.5° tilts**:
    - `catalog::Tilt` gains `X`, `Y` and `Z` (ids `x`/`y`/`z`), ordered below `T0` with nominal angles `None`. The menu shows "Lowest (−0.2°)" once a frame has been seen, and "Below 0.5° (x)" before that.
    - Directories: `p94r{x,y,z}`, `p99v{x,y,z}`, `159x{x,y,z}`, `161c{x,y,z}`, `163k{x,y,z}` and `165h{x,y,z}`, matching the families that have them in the 2026-11-20 server listing (SRV, SW and TDWR have none).
    - Availability is **per site**: `SUB_HALF_DEGREE_SITES` is a static table in `catalog.rs`: KFSX, KGJX, KMAX and KMSX with `[X, Y, Z]`. The `radar-sites --check-tgftp` run regenerates it with one extra `LIST` of `DS.p94rx/` and fails if the table and the server disagree.
    - `available_choices` becomes `available_choices(network, icao)`, and the bridge's `available_products(icao)` already takes the ICAO.
    - **Default tilt** at those four sites is `X`. Elsewhere nothing changes.
    - `closest_choice` / `for_network`: switching from an `X` tilt to a site without one goes to `T0`, and switching to one of the four sites from `T0` stays on `T0`. Only `default_choice` picks `X`.
    - **Empty directories** (`y`/`z` were empty): the product selector's stale-tilt rule already marks them. Additionally, hide `Y`/`Z` from the menu while their directory has never yielded a frame this session (`NoFrames`). `X` is always shown at those sites.
  - **Aliases**: `NXQ`, `NYQ`, `NZQ`, `NXU`…, generated by the catalogue's existing `N<tilt><letter>` scheme.
- **Verification / Done Criteria**:
  - `cargo test -p darxen_core`:
    - `parse_summary` on the KRTX fixtures gives VCP 215, volume 13, and elevation numbers 1 and 7 at 0.5°. On KMAX NXQ it gives −0.2° at elevation number 1 or 5, matching the values decoded on 2026-11-24 and written into the test.
    - `classify_cuts` cases:
      - KRTX-like base/supplemental alternation;
      - a MESO-SAILS volume with 3 supplemental cuts (indices 1, 2, 3);
      - a base that has scrolled out (still supplemental);
      - volume-number rollover from 80 to 1;
      - a VCP change mid-window;
      - KMAX's 0.5° at elevation number 2 alone (`Base`, not SAILS);
      - a single frame (`Unknown`).
    - `annotate` adds `· SAILS` / `· SAILS 2` only for supplemental cuts.
  - `cargo test -p darxen_fetch`:
    - `available_choices(Wsr88d, "KMAX")` includes `X`/`Y`/`Z` and "KTBW" doesn't.
    - `default_choice` at KMAX is `X`.
    - `for_network`/`closest_choice` from `X` to KTBW gives `T0`.
    - The `NXQ` alias parses to `p94rx`.
  - CLI: `darxen-render <dir with the KRTX fixtures> -o /tmp/sails.gif` labels the supplemental frame `· SAILS`.
  - `cargo clippy --workspace --all-targets` is clean, `flutter_rust_bridge_codegen generate` succeeds, and `flutter test` passes:
    - the overlay shows the SAILS suffix for a supplemental `cut`;
    - the timeline draws dots only under supplemental slots, with the tooltip text;
    - the tilt menu at a fake KMAX lists "Below 0.5° (x)" first and selects it by default, and hides `Y`/`Z` after `NoFrames`.
  - GUI:
    - With `flutter run -d linux --dart-define=RADAR_FILE=live://KRTX/N0Q` (or any site in VCP 212/215 with SAILS during precipitation), alternate frames show `· SAILS` and timeline dots.
    - `live://KMAX/NXQ` and the tilt menu at KMAX show the −0.2° tilt as lowest.
    - Note in the commit if no SAILS site was active at test time; the fixtures cover the logic.



# Planning

## Known issues

Misc:
 * when resuming an animation while paused on the last frame, don't use the longer frame delay for that last frame the first time in the loop.

## New features

TODO:
 * unbounded frame history: database-backed archive beyond the 60-frame cache and the server's 251-slot ring, so long loops are possible (e.g. render a multi-day hurricane passage). Thin out or skip trivial clear-air / empty scans. Probably needs a historical source (NCEI / AWS Level III archive) for backfill. GUI: scale the loop window and scrub back to earlier storms.
 * favourite radar sites: star sites in the radar chooser, with a Favourites section above Recent, and favourites shown with a star on their map pips
 * cursor readout (GRLevel3 status bar): azimuth/range from the radar, value under the cursor (`RadarRaster::value_of`), beam height, lat/lon
 * settings screen with persisted preferences (overlay `AnnotationConfig`, map layers, default site/product), replacing the temporary dart-define and keyboard toggles
 * in-app animation export: write the trimmed loop range to GIF from the GUI (save dialog, or the share sheet on mobile), reusing `darxen_render::animation` through the bridge
 * radar smoothing with marching squares (+ gui toggle)
 * (maybe) volume-only loop toggle: hide SAILS supplemental cuts for an evenly spaced loop (key, toolbar control, CLI `--no-sails`), with the frame count meaning visible frames. Decide after trying the SAILS labels.
 * precipitation and derived radial products (GRLevel3's RAINFALL / DERIVED menus): DSP 138, DAA 170, DTA 172, DPR 176 (generic packet 28), DVL 134, EET 135, DHR 32, plus the 16-level OHP/THP/STP (78/79/80). Each needs a palette and legend, and accumulations need an "inches" unit setting. Add them as a third group under "More".
 * support for raster products
 * support for storm tracks
 * support for warning/watch polygons
 * support for displaying multiple products within a single viewport (side by side and quad layouts)
 * support for compositing multiple radar frames from nearby sites (including a nationwide collage view)
 * darxen.org website build and publish (cloudflare free static hosting)
 * darxen android app build
 * time-scaled playback for composite views (multiple sites, or several products from one site): a `FrameTiming` implementation where each frame's duration is proportional to the real gap between scans, with long gaps (outages, cadence changes) condensed to a frame or two. Single-site, single-product views stay on `UniformTiming`. Do this alongside compositing.
 * more animation export formats behind the `AnimationEncoder` trait: APNG (full colour), WebP, MP4 (via ffmpeg, for multi-day loops)
 * city names and radar site pips in CLI (`darxen-render`) output, reusing the app's label placement (sites before cities) and the bundled font from the metadata overlay
