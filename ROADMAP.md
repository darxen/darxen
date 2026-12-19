# Ready to implement

## High-resolution echo tops and VIL (EET 135, DVL 134)

**Goal.** At WSR-88D sites, show the digital echo tops (135, "HREET") and VIL (134, "HRVIL") in place of the legacy raster ET (41) and VIL (57). The toolbar keeps one "Echo tops" and one "VIL" entry, as the raster spec planned. The legacy products are 16-level 4 km grids; these are 1 km × 1° polar products with 1 kft steps for echo tops and 256 levels for VIL. TDWRs don't publish 134/135, so they keep 41/57.

**Measurements** (2026-12-19, KRTX volume 06:31:53Z, light rain; decoded with a throwaway script):

| Dir | Code | AWIPS | Packet | Radials × bins | Bin | Range | Size (bzip2) | Legacy size |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `135et` | 135 | EET | 16 | 360 × 346 | 1 km | 346 km | 12 KB | 2.1 KB (`p41et`) |
| `134il` | 134 | DVL | 16 | 360 × 460 | 1 km | 460 km | 30 KB | 1.4 KB (`57vil`) |

- Both publish at 162 sites (every WSR-88D, including TJUA), once per volume. Both are bzip2-compressed (HW51 = 1).
- The same files are in the AWS bucket as `RTX_EET_2026_12_19_06_31_53` and `RTX_DVL_2026_12_19_06_31_53`, so the fixture volume can still be fetched after tgftp's ring has moved on.
- **HW30 is 0.** They have no elevation, but `metadata()` (`raster.rs:511`) gives every non-grid product `elevation_deg = Some(p3 / 10)`, so they would be labelled `0.0°`.

**Decoding (ICD 2620001Y §3.3.1.4, pp. 3-35–3-36; 2620003AA §39, §41).**
- **EET 135.** HW31 is `DATA_MASK` (0x7F), HW32 `DATA_SCALE` (1), HW33 `DATA_OFFSET` (2) and HW34 `TOPPED_MASK` (0x80).
  - Level 0 is below threshold. Level 1 is bad data, and also anything at 70 kft or above.
  - Otherwise, kft = `(n & mask) / scale − offset`, and the bin is "topped" when `n & topped_mask ≠ 0`. Topped means the echo reached the highest scan, so the real top may be higher.
  - HW47 is the maximum in kft (the sample: 22, matching its highest untopped level, 24). HW49 is the echo top threshold, in dBZ (18).
- **DVL 134.** HW31–35 are the linear scale, linear offset, log start (a plain integer, 20), log scale and log offset. The four coefficients are 16-bit floats: sign bit, 5-bit exponent, 10-bit fraction. A value is `2^(E−16) × (1 + F/1024)`, or `2 × F/1024` when E = 0. The sample's coefficients decode to 90.6875, 2.0, 38.875 and 83.875.
  - Level 0 is below threshold, level 1 is flagged, and level 255 is reserved. Treat all three as empty.
  - Below the log start, VIL = `(n − lin_offset) / lin_scale`. From the log start up, VIL = `exp((n − log_offset) / log_scale)`.
  - **HW47 is the maximum as a digital level, not kg/m².** The sample has 130, which is its highest level and about 3.3 kg/m². Convert it through the scale.

**Files.**
- `crates/darxen_core/src/radar/raster.rs`
  - Two new `ValueScale` variants:
    - `EchoTops { mask: u8, scale: f32, offset: f32, topped_mask: u8 }`, read from HW31–34;
    - `LogLinear { lin_scale, lin_offset, log_start: u8, log_scale, log_offset }`, read from HW31–35 with a `half_float(u16) -> f32` helper.
  - Choose the variant in `value_scale()` by product code, not by family: 41/57 stay `Thresholds`.
  - `level_of()` returns the inverse for both, or `None` if nothing reads it for these products.
  - Add `ValueScale::is_topped(level)` for the cursor readout item. Topped bins are drawn in the same colour.
  - In `metadata()`, `elevation_deg` is `None` for every whole-volume family (`info.family.is_whole_volume()`), not just for grids.
- `crates/darxen_core/src/radar/product_info.rs`
  - Add `row(134, "HR VIL", "Digital High Resolution VIL", F::Vil, 1.0, Network::Wsr88d, M::VilLevel)`.
  - Add `row(135, "HR ET", "Digital High Resolution Enhanced Echo Tops", F::EchoTops, 1.0, Network::Wsr88d, M::EchoTops)`.
  - `MaxField::VilLevel` converts HW47 through the frame's `ValueScale` into `MaxValue::Vil`.
- `crates/darxen_core/src/radar/palette.rs`: reuse the `ECHO_TOPS` and `VIL` steps.
  - VIL below 1 kg/m² is already transparent. That hides the light-rain haze HRVIL reports, about 0.01–0.5 kg/m², the same as the legacy product.
  - Echo tops at 0 kft are drawn, as today.
- `crates/darxen_core/src/annotation.rs`
  - The product lines are `HR ET · max 22 kft` and `HR VIL · max 3.3 kg/m²`, with no elevation. Show VIL to one decimal place below 10.
  - The legends don't change.
- `crates/darxen_fetch/src/catalog.rs`: the WSR-88D `EchoTops`/`Volume` entry becomes `135et` (code 135, alias `EET`), and `Vil`/`Volume` becomes `134il` (134, `DVL`).
  - TDWR keeps `p41et`/`NET` and `57vil`/`NVL`.
  - Update the module doc and the raster spec's note.
- `crates/darxen_fetch/src/source.rs`: `NET` and `NVL` still parse (CLI, saved products) as legacy extras, the way `N0R` does. At a WSR-88D, the toolbar's ET and VIL are 135 and 134.
- `crates/darxen_core/src/radar/compression.rs`: make sure 134 and 135 are accepted as compressible, if detection is gated by code.
- Fixtures: `crates/darxen_core/tests/samples/eet-135-sample.sn` and `dvl-134-sample.sn`, from the KRTX volume above, plus that volume's `p94r0` (or the bucket's `RTX_N0B_…` nearest 06:31:53) for an orientation check. If KRTX has dried out by then, any site with storms will do. Prefer tall convection, so some bins are topped and VIL goes past 20.

**Out of scope:** a toggle to show the legacy products; drawing topped bins differently (the cursor readout item can say "topped" later).

**Tests.**
- **Decode.** Both fixtures are 360 radials of 1° width, with 346 and 460 bins of 1 km and no skipped packets.
- **EET.** Level 24 is 22 kft and not topped. Level 142 is 12 kft and topped. Levels 0 and 1 are empty. The max is 22 kft from HW47. `elevation_deg` is `None`.
- **DVL.**
  - `half_float(0x59AB)` = 90.6875, `0x4400` = 2.0, `0x54DC` = 38.875 and `0x593E` = 83.875;
  - level 19 is about 0.188 kg/m², through the linear part;
  - level 20 is about 0.192, through the log part;
  - level 130 is about 3.28;
  - level 254 is about 80;
  - levels 0, 1 and 255 are empty;
  - the max comes from HW47 = 130, as about 3.3 kg/m².
- **Orientation.** For DVL bins of 5 kg/m² or more, the same volume's 0.5° reflectivity has echo of at least 30 dBZ within 2 km, in most cases. If the fixture has too few such bins, use VIL above 1 and 20 dBZ.
- **Catalogue.** KTBW's ET and VIL are `135et` and `134il`. TTPA's are `p41et` and `57vil`. `NET` still parses.
- **Annotations.** `HR ET · max 22 kft`, `HR VIL · max 3.3 kg/m²`.
- **Flutter.** No toolbar change: ET and VIL are still single entries with no tilt menu. An existing toolbar test that names `p41et` for a WSR-88D is updated.

**Verification.**
- `cargo test --workspace`, clippy, `flutter analyze` and `flutter test`.
- `darxen-render --live KTBW --product EET` and `--product DVL` (or any site with storms) line up with a BR render of the same volume. The echo tops show 1 kft steps where the legacy product had 5 kft bands.
- In the GUI, More → Echo tops and VIL at a WSR-88D show the HR products, loop and carry legends. At a TDWR they show the legacy grids.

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

     These are whole-volume families, so `elevation_deg` is `None` (the EET/DVL spec's fix covers it).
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
 * radar smoothing with marching squares (+ gui toggle)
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
