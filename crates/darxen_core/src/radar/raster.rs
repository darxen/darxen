//! Radial products → a fixed azimuth × range grid of levels, plus a palette.
//!
//! This is the renderer-neutral form of a sweep: Flutter uploads it as a
//! texture through the bridge, and `darxen_render` uploads it with `wgpu`.

use thiserror::Error;

use super::{
    pdb::{OperationalMode, ProductDescription},
    product_info::{product_info, Network, ProductInfo, ProductKind},
    symbology::{RadialData, RadialEncoding},
    Level3Product,
};

/// Why a product cannot be rasterised.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RasterError {
    /// Not one of the radial products in the product table.
    #[error("product code {0} is not a supported radial product")]
    UnsupportedProduct(i16),
    /// The product has no radial data packet.
    #[error("product {0} has no radial packet")]
    NoRadialPacket(i16),
}

/// One sweep on a regular polar grid.
///
/// `levels` is `num_radials` rows of `num_bins` bytes:
/// * **row `i`** covers azimuths `[i, i + 1) × 360° / num_radials`, clockwise
///   from north. Rows are in azimuth order, not scan order.
/// * **column `j`** covers ranges `[j, j + 1) × bin_size_km` from the radar.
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
    /// Azimuth rows (360 or 720).
    pub num_radials: u32,
    /// Range bins counted from the radar (0 km).
    pub num_bins: u32,
    /// Range of the first bin that carries data (bins before it are level 0).
    pub first_bin_km: f32,
    /// Range covered by one bin.
    pub bin_size_km: f32,
    /// `num_bins × bin_size_km`.
    pub max_range_km: f32,
    /// `num_radials × num_bins` levels, row-major (see type docs).
    pub levels: Vec<u8>,
    /// 256 straight-alpha RGBA entries, indexed by level.
    pub palette_rgba: Vec<u8>,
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
    /// Elevation angle (HW30 ÷ 10).
    pub elevation_deg: Option<f32>,
    /// Volume scan start, Unix seconds (UTC).
    pub volume_scan_epoch: i64,
    /// Product generation time, Unix seconds (UTC).
    pub generation_epoch: Option<i64>,
    /// Volume scan number (HW20, 1–80).
    pub volume_scan_number: u16,
    /// Radar height above mean sea level (HW15).
    pub radar_height_ft: i16,
    /// Maximum value in the sweep, where the PDB carries one.
    pub max_value: Option<MaxValue>,
    /// How levels map to values.
    pub value_scale: ValueScale,
}

/// A product's maximum value, from PDB HW47/HW48 (ICD Table V).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MaxValue {
    Reflectivity { dbz: f32 },
    /// Maximum inbound (≤ 0) and outbound (≥ 0) velocities.
    Velocity { inbound_kt: f32, outbound_kt: f32 },
}

/// Units of [`ValueScale`] values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Units {
    Dbz,
    MetersPerSecond,
}

/// Level → value: level `n ≥ first_level` is `min + (n − first_level) × step`.
/// Levels below `first_level` are below threshold (0), and missing
/// (reflectivity) or range folded (velocity) (1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ValueScale {
    pub first_level: u8,
    pub min: f32,
    pub step: f32,
    pub units: Units,
    /// The 16-level products' scale is an approximation, not read from the
    /// product's own thresholds.
    pub approximate: bool,
}

impl ValueScale {
    /// Value of `level`, `None` for below threshold and missing / range folded.
    pub fn value(&self, level: u8) -> Option<f32> {
        (level >= self.first_level).then(|| self.min + f32::from(level - self.first_level) * self.step)
    }
}

impl RadarRaster {
    /// Rasterises the first radial packet of a decoded product.
    pub fn from_product(product: &Level3Product) -> Result<Self, RasterError> {
        frame_from_product(product)
    }

    /// Level at azimuth row `row`, range bin `bin`.
    pub fn level(&self, row: usize, bin: usize) -> u8 {
        self.levels[row * self.num_bins as usize + bin]
    }

    /// Value of `level` (see [`ValueScale`]); `None` for 0 (below threshold)
    /// and 1 (missing, or range folded for velocity).
    pub fn value_of(&self, level: u8) -> Option<f32> {
        self.metadata.value_scale.value(level)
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
                volume_scan_epoch: 0,
                generation_epoch: Some(30),
                volume_scan_number: 1,
                radar_height_ft: 122,
                max_value: Some(MaxValue::Reflectivity { dbz: 94.5 }),
                value_scale: ValueScale {
                    first_level: 2,
                    min: -32.0,
                    step: 0.5,
                    units: Units::Dbz,
                    approximate: false,
                },
            },
            num_radials: ROWS as u32,
            num_bins: BINS as u32,
            first_bin_km: 0.0,
            bin_size_km: 1.0,
            max_range_km: BINS as f32,
            levels,
            palette_rgba: reflectivity_palette(-32.0, 0.5),
        }
    }
}

fn frame_from_product(product: &Level3Product) -> Result<RadarRaster, RasterError> {
    let pdb = &product.description;
    let info = product_info(pdb.product_code).ok_or(RasterError::UnsupportedProduct(pdb.product_code))?;
    let bin_size_km = info.bin_size_km;
    let data = product
        .symbology
        .as_ref()
        .and_then(|s| s.radials.first())
        .ok_or(RasterError::NoRadialPacket(pdb.product_code))?;

    let rows = azimuth_rows(data);
    let num_bins = usize::from(data.first_bin) + usize::from(data.bin_count);
    let levels = resample_to_azimuth_grid(data, rows, num_bins);

    let value_scale = value_scale(data.encoding, info.kind, pdb);
    let palette_rgba = match info.kind {
        ProductKind::Reflectivity => reflectivity_palette(value_scale.min, value_scale.step),
        ProductKind::Velocity => velocity_palette(value_scale.min, value_scale.step),
    };

    let site_id = super::summary::awips_site_id(product.wmo.as_ref().and_then(|w| w.awips_id.as_deref()));
    let metadata = metadata(pdb, info, &site_id, value_scale);

    Ok(RadarRaster {
        site_id,
        site_lat: pdb.latitude_deg(),
        site_lon: pdb.longitude_deg(),
        metadata,
        num_radials: rows as u32,
        num_bins: num_bins as u32,
        first_bin_km: f32::from(data.first_bin) * bin_size_km,
        bin_size_km,
        max_range_km: num_bins as f32 * bin_size_km,
        levels,
        palette_rgba,
    })
}

/// Level → value scale. Digital products carry it in the PDB; 16-level ones
/// get a fixed approximation.
fn value_scale(encoding: RadialEncoding, kind: ProductKind, pdb: &ProductDescription) -> ValueScale {
    let units = match kind {
        ProductKind::Reflectivity => Units::Dbz,
        ProductKind::Velocity => Units::MetersPerSecond,
    };
    let (min, step, approximate) = match (encoding, kind) {
        (RadialEncoding::Digital256Level, _) => {
            let (min, step) = digital_scale(pdb.thresholds[0], pdb.thresholds[1]);
            (min, step, false)
        }
        // 16-level products: approximate level n ≈ 5n dBZ (precipitation mode).
        (RadialEncoding::Rle16Level, ProductKind::Reflectivity) => (-5.0, 5.0, true),
        // 16-level velocity: levels 1–7 inbound, 8–14 outbound (approximate).
        (RadialEncoding::Rle16Level, ProductKind::Velocity) => (-70.0, 10.0, true),
    };
    ValueScale { first_level: 2, min, step, units, approximate }
}

/// [`RadarMetadata`] from the PDB, per ICD 2620001 Figure 3-6 and Table V.
fn metadata(pdb: &ProductDescription, info: &ProductInfo, awips_site: &str, value_scale: ValueScale) -> RadarMetadata {
    // The radar's own location names it, which also covers non-CONUS ids
    // (TJUA, PHKI, PGUA) the AWIPS id cannot; the K/T rule is the fallback
    // for radars missing from the site table.
    let listed = crate::sites::nearest_on(info.network, pdb.latitude_deg(), pdb.longitude_deg(), 3.0)
        .map(|(site, _)| site.icao.clone());
    let site_icao = match (listed, awips_site, info.network) {
        (Some(icao), _, _) => icao,
        (None, "UNKNOWN", _) => awips_site.to_owned(),
        (None, id, Network::Wsr88d) => format!("K{id}"),
        (None, id, Network::Tdwr) => format!("T{id}"),
    };
    // HW47 / HW48 are signed; -33 marks max reflectivity as unavailable (Table V, Note 6).
    let (hw47, hw48) = (f32::from(pdb.p4 as i16), f32::from(pdb.p5 as i16));
    let max_value = match info.kind {
        _ if !info.max_value_in_pdb => None,
        ProductKind::Reflectivity if hw47 == -33.0 => None,
        ProductKind::Reflectivity => Some(MaxValue::Reflectivity { dbz: hw47 }),
        ProductKind::Velocity => Some(MaxValue::Velocity { inbound_kt: hw47, outbound_kt: hw48 }),
    };
    RadarMetadata {
        site_icao,
        product_code: pdb.product_code,
        vcp: pdb.vcp,
        mode: pdb.operational_mode(),
        // HW30 is the elevation angle × 10 for every elevation-based product
        // (Figure 3-6), which every product in the table is.
        elevation_deg: Some(f32::from(pdb.p3 as i16) / 10.0),
        volume_scan_epoch: pdb.volume_scan_timestamp().map_or(0, |t| t.timestamp()),
        generation_epoch: pdb.generation_timestamp().map(|t| t.timestamp()),
        volume_scan_number: pdb.volume_scan_number,
        radar_height_ft: pdb.height_ft,
        max_value,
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

// ---------------------------------------------------------------------------
// Palettes: level 0 = below threshold (transparent); level 1 = missing for
// reflectivity (transparent) but range folded for velocity (purple), per ICD
// 2620001 Table III notes; level n ≥ 2 = min + (n − 2) × step.
// ---------------------------------------------------------------------------

const RANGE_FOLDED: [u8; 4] = [0x77, 0x00, 0x7D, 0xFF];
const TRANSPARENT: [u8; 4] = [0; 4];

/// NWS-style reflectivity scale; values below 5 dBZ are transparent.
fn reflectivity_palette(min_dbz: f32, step_dbz: f32) -> Vec<u8> {
    const STOPS: [(f32, [u8; 3]); 15] = [
        (5.0, [0x04, 0xE9, 0xE7]),
        (10.0, [0x01, 0x9F, 0xF4]),
        (15.0, [0x03, 0x00, 0xF4]),
        (20.0, [0x02, 0xFD, 0x02]),
        (25.0, [0x01, 0xC5, 0x01]),
        (30.0, [0x00, 0x8E, 0x00]),
        (35.0, [0xFD, 0xF8, 0x02]),
        (40.0, [0xE5, 0xBC, 0x00]),
        (45.0, [0xFD, 0x95, 0x00]),
        (50.0, [0xFD, 0x00, 0x00]),
        (55.0, [0xD4, 0x00, 0x00]),
        (60.0, [0xBC, 0x00, 0x00]),
        (65.0, [0xF8, 0x00, 0xFD]),
        (70.0, [0x98, 0x54, 0xC6]),
        (75.0, [0xFD, 0xFD, 0xFD]),
    ];
    build_palette(min_dbz, step_dbz, TRANSPARENT, |dbz| {
        STOPS
            .iter()
            .rev()
            .find(|(threshold, _)| dbz >= *threshold)
            .map(|&(_, [r, g, b])| [r, g, b, 0xFF])
            .unwrap_or([0; 4])
    })
}

/// Diverging velocity scale: green inbound (negative), red outbound (positive).
fn velocity_palette(min_ms: f32, step_ms: f32) -> Vec<u8> {
    build_palette(min_ms, step_ms, RANGE_FOLDED, |v| {
        let t = (v.abs() / 30.0).clamp(0.0, 1.0);
        let strong = (0x60 as f32 + t * 0x9F as f32) as u8;
        let weak = ((1.0 - t) * 0x40 as f32) as u8;
        match v {
            v if v.abs() < 1.0 => [0x77, 0x77, 0x77, 0xFF],
            v if v < 0.0 => [weak, strong, weak, 0xFF],
            _ => [strong, weak, weak, 0xFF],
        }
    })
}

/// `level_one`: missing (transparent) or range folded, by product kind.
fn build_palette(min: f32, step: f32, level_one: [u8; 4], color: impl Fn(f32) -> [u8; 4]) -> Vec<u8> {
    let mut palette = Vec::with_capacity(256 * 4);
    for level in 0..256u16 {
        let rgba = match level {
            0 => TRANSPARENT,
            1 => level_one,
            n => color(min + f32::from(n - 2) * step),
        };
        palette.extend_from_slice(&rgba);
    }
    palette
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_maps_levels_through_thresholds() {
        let p = reflectivity_palette(-32.0, 0.5);
        let entry = |l: usize| &p[l * 4..l * 4 + 4];
        assert_eq!(entry(0), &[0, 0, 0, 0]);
        assert_eq!(entry(1), &TRANSPARENT, "level 1 is missing data for reflectivity");
        assert_eq!(entry(2 + 64)[3], 0, "0 dBZ is transparent");
        assert_eq!(entry(2 + 104), &[0x02, 0xFD, 0x02, 0xFF], "20 dBZ is bright green");
        assert_eq!(entry(2 + 124), &[0x00, 0x8E, 0x00, 0xFF], "30 dBZ is dark green");
    }

    #[test]
    fn velocity_level_one_is_range_folded() {
        let p = velocity_palette(-63.5, 0.5);
        assert_eq!(&p[4..8], &RANGE_FOLDED);
        assert_eq!(&p[0..4], &TRANSPARENT);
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
