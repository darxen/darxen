# Ready to implement

## Radar smoothing

**Goal.** Add a "Smooth" switch. When it's on, each pixel is coloured from the value interpolated between the four nearest bins, not from the one bin it falls in. Echo edges and colour boundaries become smooth curves instead of stair-stepped blocks, at any zoom. Off is today's drawing. It applies to every polar and grid product except category products (HCA). It works in the app (all platforms, the car included) and in `darxen-render`.

**Why not marching squares.** Marching squares builds vector contours on the CPU for each colour band of each frame. They would then need triangulating, uploading and redrawing, and redoing for every product and every loop frame. Drawing each pixel from the bilinearly interpolated value gives the same isobands without any geometry: the boundary of each colour band is the bilinear isoline, which is a little smoother than marching squares' straight segments. That costs a few more texture reads in the fragment shader, and nothing per frame on the CPU.

**Prototype (done in planning, 2026-12-20).** A numpy port of the algorithm below drew Hurricane Ian at KTBW, 2022-09-28 19:21:40Z: super-res reflectivity (`TBW_N0B_…`) and velocity (`TBW_N0G_…`), the eyewall about 135 km south of the radar, at 9 px/km.
- Colour bands and echo edges became smooth curves. The zero-velocity line became a clean grey contour.
- Range-folded bins stayed crisp purple blocks, as intended.
- Single-bin speckle stays visible, stretched along the azimuth: a super-res bin is 0.25 km deep but about 1.2 km wide at 135 km. This is interpolation, not a blur or despeckle.

**The algorithm (the same in `radar.frag` and `radar.wgsl`).**
1. **Per-texel data in the level texture**, which today is level in R, with G and B always 0. Add:
   - **G, the smoothing code.** 0 is "not a value". For a value `v`, the code is `1 + round(254 × (v − lo) / (hi − lo))`, where `lo` and `hi` are the lowest and highest values on the frame's scale.

     Codes are linear in value, not in level, so it works for every scale. That includes the 16-level thresholds, DVL's log scale, and EET, whose topped levels (130–199) aren't in value order with the untopped ones. In value terms, interpolating EET between levels 24 and 140 must give 17 kft, not level 82.

     At most 254 steps over the scale's range is finer than any palette step. For example: 0.5 dBZ for N0B, 0.27 kft for EET, 0.31 kg/m² for DVL.
   - **B, the kind:** 0 for empty (`Level::Empty`), 255 for a value, 128 for a flag (`Level::RangeFolded`).
2. **Palette texture.**
   - **Flutter** (today 256 × 2: row 0 RGB, row 1 alpha in R) grows to 256 × 4. Row 2 is the RGB for each **code**, and row 3 that code's alpha in R. A code's colour is `value_color(family, lo + (code − 1) / 254 × (hi − lo))`.
   - **wgpu** (today 256 × 1, straight RGBA by level) grows to 256 × 2, with row 1 the RGBA for each code.
3. **Shader.** With `u_smooth` = 1 and the frame smoothable:
   - **Texel coordinates.** Find the fractional texel position, offset by half a texel so integers are texel centres:
     - polar: `fr = θ/2π × num_radials − 0.5`, wrapping rows modulo `num_radials`; `fb = range/max_range × num_bins − 0.5`, clamped to `[0, num_bins − 1]`;
     - grid: the column and row the same way, clamped.
   - **Read the four surrounding texels** (`texelFetch`-style, at their centres) with bilinear weights. Then:
     - `coverage` = the sum of weights of the non-empty texels (values and flags);
     - `wsum` = the sum of weights of the value texels;
     - `code` = the weighted sum of their G, divided by `wsum`.
   - **Choose the colour:**
     - if the **nearest** texel is a flag, draw it as today (the level palette): range folding stays crisp;
     - otherwise, if `coverage ≥ 0.5` and `wsum > 0`, draw the code palette at `round(code)`;
     - otherwise, transparent.

     That puts an echo's outline halfway between a filled bin and an empty one, as a smooth curve.
   - **Outside the range or grid:** transparent, as today.
   - `radar.frag` keeps its single exit point (flutter/flutter#190809).
4. **Not smoothable:** category products (`ValueScale::Categorical`: HCA). They always draw as today, and the switch shows as disabled for them.

**Files.**
- `crates/darxen_core/src/radar/raster.rs` and `palette.rs`:
  - `ValueScale::value_range()` → `(lo, hi)`, over the levels that classify as values; `None` for categorical.
  - `smoothing_codes(&ValueScale) -> Option<[u8; 256]>`: each level's code, with 0 for flags and empties; `None` when not smoothable.
  - `code_palette(family, &ValueScale) -> Vec<u8>`: 256 RGBA. Its alpha follows `value_color`, so VIL below 1 and precipitation traces stay transparent when interpolated too.
  - `RadarRaster` gains `smoothable: bool` and `code_palette_rgba`.
- `app/rust/src/api/radar.rs`:
  - `levels_to_rgba` fills G and B from the codes and kinds. The test that asserts G = B = 0 changes.
  - `RadarFrame` gains `smoothable` and `code_palette_rgba`.
- `app/shaders/radar.frag`: the `u_smooth` uniform and the algorithm above.
- `app/lib/widgets/radar_view.dart`:
  - `_splitPalette` builds the 256 × 4 texture.
  - `RadarSweepResource` sets `u_smooth` on each paint, from the switch and `frame.smoothable`, so toggling doesn't rebuild textures.
- `crates/darxen_render/src/radar.wgsl` and `gpu.rs`:
  - a `smooth` field in `View`;
  - the 256 × 2 palette;
  - the same algorithm with `textureLoad`. The level texture becomes `Rgba8Unorm`, if it's `R8Unorm` today, to carry G and B.
  - `darxen-render --smooth`, also for `--gif`.
- **The switch:**
  - `app/lib/src/app_prefs.dart`: `v1.smooth`, a bool, **off by default** on every platform. Off shows the bins as the radar measured them, as Darxen always has. A user who wants smooth turns it on once.
  - `RadarSourceController` (or a small `SmoothController` beside it, whichever fits how HD is held) owns the state.
  - `product_toolbar.dart`: a "Smooth" chip after the HD chip, with the same style and tooltip pattern. It's disabled for HCA, with the tooltip "Classes can't be blended". In the compact layout, put it in the same menu as HD. The `M` key toggles it (`S` is taken by sites).
  - The car follows the phone's `v1.smooth`; it has no switch of its own.
- **Unchanged:**
  - legends and annotations: a smoothed render needs no label, because the values and colours are the same scale;
  - the 3D view, which already samples bilinearly;
  - the cross-section;
  - the cursor readout item: when built, it reports the raw bin under the cursor, not the interpolated value.

**Tests.**
- **Rust:**
  - **Codes.** For each scale type, the lowest value level gets code 1 and the highest 255. Flags and empties get 0. Codes are monotonic in value. That covers Linear (N0B), ScaleOffset (ZDR), Thresholds (NCR), LogLinear (DVL) and EchoTops (EET, where levels 24 and 152 — untopped and topped 22 kft — share a code).
  - Categorical gives `None` and `smoothable = false`.
  - `code_palette`'s colour at a code matches `value_color` at that code's value.
- **`darxen_render` `render_test`:**
  - a synthetic 2 × 2 grid of values 10 and 50 dBZ, drawn with `smooth`, shows the 30 dBZ colour midway between the texel centres, and each texel's own colour at its centre;
  - a polar sweep's band boundary crosses azimuth row boundaries without a step;
  - a range-folded texel is drawn whole, with no blending;
  - a value next to an empty texel ends halfway between them;
  - an HCA frame renders identically with and without `smooth`;
  - the existing renders without `smooth` are byte-identical.
- **Flutter integration test**, beside the CR grid test through `radar.frag`: the same 2 × 2 grid with `u_smooth` = 1 matches the wgpu expectations. Also check the azimuth wrap: no seam at north between the last row and row 0.
- **`flutter test`:**
  - the chip toggles and persists `v1.smooth`;
  - `M` toggles;
  - the chip is disabled on HCA;
  - the car's frame uses the shared setting.

**Verification.**
- `cargo test --workspace`, clippy, the bridge's wasm32 typecheck, `flutter analyze` and `flutter test` / `integration_test -d linux`.
- CLI: `darxen-render` of the Ian volume (`--archive` or the bucket files above) with and without `--smooth`. Compare against the planning prototype: the eyewall bands are smooth, and range folding is crisp.
- GUI (Linux, web, Android): toggling is instant, with no texture rebuild; loops play at the same speed; zoomed far in, edges are curves. On a phone, check the frame rate while panning with smoothing on. It reads 4 texels, not 1, so it shouldn't drop noticeably; if it does, record the device.

## Precipitation: rate, 1-hour, 3-hour, 24-hour and storm total

**Goal.** Add the dual-pol precipitation estimates as a "Precipitation" group under More. There are two families:
- **Precipitation rate** (DPR 176): how hard it's raining or snowing now, in liquid inches per hour.
- **Precipitation** (accumulation): what fell over a period. Its periods sit in the tilt menu, the way composite reflectivity's ranges do: 1 hour (DAA 170), 3 hours (DU3, `173u1`), 24 hours ending 12Z (DU6, `173u3`) and storm total (DTA 172).

Values are in inches. Millimetres come with the settings screen.

**Measurements** (2026-12-19, KRTX volume 06:31:53Z, rain over western Washington and Oregon):

| Dir | Code | AWIPS | Packet | Radials × bins | Bin | Updates | Size (bzip2) | HW31–34 (scale, offset) | HW47 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `176pr` | 176 | DPR | 28 (generic) | 360 × 920 | 0.25 km | each volume | 112 KB (1.35 MB unpacked) | 1000, 0 | max rate, 0.001 in/h (2042) |
| `170aa` | 170 | DAA | 16 | 360 × 920 | 0.25 km | each volume | 85 KB | 3.938, 0.606 | max, 0.1 in (6) |
| `173u1` | 173 | DU3 | 16 | 360 × 920 | 0.25 km | hourly, about :10 | 93 KB | 2.003, 0.800 | max, 0.1 in (13) |
| `173u3` | 173 | DU6 | 16 | 360 × 920 | 0.25 km | daily, about 12:10Z | 103 KB | 0.615, 0.939 | max, 0.1 in (41) |
| `172dt` | 172 | DTA | 16 | 360 × 920 | 0.25 km | each volume | 92 KB | 0.25, 0 | max, 0.1 in (82) |

- **Values.** For 170, 172 and 173, a level is `(n − offset) / scale` in **hundredths of an inch**. HW36 is 255, and HW37 (leading flags) is 1, with level 0 meaning no data. The scale and offset change from product to product, with the maximum reported (ICD 2620001Y p. 3-37, Note A), so always read them from the header. Level 1 is a trace: 0.001 in for DAA, 0.04 in for DTA.
- **Periods come from the header, not the directory.** DUA is "user-selectable", so use its header for the period.
  - 173: HW27 is the end time in minutes after 00Z, and HW28 the duration in minutes. All five sites checked had 360/180 for `173u1` (3 hours to 06Z, rolling hourly) and 720/1440 for `173u3` (24 hours to 12Z).
  - 172: HW27/28 are the storm's start date and time (Julian date, minutes), Dec 16 13:19Z in the sample.
  - 170/172/173: HW48/49 are the end date and time.
- **DU6's newest frame is up to 24 hours old by design.** Its volume date is the day before (20806, against 20807 for the others).
- **Coverage.** All five are at 162 sites (every WSR-88D, including TJUA) and no TDWR.
- **Bucket keys** for the fixture volume: `RTX_DPR_2026_12_19_06_31_53`, `RTX_DAA_…_06_31_53`, `RTX_DTA_…_06_31_53`, `RTX_DU3_2026_12_19_06_10_21` and `RTX_DU6_2026_12_18_12_09_32`.

**Packet 28 (DPR), checked byte for byte against the sample.** Packet 28's halfwords are: the code, a reserved halfword, then a u32 byte length. That is followed by XDR data: 4-byte big-endian items, with strings as a u32 length plus bytes padded to 4. The ICD's Appendix E, Figures E-1 to E-4, describes the layout. In the sample it runs:
- name (`Digital Precipitation Rate (DPR)`), description;
- product code (176), type (1), generation time (Unix);
- radar name (`KRTX`), latitude, longitude and height (floats);
- volume time (Unix), elevation time, elevation angle (float);
- volume number, operating mode, VCP, elevation number, compression, size;
- the parameter count (0), with each parameter as two strings;
- the component count (1), then an XDR pointer array: length 1, a present flag of 1, then component type 1 (radial);
- the radial component:
  - description (`Rate Data array product output`), bin size in metres (250.0), range to the first bin centre in metres (125.0);
  - parameter count (0), radial count (360), then the array length again (360);
  - per radial: azimuth, elevation and width (floats), bin count (920), an attribute string (`type = ushort; Unit = inches/hour`), the array length (920), then 920 values. Each value is a 4-byte int.

Walking this consumes exactly the 1,346,648 decompressed bytes. The maximum value, 2042, matches HW47.

**Design.**
1. **Decode packet 28's radial component into ordinary radials** in `symbology.rs`. Add a `PACKET_GENERIC = 0x001C` arm with a small XDR reader that bounds-checks every length against the packet's own. Map the radial component to the same radial structure packet 16 produces, with `first_bin_km` taken from the range to the first bin minus half a bin. Anything else in packet 28 (other component types, events) goes in `skipped_packets`. The textures stay 8-bit, so quantise DPR's values when decoding:
   - level 0 = 0;
   - otherwise level = `min(255, 1 + round(v / 10))`, which is 0.01 in/h steps up to 2.54 in/h.

   Give the frame `ValueScale::ScaleOffset { scale: 100, offset: 1, first_data_level: 1, last_data_level: 255, factor: 1.0 }`. Rates past 2.54 in/h saturate in the texture, but the product line's maximum comes from HW47, so it stays exact.
2. **Value scale.** Give `ValueScale::ScaleOffset` a `factor` (1.0 for dual-pol). Read 170, 172 and 173 through the same HW31–38 path as dual-pol, with `factor: 0.01`, so values come out in inches.
3. **Products** (`product_info.rs`): add two families after `Vil`, `Precipitation` (accumulation) and `PrecipitationRate`, and a `PRECIPITATION` list for the More menu, like `WHOLE_VOLUME`.
   - Display names: "Precipitation", "Precipitation rate". Short names: `PRECIP`, `RATE`.
   - New units: `Inches` and `InchesPerHour`.
   - Rows, all `Shape::Radial { bin_size_km: 0.25 }`:
     - 170 `PRECIP` "Digital Accumulation Array";
     - 172 `PRECIP` "Digital Storm Total Accumulation";
     - 173 `PRECIP` "Digital User-Selectable Accumulation";
     - 176 `RATE` "Digital Instantaneous Precipitation Rate".
   - `MaxField::PrecipTenths` reads HW47 ÷ 10 in inches, and `MaxField::RateThousandths` reads HW47 ÷ 1000 in in/h.
   - `RadarMetadata` gains `period: Option<PrecipPeriod>`, with:
     - `Hours { hours, end }` for 170 (1 hour, ending at HW48/49) and 173 (HW28 ÷ 60, ending at HW48 date + HW27);
     - `StormTotal { start, end }` for 172 (HW27/28 to HW48/49).

     These are whole-volume families, so `elevation_deg` is already `None`: `metadata()` gives every whole-volume family `None` since the HR echo tops and VIL.
4. **Catalogue** (`catalog.rs`): add pseudo-tilts after `Volume`, with their ids and labels:
   - `Hour1` (`1h`, "1 hour");
   - `Hour3` (`3h`, "3 hours");
   - `Day` (`24h`, "24 hours");
   - `StormTotal` (`st`, "Storm total").

   The WSR-88D entries are:
   - `Precipitation`/`Hour1` → `170aa`, `DAA`;
   - `Hour3` → `173u1`, `DU3`;
   - `Day` → `173u3`, `DU6`;
   - `StormTotal` → `172dt`, `DTA`;
   - `PrecipitationRate`/`Volume` → `176pr`, `DPR`.

   Two directories share code 173, so anything that maps a code to an entry (`source.rs`'s code table, `for_code`-style lookups) must go by directory. Grep for these before relying on the code.
5. **Update periods.** Give `CatalogEntry` an `update: Update::{Volume, Hourly, Daily}`: `Hourly` for DU3, `Daily` for DU6, `Volume` for the rest. Carry it to the app (`TiltInfo`). `RadarSourceController` scales its two age rules by it:
   - the stale marker (`staleAfterSeconds`, 20 min) becomes 75 min for `Hourly` and 25 h for `Daily`;
   - the fresh gate accepts a cached newest frame within one period (plus that slack) for those products.

   Without this, DU6 always shows as stale and its cached frames are held back. The monitor's polling cadence clamp of [1, 12 min] doesn't change: a listing is cheap.
6. **Palettes** (`palette.rs`): use hard steps, like ET/VIL, with nothing drawn below the first stop. That hides the trace levels, which would otherwise colour the whole disc.
   - Accumulation, inches:

     | in | colour |
     | --- | --- |
     | 0.01 | `#AAEEAA` |
     | 0.10 | `#55CC55` |
     | 0.25 | `#22A022` |
     | 0.50 | `#0F6E0F` |
     | 0.75 | `#F0F000` |
     | 1.00 | `#F0B400` |
     | 1.50 | `#F07800` |
     | 2.00 | `#E00000` |
     | 2.50 | `#A00000` |
     | 3.00 | `#E000E0` |
     | 4.00 | `#9000C0` |
     | 6.00 | `#FFFFFF` |

   - Rate, in/h: the same colours at 0.01, 0.05, 0.10, 0.25, 0.50, 0.75, 1.0, 1.5, 2.0, 2.5, 3.0 and 4.0.

   The palettes aren't tied to reflectivity colours, so heavy rain reads as heavy at a glance whatever the reflectivity was.
7. **Annotations** (`annotation.rs`): format end and start times in the same zone and clock style as the scan time.
   - Product lines:
     - `PRECIP 1 h · max 0.6 in`;
     - `PRECIP 3 h to 22:00 PST · max 1.3 in`;
     - `PRECIP 24 h to 04:00 PST Dec 18 · max 4.1 in` (the date only when it isn't the scan's own);
     - `PRECIP storm total since 05:19 PST Dec 16 · max 8.2 in`;
     - `RATE · max 2.04 in/h`.
   - Legends: `IN` and `IN/H`, with a tick at each step.
   - No SAILS label: these are per volume.
8. **App.**
   - Add a "Precipitation" group to `moreProductGroups`, after "Whole volume", with `productDescriptions`:
     - Precipitation rate: "how hard it's raining or snowing now, as melted inches per hour";
     - Precipitation: "rain and melted snow over the period, estimated by the radar".
   - The tilt menu shows the period labels, and hides itself for the rate.
   - Switching into Precipitation starts at 1 hour. Switching back restores the last tilt (`_lastRadialTiltId`, as for the grids).
   - The bridge's `Family` gains both. `FrameInfo` carries the max and period, for the car card's detail (`max 0.6 in`).
   - Not in the car's product list.
9. **CLI.** `darxen-render --product DAA|DU3|DU6|DTA|DPR` works from files and `--live`.

**Fixtures.** `crates/darxen_core/tests/samples/dpr-176-sample.sn`, `daa-170-sample.sn`, `du3-173-sample.sn`, `du6-173-sample.sn` and `dta-172-sample.sn`, from the bucket keys above. That's about 500 KB in all; if that's too much for the repo, keep DPR, DAA and DU6.

**Data use.** These are about 3× the size of N0Q per frame. DPR and DAA are close to HD's size. Polled only while shown, like every product; no policy change.

**Out of scope:**
- millimetres (the settings screen);
- DHR 32;
- the legacy and retired precipitation products (see Planning);
- a "total rain over my location" readout (the cursor readout item covers values under the cursor).

**Tests.**
- **Packet 28.** The DPR fixture decodes to 360 radials of 920 bins of 0.25 km, with the first bin centred at 0.125 km, and with 185,501 non-zero bins. The highest quantised level is 205 (2.04 in/h), and the max is 2.042 in/h from HW47. A truncated packet, and a string length past the packet's end, are decode errors, not panics.
- **Scales.** DAA level 1 is 0.001 in, and level 255 is about 0.646 in. DTA level 205 is 8.2 in. Level 0 is empty everywhere, and values under 0.01 in are transparent.
- **Periods.**
  - DU3 is `Hours { 3, Dec 19 06:00Z }`;
  - DU6 is `Hours { 24, Dec 18 12:00Z }`;
  - DTA is `StormTotal { Dec 16 13:19Z, Dec 19 06:31Z }`.
- **Annotations.** The five product lines above, in UTC and in a local zone. The legends.
- **Catalogue.** KTBW offers both families and the four periods. TTPA offers neither. Each directory maps back to its own entry, despite the shared code 173.
- **Controller.** A DU6 frame 20 hours older than the site's newest reflectivity is neither stale nor held back by the fresh gate. A DAA frame 30 minutes behind is stale.
- **Flutter.** The More menu shows the group. The tilt menu lists the periods for Precipitation and hides for the rate. BR 1.3° → Precipitation → BR returns to 1.3°.

**Verification.**
- `cargo test --workspace`, clippy, the bridge's wasm32 typecheck, `flutter analyze` and `flutter test`.
- CLI, at a site with rain: renders of all five line up with BR. DTA's loop grows frame by frame. DU6's 12-frame loop steps a day at a time.
- In the GUI: More → Precipitation rate and Precipitation, each period, with legends, and with no "stale" badge on the 24-hour product.

# Planning

## Known issues

Misc:
 * loading darxen.org for the first time shows a confusing blank screen before the map loads
 * site names (and other map labels) can render under the product selector toolbar when they're near the top of the map view. Treat the toolbar (and the other overlay corners) as keep-out regions in label placement, or inset the label area.
 * 
 * a tapped mesocyclone can show nothing useful: seen at KEVX (2026-12-14 21:39Z), a sheet titled "Mesocyclone" whose one line is also just "Mesocyclone".
   - **Cause.** The 141 MD product labels a circulation with its ID only when its strength rank is at least 5: the RPG's display filter (ICD: "Minimum Display Filter Strength Rank", default 5). At 21:45Z, the 6 labelled circulations were exactly the ones ranked 5–7; the 5 ranked 4 had no label. `md_circulations` (`crates/darxen_core/src/storms.rs`) only takes an ID from the text right after a feature, and `md_rows` joins a circulation to its table row by that ID. So a weak circulation loses its rank and storm: it lands in the nearest cell if there's one, and otherwise becomes a "lone" mesocyclone that `mesoFact` (`app/lib/widgets/storm_details.dart`) can't describe. The table itself lists **every** circulation, with its `AZRAN` and `STM ID`.
   - **What the table offers.** The MD table names a storm (`STM ID`) for every circulation, ranked 4 and below included, and gives each one's `AZRAN`. Checked on two KEVX volumes (21:45Z and 21:51Z) by placing each row at its `AZRAN`: every drawn circulation had a row at its position. So the table is enough to link every circulation to its storm and its facts, with or without a label.
   - **Fix.**
     - **Link by position.** Match each unlabelled circulation to the table row at its position: the row's `AZRAN` against the feature's position, within a km or so. Then put it in the storm the row names, as labelled ones already are, so a storm with only weak circulations still says it has one.
     - **Show the row's facts:** strength rank (and `L` for a low core), low-level rotational velocity and ΔV, base and depth (kft), max rotational velocity and its height, TVS flag, motion and MSI.
     - **Show strength on the map.** Darxen draws every mesocyclone in `kStormMesoYellow` (`app/lib/widgets/storm_painter.dart`), only thicker for type 9, so a rank-4 circulation and a rank-9 one look alike. The strength rank is the algorithm's own measure of how strong a circulation is, and rank 5 is where the RPG starts labelling them. A colour step by rank (e.g. one colour below 5, another for 5 and up, a third for the strongest) would show which ones matter at a glance. Check the colours against the storm overlay's others (hail, TVS) and the reflectivity under them.
     - **Show elevated weak ones differently.** A rank < 5 circulation whose base is above the lowest elevation (no `<` on `BASE`, e.g. circulation 714 at 21:51Z: rank 4, base 9 kft) is the least likely to matter near the ground. A lighter symbol, e.g. a broken ring, would keep it from looking like the ones that do.
   - **If a circulation still has nothing to say,** don't make it tappable on its own. The circle sits right next to, or over, the storm cell's attributes and takes the tap instead.

## New features

TODO:
 * recent radar status messages, not just the newest: when a site's notices come in a cluster, show the earlier ones too. Seen at KTBW on 2026-12-14, when three messages came within 3 hours. The first said the radar was down and techs were working on it. The second said the cause was found and parts were ordered, with a wrong date. The third corrected that date: parts expected Dec 15 around 1400Z. The app showed only the correction. `DS.75ftm/SI.<site>/` keeps a ring of older messages: 157 at KTBW, back to 2019. Show the ones from the current cluster, e.g. messages within a day or so of the newest, newest first, below the status line or in its detail view. Their date headers come in mixed formats (`Message Date:  Dec 14 2026 13:53:05`, `MESSAGE DATE:  AUG 4 2020 12:33:00`).
 * archive viewing in the app: replaying past events is only a developer feature today (`--dart-define=DARXEN_ARCHIVE=…`, `darxen-archive fetch`). Give it a UI: an event browser (title, date, radars, a thumbnail from `docs/screenshots`), opening one replays it as live with the clock and speed controls, and a way back to live data. Bring back a label saying that what's shown is an archive, which was hidden on 2026-12-05 so store screenshots look like live data: it was the info box's last line, `Archive · Hurricane Ian landfall` (`archiveTag` in `app/lib/src/replay.dart`, removed with it). A browser could show it as a banner or chip instead. Events would need to be downloaded on demand (or a few bundled) rather than fetched by hand.
 * unbounded frame history: database-backed archive beyond the 60-frame cache and the server's 251-slot ring, so long loops are possible (e.g. render a multi-day hurricane passage). Thin out or skip trivial clear-air / empty scans. Probably needs a historical source (NCEI / AWS Level III archive) for backfill. GUI: scale the loop window and scrub back to earlier storms.
 * favourite radar sites: star sites in the radar chooser, with a Favourites section above Recent, and favourites shown with a star on their map pips
 * cursor readout (status bar): azimuth/range from the radar, value under the cursor (`RadarRaster::value_of`), beam height, lat/lon
 * settings screen with persisted preferences (overlay `AnnotationConfig`, map layers, default site/product), replacing the temporary dart-define and keyboard toggles
 * hide context-redundant labels (a settings toggle, maybe on by default in the live app): drop the date line under the scan time when that date is today in the shown time zone, and the frame position (`12/12` in `loopLabel`, `app/lib/widgets/radar_loop.dart`, and `compactLoopLabel` in `radar_info_overlay.dart`) when it adds nothing, e.g. stopped on the newest frame of an untrimmed loop. The app's clock and loop controls already say these things, so repeating them is clutter. Renders (`darxen-render` PNGs and GIFs, the in-app export) keep them: once a picture is saved or shared, no UI and no "now" is around it, so the date and frame position are part of what it records. Decide it in the app (it knows today's date), not in `darxen_core::annotation`, which stays clock-free.
 * in-app animation export: write the trimmed loop range to GIF from the GUI (save dialog, or the share sheet on mobile), reusing `darxen_render::animation` through the bridge
 * (maybe) volume-only loop toggle: hide SAILS supplemental cuts for an evenly spaced loop (key, toolbar control, CLI `--no-sails`), with the frame count meaning visible frames. Decide after trying the SAILS labels.
 * precipitation and derived radial products, what's left after the "High-resolution echo tops and VIL" and "Precipitation" specs:
   - DHR 32 (`32dhr`), digital hybrid scan reflectivity: the reflectivity the precipitation estimates are computed from. A candidate for the reflectivity family or the Precipitation group.
   - HHC 177 (`177hh`), hybrid hydrometeor classification: the classes the precipitation estimates use, on the same hybrid scan.
   - Skip:
     - OHA 169 (`169oh`): a 16-level copy of DAA's one-hour total.
     - 197 (`197rr`, AWIPS `NRR`): "Hybrid Scan Rain Rate Class" (SCN 24-11), which rain-rate relationship each bin used. It's a diagnostic of the estimates, not weather. Our ICD copies (Build 19/20) list 197 as reserved, so its class codes aren't documented. The KRTX sample of 2026-12-19 06:31Z had only 0, 30, 40, 70 and 90, with 30/40 near the radar, 70 out to about 200 km and 90 in a ring.
     - The legacy precipitation products, which stopped on 2026-10-06: DSP 138 (`138dp`) and OHP/THP/STP 78–80 (KRTX's newest files are 2026-10-06 20:19), and DPA 81 (volume date 2026-10-06). DOD 174 and DSD 175, which compare dual-pol against those, were last updated 2026-10-14 to 10-29 at the six sites checked.
 * melting layer overlay (166 ML, `166m0`…`166mb`, sub-0.5° `166mx`–`z` at four sites): contour packets `0x0802` (colour) and `0x0E03` (linked contour vectors), four contours per tilt (the melting layer's bottom and top, at the beam centre and edges). Draw them as rings over the matching tilt of any product: they show where the beam crosses the bright band, which explains odd CC/ZDR/HCA rings.
 * VAD wind profile (48 VWP, `48vwp`): packets 10 (axes), 8 (labels) and 4 (wind barbs) form a time-height chart of wind barbs, not a map. Show it as a side panel or popup per site, drawn from decoded barbs (height, direction, speed, RMS) rather than the packet's own layout.
 * the remaining products on tgftp, for completeness; low priority:
   - 113 CFC clutter filter control (`113f*`, 16-level radial, a technical product);
   - 82 SPD supplemental precipitation data, 62 SS storm structure and 74 RCM radar coded message (stand-alone tabular/alphanumeric, which our block parser doesn't read yet);
   - 152 RSL Archive III status (generic packet 28).
   - Skip: `00hml` (hydrologic XML, not radar), `00nnn`, `00rr2` (no radar sites), `00nll` (product 65, stale since 2023) and super-res `00n*b/g` (stale on tgftp; HD reads them from the AWS bucket).
 * watch boxes (tornado and severe thunderstorm watches) and other zone/county-based alerts: the NWS API gives these with `geometry: null` and a list of `affectedZones`/`geocode.SAME` county codes, so they need county shapes keyed by FIPS. Today `counties.shp` is written without its `.dbf`, so keep the GEOID in the map prep. Draw the watch counties with a fill (red for tornado, blue for severe), below the warning polygons. Builds on the warning polygons spec.
 * warning notifications: alert the user when a warning (tornado first; severe and flash flood opt-in) is issued for, or updated to cover, their location or a saved place. Decide it on the device, so no location leaves the phone: the worker fetches the national active warnings (`/alerts/active?event=Tornado%20Warning,…`, filtered by event type to keep it small, with no `point=` or `area=`) and tests the location against the polygons with the warning layer's own point-in-polygon. Android needs a periodic background worker for this; the web can only notify while a tab is open (Notifications API), unless we add a push service. Respect battery: poll only when the user opted in, and back off when there's no convective weather nearby. Don't replace official alerting: say so in the settings text, since Wireless Emergency Alerts and NOAA Weather Radio already do this. Android Auto: check whether the Car App Library's notification rules allow a heads-up for a tornado warning at the car's location. Depends on warning polygons, the location service and the settings screen.
 * precise location: ask for `ACCESS_FINE_LOCATION` alongside `ACCESS_COARSE_LOCATION`, so Android 12+'s prompt offers "Precise" or "Approximate" and the user picks. Approximate fixes can be off by a few kilometres, which makes the location dot's error circle large, and matters more for warning notifications. Keep working with an approximate-only grant. Geolocator's `LocationAccuracy` follows the grant; on the web the browser decides. No policy or data-safety change, since location stays on the device either way, but the policy's permission list already says "precise or approximate".
 * support for displaying multiple products within a single viewport (side by side and quad layouts)
 * support for compositing multiple radar frames from nearby sites (including a nationwide collage view)
 * **Map beyond the US: Canada, Mexico and the Caribbean, plus lakes and water.** The base map is US-only today: Census states and counties, and NWS AWIPS cities, highways and rivers (`tools/prepare-map-assets.sh`). Past the border, echoes sit on a blank background, with no coastline, roads or place names. That's why the Play listing leaves out Canada and Mexico, even though Toronto, Montreal, Ottawa, Windsor, Vancouver, Tijuana, Mexicali, Juárez and the Rio Grande cities are all within range of a US radar.
   - **Layers:**
     - Canadian provinces and Mexican states;
     - country borders and coastlines;
     - outlines of the Caribbean islands: Hispaniola (Haiti and the Dominican Republic), the Bahamas, Turks and Caicos, Cuba, the Virgin Islands and the Lesser Antilles, around the San Juan radar and the Florida radars;
     - lakes: the Great Lakes, and large inland lakes such as Okeechobee, Pontchartrain and the Great Salt Lake. Today only their shores where they're state lines show up;
     - Canadian and Mexican cities and major roads.
   - **Source:** Natural Earth (public domain) at 1:10m for the borders, coastlines, lakes and populated places, and possibly its roads layer. Check its detail against the Census 500k files where they meet at the border, and clip the Natural Earth layers to outside the US so the two don't double up. Credit it in `THIRD-PARTY.md`.
   - **Water colour:** a slightly different colour for oceans and lakes. The map draws only lines today (`LineSegments`, `lines.wgsl`), so this needs filled polygons: triangulated in `darxen_mapprep` (e.g. with `earcutr`) and drawn under the radar. Either:
     - fill land on an ocean-coloured background (the app's background becomes the ocean colour, and land polygons are drawn over it); or
     - fill water polygons (oceans and lakes) on today's background.

     Filling land is less geometry offshore, but the US land needs to come from a polygon layer too. Keep the contrast low, so echoes stay the most visible thing, and match `darxen-render`'s `DEFAULT_BACKGROUND`.
   - **Search:** the radar chooser searches US cities and ZIP codes only; add the Canadian and Mexican cities.
   - **Then list in Play:** add Canada and Mexico (and the Bahamas) to the countries once this ships.
 * Android Auto: weather radar on the car display, safely and compliantly. Android Auto only lets third-party apps use approved categories and templates (the Car App Library), with a limited set of interactions and no custom drawing while the car is moving. So find out whether a radar map qualifies (e.g. under the weather or navigation/POI categories, or with a map template, or as a parked-only experience), and design within the driver-distraction rules: glanceable, auto-updating, no fiddly controls, nothing animated that demands attention. Depends on the Android build.
 * **Play Store release path.** Publish the phone app to production. Android Auto follows on testing tracks, then production once it passes the car review. This replaces the old "darxen android app build" line: the Android build exists and runs on phones and the DHU. Steps, in order:
   1. **Play Console setup.**
      - **Account type.** It's a personal account from 2012. The rule that needs 12 testers for 14 days in a closed test only applies to personal accounts created after 13 Nov 2023, so production access isn't gated. A closed test is still worth running.
      - **The app.** Create it as a new app, `org.darxen.darxen`. The package name is permanent once uploaded.
        - The 2012 app, `me.kevinwells.darxen` (last versionCode 11, version 0.4.2, signing key still held), isn't on the store any more: its listing returns 404.
        - Publishing the rewrite as an update to it would keep its history and reviews, but would also keep the personal package name forever and mean importing the 2012 key into Play App Signing (PEPK export).
        - Recommended (not yet confirmed): a new listing under the darxen.org name. Keep the old key safe; it's only needed if the old listing is ever touched again.
      - **Signing.** Enroll in Play App Signing, with the upload key from the release-build spec.
   2. **Release build.** Done (ROADMAPPED: "Android release build"): `phone` and `auto` flavours, versionCodes `N*10` / `N*10+1`, upload-key signing from `android/key.properties`. Left for release day: create the upload key and `key.properties` (app/README.md "Release builds").
      - **Target SDK.** It already targets API 36, which is required for new apps from 31 Aug 2026.
      - **16 KB pages.** The 64-bit native libs are 16 KB-aligned; the 32-bit `armeabi-v7a` `libdarxen_bridge.so` is 4 KB, which Play allows (its 16 KB rule is for 64-bit code).
   3. **Must-haves before testers.**
      - The About screen and license notices: done (ROADMAPPED: "About screen and open-source license notices"). Checked on the phone and the web.
      - Frame-load errors with copyable details: done (ROADMAPPED: "Frame-load errors: a short message, with details to copy"). Checked on the phone in airplane mode.
      - Back gesture and screen edges: done (ROADMAPPED: "Back gesture and screen edges (targetSdk 36)"). Checked on the phone (3-button and gesture navigation, both landscapes) and on the emulator (360×640 dp at the largest font; a tablet size, both orientations).
      - The "My location" button, so testers who said no to location can opt back in: done (ROADMAPPED: "\"My location\" map button: opt back in to location"). Checked on the emulator and on the phone with real location.
   4. **Policy forms.**
      - **Privacy policy URL** (required for every app): `https://darxen.org/privacy`. The "darxen.org: a static site with the privacy policy" spec in Ready to implement covers it. The draft text is `docs/store/privacy-policy.md`. Play's User Data policy wants the policy to name the entity shown as the developer on the store listing. Once the Play Console developer name is set (it can be "Darxen" rather than a personal name), add a line such as "Darxen is published on Google Play by <that name>."
      - **Data safety:** "no data collected or shared", because location isn't sent off the device, precise or not. Warning notifications keep this true: they're checked on the device.
        - Google Play's own crash and ANR reports (Android vitals) don't need declaring.
        - Adding a crash-reporting SDK (Crashlytics, Sentry and the like) would mean declaring "crash logs" and "diagnostics" as collected, and updating the policy.
        - Cloudflare Web Analytics on the websites doesn't affect the app's form.
      - **Content rating:** the IARC questionnaire (no objectionable content).
      - **Target audience:** 13+, not designed for children.
      - **Ads:** none.
      - **App access:** no login.
      - **Government source:** Play's misrepresentation policy wants apps showing government information to name the source and say they aren't affiliated with it, in the store description. Reuse the THIRD-PARTY.md wording: "Data from the National Weather Service (weather.gov). Darxen is not affiliated with or endorsed by NOAA or the NWS."
   5. **Store listing.** The text is in the repo, in `fastlane/metadata/android/en-US/`, so it's reviewed like code and can be uploaded with `fastlane supply` later.
      - **Drafts:** `title.txt`, `short_description.txt`, `full_description.txt`, and `changelogs/10.txt` (phone) and `11.txt` (auto) for the first versionCodes.
      - **Set in Play Console:** contact email, website (`https://darxen.org`) and the privacy URL; `fastlane supply` doesn't carry these.
      - **Screenshots:** they show archived storms without the archive tag, so the description says so ("Screenshots show real past storms…") to keep them from looking like live conditions.
      - **Text:** title (30 chars), short description (80), full description (4000).
      - **Category:** Weather.
      - **Countries:** chosen on 2026-12-10: the United States (with Alaska and Hawaii), Puerto Rico, the U.S. Virgin Islands, the British Virgin Islands, Guam, the Dominican Republic, Haiti, and Turks and Caicos. Play goes by the account's country, not the phone's location, so each territory has to be listed. The Northern Mariana Islands isn't offered in Play's list. Listing worldwide in 2012 brought "doesn't work in my country" reviews. Canada, Mexico and the Bahamas wait for the map item ("Map beyond the US").
      - **Contact:** email and website.
      - **Graphics:** the icon and feature graphic come from the "App icon and Play art" spec in Ready to implement (into `fastlane/metadata/android/en-US/images/`). Play wants a 512×512 icon, a 1024×500 feature graphic, 2–8 phone screenshots (≥1080 px on the short side, so the listing can be featured), and 7" and 10" tablet screenshots.
   6. **Tracks.**
      - **Internal testing.** Both flavours in one release: phone (versionCode 10) and auto (11). Testers get the auto build, since it has the higher versionCode. Internal testing is the quickest way to get Darxen into a real car (Known issues). Android Auto has no dedicated track: the auto bundle goes on the normal (mobile) internal testing track, and adding the Android Auto form factor (step 7) asks for an Android Auto bundle on a testing track. Don't add "Android Automotive OS": that's Android built into cars, needs `android.hardware.type.automotive`, and its dedicated-track choice is permanent.
      - **Closed testing.** The *phone* flavour, run for the 14 days if the account needs it.
      - **Open testing (the public beta).** The *phone* flavour only.
        - Open testing has a blocking car review, so the auto flavour can't go there until it passes. Internal testers keep getting auto (versionCode 11).
        - Anyone can join from the store listing ("Join the beta"), and new builds reach them before production.
        - It needs the full store listing, the policy forms and a Play review, the same as production.
        - Set a tester limit if wanted (at least 1,000), and turn on private feedback, which arrives through the Console.
        - Before opening it: the specs in Ready to implement (step 3).
        - Each release goes internal → open testing → production, promoting the same build each time.
      - **Production.** The *phone* flavour, starting with a staged rollout. Before switching, read the pre-launch report: Play's automatic crawl on real devices, with crashes, ANRs and accessibility findings.
   7. **Android Auto.**
      - **Opt in:** Play Console → Advanced settings → Form factors → Add form factor → Android Auto.
      - **Review rules by track:** the car quality review doesn't apply on internal testing, is non-blocking on closed testing, and blocks open testing and production.
      - **Weather category:** Android Authority reported in Dec 2024 that the weather category was a beta limited to testing tracks. Google's weather-app page no longer says so; check what the Console says when opting in.
      - **Production:** once the car app passes review and production is open to weather apps, ship the auto flavour to production and retire the phone flavour.
      - **Before submitting:** check against the car app quality guidelines (developer.android.com/docs/quality-guidelines/car-app-quality): driver distraction, and no `NAVIGATION_TEMPLATES` alongside `MAP_TEMPLATES`.
   8. **Later.** A CI release job: tag → both AABs → Gradle Play Publisher or `fastlane supply` to the internal track, with a Play service-account key stored as a GitHub secret.
 * **National mosaic (desktop first, maybe web).**
   - **Source:** NOAA's MRMS, which radar.weather.gov also draws from. Use `ReflectivityAtLowestAltitude` or `MergedBaseReflectivityQC`.
   - **Format:** GRIB2 (PNG-packed, template 5.41), 7000×3500 cells at 0.01° over 20–55°N, 130–60°W. About 1.4 MB gzipped, every 2 minutes. It includes Canadian radars.
   - **Coverage:** separate ALASKA, HAWAII, CARIB and GUAM grids.
   - **Where to get it:**
     - live from `mrms.ncep.noaa.gov/2D/…`, which sends no CORS header, so the web app goes through the proxy;
     - from AWS `noaa-mrms-pds`, which sends CORS `*` and has an archive back to October 2020.
   - **Older replays:** Iowa State's N0Q composite (0.005° PNG, 7.3 MB a frame, since 2010) covers archive replays before 2020, such as Moore 2013.
   - **Projection:** resample in Rust into the view's azimuthal equidistant grid, centred on the site or on the national map's centre. Use `RadarProjection::unproject` per cell, then the N0B 8-bit levels, then `radar.frag`'s grid mode. About 2 km cells nationally and 1 km near a site, so textures stay under 4096 px. Resample only when the centre or the zoom's cell size changes.
   - **Not for the phone:** 1.4 MB a frame is too much for a radar-picking preview on the phone, where the site's own data costs less. Decide per platform; desktop is the first fit.
   - **Regional alternative:** combine 4–8 nearby sites from Level III, which needs no new source. It goes with the multi-site compositing idea.
   - **Privacy policy:** name the new host when this ships.
 * **Desktop distribution, later.** After the first desktop release (0.1.1, Linux and Windows):
   - **macOS:** needs an Apple Developer account ($99/year). Velopack signs and notarizes the `.pkg` and the app (`--signAppIdentity`, `--notaryProfile`). Without notarization, Gatekeeper blocks the app. Build on GitHub's macOS runners; `render-art.py` already writes the macOS icons.
   - **Windows signing:** Azure Artifact Signing ($9.99/month, takes individuals in the US; check sign-up is open) removes the SmartScreen warning. `vpk pack --azureTrustedSignFile` signs the installer and the app.
   - **Microsoft Store:** free for individual developers. The Store signs and updates the app itself, so a Store build would turn off Darxen's own updater (`UpdatePolicy.none`).
   - **Linux packages:**
     - AUR, a `darxen-bin` package that repackages the AppImage's contents;
     - Flathub, which expects an open-source app to build from source, offline: vendored crates and a pinned Flutter SDK (see flatpak-flutter / flutpak).

     Both update through the distro's tools, so turn the updater off there too.
 * **Art assets, second pass (with the artist).** The first pass is the "App icon and Play art" spec in Ready to implement: the 2014 Darxen radar disc redrawn as adaptive layers, the 2014 mirrored-"NEXRAD" banner as the feature graphic, SVG masters in `art/`, and `tools/render-art.py` writing every platform's files (the map is in `art/README.md`). The artist edits or replaces the masters and re-runs the script; nothing else in the tree changes.

   What to ask the artist for:
   1. **The icon masters:** `art/icon/foreground.svg`, `monochrome.svg` and `small.svg`, keeping the 108-unit canvas and the 66-unit safe circle. Options range from a cleaner version of the 2014 disc (vector echoes instead of the 2014 raster, a smoother sweep) to a new mark. It must still read at 48 dp, Android Auto's launcher size, and as the 16 px `small.svg`.
   2. **Feature graphic:** `art/feature-graphic/feature-graphic.svg`, 1024×500. The 2014 banner's raster is upscaled about 3.4× and looks soft; a `darxen-render` crop of a real storm (Ian's eye, Mayfield's hook) can be rendered at any size. Keep the main content away from the edges, with no device frames.
   3. **Wordmark or logo:** "Darxen" in a chosen typeface, alone and beside the icon, as outlined SVG. Reused in the feature graphic, the README header, darxen.org and the social images. The mirrored "NEXRAD" is the 2014 one.
   4. **Notification icon:** a white-on-transparent 24 dp silhouette, because Android draws notification icons as a tinted mask. It's for warning notifications, so not needed yet. Usually the monochrome icon, simplified further.
   5. **Social preview images:** about 1200×630 (`og:image` for darxen.org) and 1280×640 (GitHub's social preview). Same recipe as the feature graphic.
   6. **Brand colour or palette:** `#101418` today, used for the web manifest, the adaptive icon background and the launch screen.

   Also left from the first pass: a Linux hicolor icon and `.desktop` file, with Linux packaging.

   **Not needed:**
   - Android Auto uses the launcher icon, and its action-strip buttons are built-in vector icons (`ic_car_*`).
   - Map and storm symbols are drawn in code.

   **Screenshots.**
   - Store phone and tablet screenshots come from the Android app, made by `tools/screenshots.py --views android` (ROADMAPPED: "Store screenshots from the Android app") into `docs/screenshots/play/`.
   - The desktop `-app.png` and `darxen-render` pictures stay for the README and darxen.org.
   - Car (DHU) screenshots aren't part of a Play listing for Android Auto; only Automotive OS asks for them. Take them by hand with the DHU's `screenshot` command, for the README and darxen.org.

   The unbounded frame history item can reuse the `ArchiveSource` for backfill.
 * darxen.org homepage: what Darxen is, screenshots, download links (Play Store, desktop builds), and the source link. Reuse the art assets.
 * time-scaled playback for composite views (multiple sites, or several products from one site): a `FrameTiming` implementation where each frame's duration is proportional to the real gap between scans, with long gaps (outages, cadence changes) condensed to a frame or two. Single-site, single-product views stay on `UniformTiming`. Do this alongside compositing.
 * more animation export formats behind the `AnimationEncoder` trait: APNG (full colour), WebP, MP4 (via ffmpeg, for multi-day loops)
 * city names and radar site pips in CLI (`darxen-render`) output, reusing the app's label placement (sites before cities) and the bundled font from the metadata overlay
