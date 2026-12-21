//! Products → a texture of levels, plus a palette: radial products on a
//! fixed azimuth × range grid, raster products on their own square grid.
//!
//! This is the renderer-neutral form of a sweep: Flutter uploads it as a
//! texture through the bridge, and `darxen_render` uploads it with `wgpu`.

use thiserror::Error;

use crate::geo::LatLon;

use super::{
    header::nexrad_datetime,
    pdb::{OperationalMode, ProductDescription},
    palette::{code_palette, palette},
    product_info::{product_info, MaxField, Network, ProductFamily, ProductInfo, Shape},
    symbology::{RadialData, RadialEncoding, RasterGrid},
    Level3Product,
};

/// Why a product cannot be rasterised.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RasterError {
    /// Not one of the products in the product table.
    #[error("product code {0} is not a supported product")]
    UnsupportedProduct(i16),
    /// The product has no radial packet.
    #[error("product {0} has no radial packet")]
    NoRadialPacket(i16),
    /// The product has no raster packet.
    #[error("product {0} has no raster packet")]
    NoRasterPacket(i16),
}

/// How a raster's `levels` lie on the ground.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SweepGeometry {
    /// A sweep on a regular polar grid: `num_radials` rows of `num_bins`
    /// bytes.
    /// * **row `i`** covers azimuths `[i, i + 1) × 360° / num_radials`,
    ///   clockwise from north. Rows are in azimuth order, not scan order.
    /// * **column `j`** covers ranges `[j, j + 1) × bin_size_km` from the
    ///   radar. Columns before `first_bin_km` are level 0.
    Polar { num_radials: u32, num_bins: u32, first_bin_km: f32, bin_size_km: f32 },
    /// A square grid of `cell_km` cells centred on the radar, in its
    /// azimuthal-equidistant plane: `rows` rows of `cols` bytes, row 0 the
    /// northernmost, column 0 the westernmost.
    Grid { cols: u32, rows: u32, cell_km: f32 },
}

impl SweepGeometry {
    /// The levels' texture size: (width, height) = (bins, radials) or
    /// (cols, rows).
    pub fn texture_size(&self) -> (u32, u32) {
        match *self {
            Self::Polar { num_radials, num_bins, .. } => (num_bins, num_radials),
            Self::Grid { cols, rows, .. } => (cols, rows),
        }
    }

    /// The texel (column, row) covering the point `east_km`, `north_km`
    /// from the radar; `None` outside the data.
    pub fn texel_at_km(&self, east_km: f32, north_km: f32) -> Option<(u32, u32)> {
        let index = |v: f32, n: u32| (v >= 0.0 && v < n as f32).then_some(v as u32);
        match *self {
            Self::Polar { num_radials, num_bins, bin_size_km, .. } => {
                let azimuth = east_km.atan2(north_km).to_degrees().rem_euclid(360.0);
                let row = index(azimuth / (360.0 / num_radials as f32), num_radials)?;
                let bin = index(east_km.hypot(north_km) / bin_size_km, num_bins)?;
                Some((bin, row))
            }
            Self::Grid { cols, rows, cell_km } => {
                let col = index((east_km / cell_km + cols as f32 / 2.0).floor(), cols)?;
                let row = index((-north_km / cell_km + rows as f32 / 2.0).floor(), rows)?;
                Some((col, row))
            }
        }
    }
}

/// One frame of levels: a polar sweep or a grid (see [`SweepGeometry`]).
#[derive(Debug, Clone, PartialEq)]
pub struct RadarRaster {
    /// Radar identifier from the AWIPS ID (e.g. `TBW`), or `"UNKNOWN"`.
    pub site_id: String,
    /// Radar latitude, decimal degrees (WGS84).
    pub site_lat: f64,
    /// Radar longitude, decimal degrees (WGS84, negative = west).
    pub site_lon: f64,
    /// Product, scan and value-scale details for annotations and legends.
    pub metadata: RadarMetadata,
    /// How `levels` lie on the ground.
    pub geometry: SweepGeometry,
    /// How far the data reaches from the radar, which framing and map
    /// detail go by: `num_bins × bin_size_km`, or half the grid's width.
    pub max_range_km: f32,
    /// Levels, row-major, [`SweepGeometry::texture_size`] wide and tall.
    pub levels: Vec<u8>,
    /// 256 straight-alpha RGBA entries, indexed by level.
    pub palette_rgba: Vec<u8>,
    /// Whether the frame can be drawn smoothed (see
    /// [`ValueScale::smoothing_codes`]): every scale but HCA's.
    pub smoothable: bool,
    /// 256 straight-alpha RGBA entries, indexed by smoothing code (see
    /// [`code_palette`]); all transparent when not `smoothable`.
    pub code_palette_rgba: Vec<u8>,
}

/// What a sweep shows and when it was scanned: everything a display needs to
/// label it, read from the PDB and the product table.
#[derive(Debug, Clone, PartialEq)]
pub struct RadarMetadata {
    /// Four-letter radar id, e.g. `KTBW` or `TTPA`.
    ///
    /// The listed site ([`crate::sites`]) within 3 km of the PDB's radar
    /// location, so non-CONUS ids (`TJUA`, `PHKI`) come out right. Radars
    /// missing from the table fall back to `K` + AWIPS id (WSR-88D) or
    /// `T` + id (TDWR).
    pub site_icao: String,
    /// Level III product code (PDB HW16).
    pub product_code: i16,
    /// Volume coverage pattern (HW18).
    pub vcp: i16,
    /// Operational mode (HW17).
    pub mode: OperationalMode,
    /// Elevation angle (HW30 ÷ 10); `None` for the whole-volume products.
    pub elevation_deg: Option<f32>,
    /// The layer of a layer reflectivity product (HW48 / HW49).
    pub layer: Option<LayerKft>,
    /// Volume scan start, Unix seconds (UTC).
    pub volume_scan_epoch: i64,
    /// Product generation time, Unix seconds (UTC).
    pub generation_epoch: Option<i64>,
    /// Volume scan number (HW20, 1–80).
    pub volume_scan_number: u16,
    /// Elevation number within the volume (HW29); a SAILS repeat has a
    /// higher one than its tilt's first cut.
    pub elevation_number: u16,
    /// Radar height above mean sea level (HW15).
    pub radar_height_ft: i16,
    /// Maximum value in the sweep, where the PDB carries one.
    pub max_value: Option<MaxValue>,
    /// The period a precipitation accumulation covers (170, 172, 173).
    pub period: Option<PrecipPeriod>,
    /// How levels map to values.
    pub value_scale: ValueScale,
}

/// The heights a layer product covers, thousands of feet above sea level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerKft {
    pub bottom_kft: u16,
    pub top_kft: u16,
}

/// The period a precipitation accumulation covers, from its PDB (ICD
/// 2620001 Table V). Times are Unix seconds (UTC).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrecipPeriod {
    /// The `hours` up to `end_epoch`: 1 hour (170), or the user-selectable
    /// period (173: 3 hours rolling hourly, 24 hours to 12Z).
    Hours { hours: u16, end_epoch: i64 },
    /// Since the storm began (172).
    StormTotal { start_epoch: i64, end_epoch: i64 },
}

/// A product's maximum value (or range), from PDB HW47/HW48 (ICD Table V).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MaxValue {
    Reflectivity { dbz: f32 },
    /// Maximum inbound (≤ 0) and outbound (≥ 0) velocities.
    Velocity { inbound_kt: f32, outbound_kt: f32 },
    SpectrumWidth { kt: f32 },
    /// The lowest and highest ZDR in the sweep.
    DifferentialReflectivity { min_db: f32, max_db: f32 },
    EchoTops { kft: f32 },
    Vil { kg_per_m2: f32 },
    /// Accumulation, liquid equivalent.
    Precipitation { inches: f32 },
    /// Rate, liquid equivalent.
    PrecipitationRate { inches_per_hour: f32 },
}

/// What one level of a frame stands for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Level {
    /// A value in the product's [`super::product_info::Units`].
    Value(f32),
    RangeFolded,
    /// An HCA class code (see [`super::palette::HCA_CLASSES`]).
    Category(u8),
    /// Below threshold, no data, blank or unused.
    Empty,
}

impl Level {
    /// How the smoothing shaders treat a texel of this level.
    pub fn texel_kind(self) -> TexelKind {
        match self {
            Level::Value(_) => TexelKind::Value,
            Level::RangeFolded => TexelKind::Flag,
            Level::Category(_) | Level::Empty => TexelKind::Empty,
        }
    }
}

/// A texel's kind, as the smoothing shaders read it from the level
/// texture's B channel (see [`RadarRaster::level_texels`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TexelKind {
    /// Nothing to draw: interpolation counts it as uncovered.
    Empty = 0,
    /// A flag drawn whole from the level palette (range folded).
    Flag = 128,
    /// A value, blended with its neighbours by smoothing code.
    Value = 255,
}

/// The lowest and highest values a scale's levels stand for, in the
/// product's units. Smoothing codes divide it into 254 equal steps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ValueRange {
    pub lo: f32,
    pub hi: f32,
}

impl ValueRange {
    /// Steps between the lowest code (1) and the highest (255).
    const STEPS: f32 = 254.0;

    /// The smoothing code of `value`: `1 + round(254 × (value − lo) /
    /// (hi − lo))`, clamped to 1–255; 1 when the range is a single value.
    pub fn code_of(&self, value: f32) -> u8 {
        let span = self.hi - self.lo;
        if span <= 0.0 {
            return 1;
        }
        (1.0 + (Self::STEPS * (value - self.lo) / span).round()).clamp(1.0, 255.0) as u8
    }

    /// The value at the centre of `code` (1–255): the inverse of
    /// [`Self::code_of`].
    pub fn value_of_code(&self, code: u8) -> f32 {
        self.lo + f32::from(code.max(1) - 1) / Self::STEPS * (self.hi - self.lo)
    }
}

/// How a frame's levels map to values.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ValueScale {
    /// The digital base products (94, 99, 153, 154, 180–186): level
    /// `n ≥ 2` is `min + (n − 2) × step` (HW31/32 ÷ 10). Level 0 is below
    /// threshold; level 1 is missing, or range folded when
    /// `level_one_folded` (velocity).
    Linear { min: f32, step: f32, level_one_folded: bool },
    /// The dual-pol products (159, 161, 163) and the precipitation
    /// accumulations (170, 172, 173): level `n` in
    /// `first_data_level..=last_data_level` is `(n − offset) / scale ×
    /// factor`, with `scale` and `offset` the IEEE floats in HW31–32 and
    /// HW33–34. `factor` is 1, or 0.01 for the accumulations, whose values
    /// are hundredths of an inch. With two leading flags, level 1 is range
    /// folded. The precipitation rate (176) is quantised onto this scale
    /// when decoded: scale 100, offset 1.
    ScaleOffset { scale: f32, offset: f32, first_data_level: u8, last_data_level: u8, factor: f32 },
    /// The 16-level products (19, 20, 27, 30, 56, and the grids 37–90):
    /// level `n < 16` is defined
    /// by the PDB's data level threshold halfword `codes[n]` (HW31 + n),
    /// whose value is multiplied by `factor` (knots → m/s for velocities).
    Thresholds { codes: [u16; 16], factor: f32 },
    /// Digital echo tops (135): level `n ≥ 2` is
    /// `(n & mask) / scale − offset` kft, from HW31–33, and "topped" (the
    /// echo reached the highest scan, so the real top may be higher) when
    /// `n & topped_mask` (HW34) is set: levels 2–71 and 130–199 hold 0–69
    /// kft. Level 0 is below threshold; level 1 is bad data, which includes
    /// tops of 70 kft or more. Every other level is unused.
    EchoTops { mask: u8, scale: f32, offset: f32, topped_mask: u8 },
    /// Digital VIL (134): level `n` below `log_start` is
    /// `(n − lin_offset) / lin_scale`; from `log_start` up it is
    /// `exp((n − log_offset) / log_scale)` kg/m². HW31–35, with the
    /// coefficients as 16-bit floats ([`half_float`]). Levels 0 (below
    /// threshold), 1 (flagged) and 255 (reserved) are empty.
    LogLinear { lin_scale: f32, lin_offset: f32, log_start: u8, log_scale: f32, log_offset: f32 },
    /// HCA: levels are class codes.
    Categorical,
}

impl ValueScale {
    /// What `level` stands for.
    pub fn classify(&self, level: u8) -> Level {
        match *self {
            Self::Linear { min, step, level_one_folded } => match level {
                0 => Level::Empty,
                1 if level_one_folded => Level::RangeFolded,
                1 => Level::Empty,
                n => Level::Value(min + f32::from(n - 2) * step),
            },
            Self::ScaleOffset { scale, offset, first_data_level, last_data_level, factor } => match level {
                1 if first_data_level >= 2 => Level::RangeFolded,
                n if n >= first_data_level && n <= last_data_level => {
                    Level::Value((f32::from(n) - offset) / scale * factor)
                }
                _ => Level::Empty,
            },
            Self::Thresholds { codes, factor } => match codes.get(usize::from(level)) {
                Some(&code) => match Threshold::decode(code) {
                    Threshold::Value { value, .. } => Level::Value(value * factor),
                    Threshold::Flag(3) => Level::RangeFolded,
                    Threshold::Flag(_) => Level::Empty,
                },
                None => Level::Empty,
            },
            Self::EchoTops { mask, scale, offset, .. } => match level {
                0 | 1 => Level::Empty,
                n => {
                    let kft = f32::from(n & mask) / scale - offset;
                    if (0.0..70.0).contains(&kft) { Level::Value(kft) } else { Level::Empty }
                }
            },
            Self::LogLinear { lin_scale, lin_offset, log_start, log_scale, log_offset } => match level {
                0 | 1 | 255 => Level::Empty,
                n if n < log_start => Level::Value((f32::from(n) - lin_offset) / lin_scale),
                n => Level::Value(((f32::from(n) - log_offset) / log_scale).exp()),
            },
            Self::Categorical => match level {
                0 => Level::Empty,
                150 => Level::RangeFolded,
                code => Level::Category(code),
            },
        }
    }

    /// Whether `level` is an echo top flagged "topped" (see
    /// [`Self::EchoTops`]); `false` on every other scale.
    pub fn is_topped(&self, level: u8) -> bool {
        match *self {
            Self::EchoTops { topped_mask, .. } => level > 1 && level & topped_mask != 0,
            _ => false,
        }
    }

    /// Value of `level`; `None` for flags and classes.
    pub fn value(&self, level: u8) -> Option<f32> {
        match self.classify(level) {
            Level::Value(v) => Some(v),
            _ => None,
        }
    }

    /// The lowest and highest values over the levels that are values;
    /// `None` for a categorical scale, or one with no value levels.
    pub fn value_range(&self) -> Option<ValueRange> {
        if matches!(self, Self::Categorical) {
            return None;
        }
        (0..=u8::MAX).filter_map(|level| self.value(level)).fold(None, |range, v| match range {
            None => Some(ValueRange { lo: v, hi: v }),
            Some(ValueRange { lo, hi }) => Some(ValueRange { lo: lo.min(v), hi: hi.max(v) }),
        })
    }

    /// Each level's smoothing code, linear in value over
    /// [`Self::value_range`]: 1 for the lowest value, 255 for the highest,
    /// 0 for flags and empty levels. Linear in value, not level, so it
    /// interpolates right on every scale: threshold steps, VIL's log part,
    /// and echo tops, whose topped levels share their untopped twins'
    /// codes. `None` when the frame can't be smoothed (HCA's classes).
    pub fn smoothing_codes(&self) -> Option<[u8; 256]> {
        let range = self.value_range()?;
        let mut codes = [0u8; 256];
        for (level, code) in codes.iter_mut().enumerate() {
            if let Some(v) = self.value(level as u8) {
                *code = range.code_of(v);
            }
        }
        Some(codes)
    }

    /// The (fractional) level of `value`: the inverse of [`Self::value`],
    /// an untopped level for echo tops. `None` for threshold and
    /// categorical scales, whose levels are not evenly spaced.
    pub fn level_of(&self, value: f32) -> Option<f32> {
        match *self {
            Self::Linear { min, step, .. } => Some(2.0 + (value - min) / step),
            Self::ScaleOffset { scale, offset, factor, .. } => Some(value / factor * scale + offset),
            Self::EchoTops { scale, offset, .. } => Some((value + offset) * scale),
            Self::LogLinear { lin_scale, lin_offset, log_start, log_scale, log_offset } => {
                // The log part starts at the log start's own value: the two
                // parts overlap there.
                let log_floor = ((f32::from(log_start) - log_offset) / log_scale).exp();
                if value < log_floor {
                    Some(value * lin_scale + lin_offset)
                } else {
                    Some(value.ln() * log_scale + log_offset)
                }
            }
            Self::Thresholds { .. } | Self::Categorical => None,
        }
    }
}

/// A 16-bit float as the digital VIL product codes its coefficients (ICD
/// 2620001 §3.3.1.4): sign bit, 5-bit exponent `E`, 10-bit fraction `F`.
/// The value is `2^(E − 16) × (1 + F/1024)`, or `2 × F/1024` when `E` is 0.
pub fn half_float(bits: u16) -> f32 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((bits >> 10) & 0x1F);
    let fraction = f32::from(bits & 0x3FF) / 1024.0;
    let magnitude = if exponent == 0 { 2.0 * fraction } else { 2f32.powi(exponent - 16) * (1.0 + fraction) };
    sign * magnitude
}

/// One data level threshold halfword (ICD 2620001 Figure 3-6, Note 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Threshold {
    /// The low byte, sign and scaling applied. `prefix` is `<`, `>` or
    /// empty (bits 5 / 4).
    Value { value: f32, prefix: &'static str },
    /// Bit 0 set: the low byte is a code: 0 blank, 1 TH, 2 ND, 3 RF, …
    Flag(u8),
}

impl Threshold {
    pub fn decode(code: u16) -> Self {
        let [high, low] = code.to_be_bytes();
        if high & 0x80 != 0 {
            return Threshold::Flag(low);
        }
        let mut value = f32::from(low);
        // Bits 1–3: two decimals (÷100), ÷20, one decimal (÷10).
        if high & 0x40 != 0 {
            value /= 100.0;
        }
        if high & 0x20 != 0 {
            value /= 20.0;
        }
        if high & 0x10 != 0 {
            value /= 10.0;
        }
        // Bit 7: minus.
        if high & 0x01 != 0 {
            value = -value;
        }
        let prefix = match (high & 0x08 != 0, high & 0x04 != 0) {
            (true, _) => ">",
            (_, true) => "<",
            _ => "",
        };
        Threshold::Value { value, prefix }
    }
}

impl RadarRaster {
    /// Rasterises the first radial (or, for a grid product, raster) packet
    /// of a decoded product.
    pub fn from_product(product: &Level3Product) -> Result<Self, RasterError> {
        frame_from_product(product)
    }

    /// Whether the levels are a grid ([`SweepGeometry::Grid`]).
    pub fn is_grid(&self) -> bool {
        matches!(self.geometry, SweepGeometry::Grid { .. })
    }

    /// The level at texture row `row`, column `col`: azimuth row and range
    /// bin for a polar sweep.
    pub fn level(&self, row: usize, col: usize) -> u8 {
        self.levels[row * self.geometry.texture_size().0 as usize + col]
    }

    /// The level at the point `east_km`, `north_km` from the radar; `None`
    /// outside the data.
    pub fn level_at_km(&self, east_km: f32, north_km: f32) -> Option<u8> {
        let (col, row) = self.geometry.texel_at_km(east_km, north_km)?;
        Some(self.level(row as usize, col as usize))
    }

    /// Value of `level` (see [`ValueScale`]); `None` for flags and classes.
    pub fn value_of(&self, level: u8) -> Option<f32> {
        self.metadata.value_scale.value(level)
    }

    /// The level texture both renderers upload: RGBA8 per texel, in
    /// `levels` order.
    /// * **R**, the level;
    /// * **G**, its smoothing code (0 when not smoothable);
    /// * **B**, its [`TexelKind`];
    /// * **A**, 255.
    pub fn level_texels(&self) -> Vec<u8> {
        let scale = &self.metadata.value_scale;
        let codes = scale.smoothing_codes().unwrap_or([0; 256]);
        let kinds: [u8; 256] = std::array::from_fn(|level| scale.classify(level as u8).texel_kind() as u8);
        let mut rgba = vec![0u8; self.levels.len() * 4];
        for (px, &level) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(&self.levels) {
            *px = [level, codes[usize::from(level)], kinds[usize::from(level)], 0xFF];
        }
        rgba
    }

    /// Palette entry for `level`, straight-alpha RGBA.
    pub fn color(&self, level: u8) -> [u8; 4] {
        let i = usize::from(level) * 4;
        [self.palette_rgba[i], self.palette_rgba[i + 1], self.palette_rgba[i + 2], self.palette_rgba[i + 3]]
    }

    /// The level of [`mock`](Self::mock)'s marker ring: 72.5 dBZ.
    pub const MOCK_RING_LEVEL: u8 = 211;

    /// Synthetic 720 × 460 sweep at KTBW for scaffolding and render tests.
    ///
    /// * Level ramps linearly with range: bin `j` → level `2 + j × 253 / 459`.
    /// * 0°–1° and 90°–91° (north and east spokes) are level 0 (transparent).
    /// * Bins 100–109 are a marker ring at [`Self::MOCK_RING_LEVEL`] (72.5 dBZ,
    ///   opaque purple `#9854C6`) all the way around, where the ramp itself is
    ///   still transparent.
    pub fn mock() -> Self {
        const ROWS: usize = 720;
        const BINS: usize = 460;
        let mut levels = vec![0u8; ROWS * BINS];
        for (row, radial) in levels.as_chunks_mut::<BINS>().0.iter_mut().enumerate() {
            let azimuth = row as f32 * 0.5;
            let spoke = (0.0..1.0).contains(&azimuth) || (90.0..91.0).contains(&azimuth);
            for (bin, level) in radial.iter_mut().enumerate() {
                *level = match (spoke, bin) {
                    (true, _) => 0,
                    (false, 100..=109) => Self::MOCK_RING_LEVEL,
                    (false, _) => (2 + bin * 253 / (BINS - 1)) as u8,
                };
            }
        }
        RadarRaster {
            site_id: "MOCK".to_owned(),
            // KTBW, so the mock sweep lines up with real Florida overlays.
            site_lat: 27.705,
            site_lon: -82.402,
            metadata: RadarMetadata {
                site_icao: "MOCK".to_owned(),
                product_code: 94,
                vcp: 215,
                mode: OperationalMode::Precipitation,
                elevation_deg: Some(0.5),
                layer: None,
                volume_scan_epoch: 0,
                generation_epoch: Some(30),
                volume_scan_number: 1,
                elevation_number: 1,
                radar_height_ft: 122,
                max_value: Some(MaxValue::Reflectivity { dbz: 94.5 }),
                period: None,
                value_scale: MOCK_SCALE,
            },
            geometry: SweepGeometry::Polar {
                num_radials: ROWS as u32,
                num_bins: BINS as u32,
                first_bin_km: 0.0,
                bin_size_km: 1.0,
            },
            max_range_km: BINS as f32,
            levels,
            palette_rgba: palette(ProductFamily::Reflectivity, &MOCK_SCALE),
            smoothable: true,
            code_palette_rgba: code_palette(ProductFamily::Reflectivity, &MOCK_SCALE),
        }
    }
}

/// The mock sweep's scale: product 94's.
const MOCK_SCALE: ValueScale = ValueScale::Linear { min: -32.0, step: 0.5, level_one_folded: false };

fn frame_from_product(product: &Level3Product) -> Result<RadarRaster, RasterError> {
    let pdb = &product.description;
    let info = product_info(pdb.product_code).ok_or(RasterError::UnsupportedProduct(pdb.product_code))?;
    let symbology = product.symbology.as_ref();
    let (geometry, max_range_km, levels, value_scale) = match info.shape {
        // A precipitation estimate with nothing to show is a "null
        // product": its one layer is a text packet ("No precipitation
        // detected during the specified time span"), with no radials. It
        // draws as an empty sweep of its usual size.
        Shape::Radial { bin_size_km }
            if ProductFamily::PRECIPITATION.contains(&info.family)
                && symbology.is_none_or(|s| s.radials.is_empty()) =>
        {
            let (rows, num_bins) = (360, (PRECIP_RANGE_KM / bin_size_km).round() as usize);
            let geometry =
                SweepGeometry::Polar { num_radials: rows as u32, num_bins: num_bins as u32, first_bin_km: 0.0, bin_size_km };
            let levels = vec![0; rows * num_bins];
            (geometry, PRECIP_RANGE_KM, levels, value_scale(RadialEncoding::Digital256Level, info, pdb))
        }
        Shape::Radial { bin_size_km } => {
            let data = symbology
                .and_then(|s| s.radials.first())
                .ok_or(RasterError::NoRadialPacket(pdb.product_code))?;
            let rows = azimuth_rows(data);
            let num_bins = usize::from(data.first_bin) + usize::from(data.bin_count);
            let geometry = SweepGeometry::Polar {
                num_radials: rows as u32,
                num_bins: num_bins as u32,
                first_bin_km: f32::from(data.first_bin) * bin_size_km,
                bin_size_km,
            };
            let levels = resample_to_azimuth_grid(data, rows, num_bins);
            (geometry, num_bins as f32 * bin_size_km, levels, value_scale(data.encoding, info, pdb))
        }
        Shape::Grid { cell_km } => {
            let RasterGrid { cols, rows, levels } = symbology
                .and_then(|s| s.rasters.first())
                .cloned()
                .ok_or(RasterError::NoRasterPacket(pdb.product_code))?;
            let geometry = SweepGeometry::Grid { cols, rows, cell_km };
            // 16 levels, defined by the threshold halfwords like the
            // 16-level radial products.
            let scale = ValueScale::Thresholds { codes: pdb.thresholds, factor: 1.0 };
            (geometry, cols as f32 * cell_km / 2.0, levels, scale)
        }
    };
    let palette_rgba = palette(info.family, &value_scale);
    let smoothable = value_scale.smoothing_codes().is_some();
    let code_palette_rgba = code_palette(info.family, &value_scale);

    let site_id = super::summary::awips_site_id(product.wmo.as_ref().and_then(|w| w.awips_id.as_deref()));
    let metadata = metadata(pdb, info, &site_id, value_scale);

    Ok(RadarRaster {
        site_id,
        site_lat: pdb.latitude_deg(),
        site_lon: pdb.longitude_deg(),
        metadata,
        geometry,
        max_range_km,
        levels,
        palette_rgba,
        smoothable,
        code_palette_rgba,
    })
}

/// One knot in m/s.
const KT_IN_MPS: f32 = 1852.0 / 3600.0;

/// Level → value scale, from the PDB: the 16-level products' threshold
/// halfwords, the digital products' minimum and increment, or the dual-pol
/// products' scale and offset floats.
fn value_scale(encoding: RadialEncoding, info: &ProductInfo, pdb: &ProductDescription) -> ValueScale {
    let t = &pdb.thresholds;
    // The digital echo tops and VIL have scales of their own; the legacy
    // 41 / 57 are threshold grids.
    match info.code {
        // Quantised when decoded (see `symbology::decode_generic_packet`).
        176 => return PRECIP_RATE_SCALE,
        135 => {
            return ValueScale::EchoTops {
                mask: t[0].min(255) as u8,
                scale: f32::from(t[1].max(1)),
                offset: f32::from(t[2]),
                topped_mask: t[3].min(255) as u8,
            };
        }
        134 => {
            return ValueScale::LogLinear {
                lin_scale: half_float(t[0]),
                lin_offset: half_float(t[1]),
                log_start: t[2].min(255) as u8,
                log_scale: half_float(t[3]),
                log_offset: half_float(t[4]),
            };
        }
        _ => {}
    }
    match (encoding, info.family) {
        (RadialEncoding::Rle16Level, family) => ValueScale::Thresholds {
            codes: *t,
            // The 16-level velocity and width thresholds are in knots.
            factor: if family.is_velocity() { KT_IN_MPS } else { 1.0 },
        },
        (_, ProductFamily::HydrometeorClass) => ValueScale::Categorical,
        (
            _,
            family @ (ProductFamily::DifferentialReflectivity
            | ProductFamily::CorrelationCoefficient
            | ProductFamily::SpecificDifferentialPhase
            | ProductFamily::Precipitation),
        ) => {
            let float = |hi: u16, lo: u16| f32::from_bits((u32::from(hi) << 16) | u32::from(lo));
            // HW36 the maximum data level, HW37 / HW38 the leading and
            // trailing flag counts.
            let (max_level, leading, trailing) = (t[5], t[6], t[7]);
            ValueScale::ScaleOffset {
                scale: float(t[0], t[1]),
                offset: float(t[2], t[3]),
                first_data_level: leading.min(255) as u8,
                last_data_level: max_level.saturating_sub(trailing).min(255) as u8,
                // The accumulations are in hundredths of an inch.
                factor: if family == ProductFamily::Precipitation { 0.01 } else { 1.0 },
            }
        }
        (RadialEncoding::Digital256Level | RadialEncoding::Generic, family) => {
            let (min, step) = digital_scale(t[0], t[1]);
            ValueScale::Linear { min, step, level_one_folded: family.is_velocity() }
        }
    }
}

/// How far the precipitation estimates reach: 920 quarter-km bins.
const PRECIP_RANGE_KM: f32 = 230.0;

/// The precipitation rate's levels once decoded: level `n ≥ 1` is
/// `(n − 1) / 100` in/h.
const PRECIP_RATE_SCALE: ValueScale =
    ValueScale::ScaleOffset { scale: 100.0, offset: 1.0, first_data_level: 1, last_data_level: 255, factor: 1.0 };

/// The period of accumulation `code` (Table V): 170 is the hour to HW48
/// (date) / HW49 (minutes); 173 the HW28 minutes to HW27 minutes on HW48's
/// date; 172 from HW27 (date) / HW28 (minutes) to HW48 / HW49.
fn precip_period(pdb: &ProductDescription, code: i16) -> Option<PrecipPeriod> {
    let at = |date: u16, minutes: u16| nexrad_datetime(date, u32::from(minutes) * 60).map(|t| t.timestamp());
    match code {
        170 => Some(PrecipPeriod::Hours { hours: 1, end_epoch: at(pdb.p5, pdb.p6)? }),
        173 => Some(PrecipPeriod::Hours { hours: pdb.p2 / 60, end_epoch: at(pdb.p5, pdb.p1)? }),
        172 => Some(PrecipPeriod::StormTotal { start_epoch: at(pdb.p1, pdb.p2)?, end_epoch: at(pdb.p5, pdb.p6)? }),
        _ => None,
    }
}

/// [`RadarMetadata`] from the PDB, per ICD 2620001 Figure 3-6 and Table V.
fn metadata(pdb: &ProductDescription, info: &ProductInfo, awips_site: &str, value_scale: ValueScale) -> RadarMetadata {
    // The radar's own location names it, which also covers non-CONUS ids
    // (TJUA, PHKI, PGUA) the AWIPS id cannot; the K/T rule is the fallback
    // for radars missing from the site table.
    let at = LatLon::new(pdb.latitude_deg(), pdb.longitude_deg());
    // The grids come from both networks: any listed radar there will do.
    let listed = crate::sites::nearest_on(info.network, at, 3.0)
        .or_else(|| info.is_grid().then(|| crate::sites::nearest(at, 3.0)).flatten())
        .map(|n| n.site.icao.clone());
    let site_icao = match (listed, awips_site, info.network) {
        (Some(icao), _, _) => icao,
        (None, "UNKNOWN", _) => awips_site.to_owned(),
        (None, id, Network::Wsr88d) => format!("K{id}"),
        (None, id, Network::Tdwr) => format!("T{id}"),
    };
    // HW47 / HW48 are signed; -33 marks max reflectivity as unavailable (Table V, Note 6).
    let (hw47, hw48) = (f32::from(pdb.p4 as i16), f32::from(pdb.p5 as i16));
    let max_value = match info.max_field {
        MaxField::None => None,
        MaxField::Reflectivity if hw47 == -33.0 => None,
        MaxField::Reflectivity => Some(MaxValue::Reflectivity { dbz: hw47 }),
        MaxField::Velocity => Some(MaxValue::Velocity { inbound_kt: hw47, outbound_kt: hw48 }),
        MaxField::SpectrumWidth => Some(MaxValue::SpectrumWidth { kt: hw47 }),
        MaxField::DifferentialReflectivity => {
            Some(MaxValue::DifferentialReflectivity { min_db: hw47 / 10.0, max_db: hw48 / 10.0 })
        }
        MaxField::EchoTops => Some(MaxValue::EchoTops { kft: hw47 }),
        MaxField::Vil => Some(MaxValue::Vil { kg_per_m2: hw47 }),
        // A digital level: its value on the frame's scale.
        MaxField::VilLevel => {
            value_scale.value(pdb.p4.min(255) as u8).map(|kg_per_m2| MaxValue::Vil { kg_per_m2 })
        }
        MaxField::PrecipTenths => Some(MaxValue::Precipitation { inches: f32::from(pdb.p4) / 10.0 }),
        MaxField::RateThousandths => {
            Some(MaxValue::PrecipitationRate { inches_per_hour: f32::from(pdb.p4) / 1000.0 })
        }
    };
    // Layer reflectivity: HW48 / HW49 are the layer's bottom and top, kft.
    let layer = (info.family == ProductFamily::LayerReflectivity)
        .then_some(LayerKft { bottom_kft: pdb.p5, top_kft: pdb.p6 });
    RadarMetadata {
        site_icao,
        product_code: pdb.product_code,
        vcp: pdb.vcp,
        mode: pdb.operational_mode(),
        // HW30 is the elevation angle × 10 for every elevation-based product
        // (Figure 3-6). The grids, and the digital echo tops and VIL, cover
        // the whole volume.
        elevation_deg: (!info.family.is_whole_volume()).then(|| f32::from(pdb.p3 as i16) / 10.0),
        layer,
        volume_scan_epoch: pdb.volume_scan_timestamp().map_or(0, |t| t.timestamp()),
        generation_epoch: pdb.generation_timestamp().map(|t| t.timestamp()),
        volume_scan_number: pdb.volume_scan_number,
        elevation_number: pdb.elevation_number,
        radar_height_ft: pdb.height_ft,
        max_value,
        period: precip_period(pdb, info.code),
        value_scale,
    }
}

/// 720 rows for super-resolution (≤ 0.5°) data, 360 otherwise.
fn azimuth_rows(data: &RadialData) -> usize {
    let narrow = data.delta_angles_deg.iter().any(|&d| d > 0.0 && d <= 0.6);
    if narrow {
        720
    } else {
        360
    }
}

/// Places every radial into the azimuth rows whose centres it covers.
///
/// Level III radials arrive in scan order starting at an arbitrary azimuth
/// with slightly irregular widths, so radial *index* is not azimuth. After
/// this pass, row `i` is exactly azimuth `i × 360° / rows`, which lets the
/// shader find a pixel's radial with one multiply.
fn resample_to_azimuth_grid(data: &RadialData, rows: usize, num_bins: usize) -> Vec<u8> {
    let mut grid = vec![0u8; rows * num_bins];
    let degrees_per_row = 360.0 / rows as f32;
    let fallback_width = 360.0 / data.radial_count().max(1) as f32;
    let first = usize::from(data.first_bin);

    for radial in data.radials() {
        let width = if radial.delta_angle_deg > 0.0 {
            radial.delta_angle_deg
        } else {
            fallback_width
        };
        // Rows whose centre (r + 0.5) × res lies in [start, start + width).
        let lo = (radial.start_angle_deg / degrees_per_row - 0.5).ceil() as i64;
        let hi = ((radial.start_angle_deg + width) / degrees_per_row - 0.5).ceil() as i64;
        for r in lo..hi {
            let row = r.rem_euclid(rows as i64) as usize;
            let dst = &mut grid[row * num_bins + first..(row + 1) * num_bins];
            dst.copy_from_slice(&radial.bins[..dst.len()]);
        }
    }
    grid
}

/// Digital products: HW31 = minimum value × 10, HW32 = increment × 10.
fn digital_scale(min_raw: u16, step_raw: u16) -> (f32, f32) {
    (f32::from(min_raw as i16) / 10.0, f32::from(step_raw) / 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::radar::palette::{RANGE_FOLDED, TRANSPARENT};

    #[test]
    fn palette_maps_levels_through_thresholds() {
        let p = palette(ProductFamily::Reflectivity, &MOCK_SCALE);
        let entry = |l: usize| &p[l * 4..l * 4 + 4];
        assert_eq!(entry(0), &[0, 0, 0, 0]);
        assert_eq!(entry(1), &TRANSPARENT, "level 1 is missing data for reflectivity");
        assert_eq!(entry(2 + 64)[3], 0, "0 dBZ is transparent");
        assert_eq!(entry(2 + 104), &[0x02, 0xFD, 0x02, 0xFF], "20 dBZ is bright green");
        assert_eq!(entry(2 + 124), &[0x00, 0x8E, 0x00, 0xFF], "30 dBZ is dark green");
    }

    #[test]
    fn velocity_level_one_is_range_folded() {
        let scale = ValueScale::Linear { min: -63.5, step: 0.5, level_one_folded: true };
        let p = palette(ProductFamily::Velocity, &scale);
        assert_eq!(&p[4..8], &RANGE_FOLDED);
        assert_eq!(&p[0..4], &TRANSPARENT);
    }

    #[test]
    fn threshold_halfwords_decode_flags_signs_and_scaling() {
        use Threshold::*;
        assert_eq!(Threshold::decode(0x8002), Flag(2), "ND");
        assert_eq!(Threshold::decode(0x8003), Flag(3), "RF");
        assert_eq!(Threshold::decode(0x0140), Value { value: -64.0, prefix: "" });
        assert_eq!(Threshold::decode(0x020A), Value { value: 10.0, prefix: "" }, "+10");
        assert_eq!(Threshold::decode(0x1019), Value { value: 2.5, prefix: "" }, "one decimal");
        assert_eq!(Threshold::decode(0x4119), Value { value: -0.25, prefix: "" }, "two decimals, minus");
        assert_eq!(Threshold::decode(0x0846), Value { value: 70.0, prefix: ">" });
        assert_eq!(Threshold::decode(0x0405), Value { value: 5.0, prefix: "<" });
    }

    #[test]
    fn scale_offset_levels() {
        // ZDR's typical header: scale 16, offset 128, levels 2–255.
        let zdr = ValueScale::ScaleOffset { scale: 16.0, offset: 128.0, first_data_level: 2, last_data_level: 255, factor: 1.0 };
        assert_eq!(zdr.classify(0), Level::Empty);
        assert_eq!(zdr.classify(1), Level::RangeFolded);
        assert_eq!(zdr.value(128), Some(0.0));
        assert_eq!(zdr.value(2), Some(-7.875));
        assert_eq!(zdr.level_of(0.0), Some(128.0));
        // KDP stops at its HW36 maximum data level.
        let kdp = ValueScale::ScaleOffset { scale: 20.0, offset: 43.0, first_data_level: 2, last_data_level: 243, factor: 1.0 };
        assert_eq!(kdp.value(243), Some(10.0));
        assert_eq!(kdp.classify(244), Level::Empty);
    }

    #[test]
    fn categorical_levels() {
        assert_eq!(ValueScale::Categorical.classify(0), Level::Empty);
        assert_eq!(ValueScale::Categorical.classify(60), Level::Category(60));
        assert_eq!(ValueScale::Categorical.classify(150), Level::RangeFolded);
        assert_eq!(ValueScale::Categorical.value(60), None);
    }

    #[test]
    fn value_scale_skips_threshold_and_folded_levels() {
        let r = RadarRaster::mock();
        assert_eq!(r.value_of(0), None);
        assert_eq!(r.value_of(1), None);
        assert_eq!(r.value_of(2), Some(-32.0));
        assert_eq!(r.value_of(2 + 104), Some(20.0));
        assert_eq!(r.value_of(255), Some(94.5));
    }

    #[test]
    fn mock_has_documented_pattern() {
        let r = RadarRaster::mock();
        assert_eq!(r.levels.len(), 720 * 460);
        assert_eq!(r.level(0, 200), 0); // north spoke
        assert_eq!(r.level(180, 200), 0); // east spoke (90°)
        assert_eq!(r.level(360, 105), RadarRaster::MOCK_RING_LEVEL); // marker ring
        assert_eq!(r.value_of(RadarRaster::MOCK_RING_LEVEL), Some(72.5));
        assert_eq!(r.color(RadarRaster::MOCK_RING_LEVEL), [0x98, 0x54, 0xC6, 0xFF]);
        assert_eq!(r.color((2 + 105 * 253 / 459) as u8)[3], 0, "the ramp is transparent under the ring");
        assert_eq!(r.level(360, 0), 2);
        assert_eq!(r.level(360, 459), 255);
        assert_eq!(r.color(1), TRANSPARENT);
    }
}
