//! FFI surface for the radar renderer.
//!
//! Rust does all per-bin work once per file: it decodes the product, resamples
//! the radials onto a fixed azimuth grid, and lays the levels out exactly as
//! the GPU texture expects. Dart only wraps the bytes in a `ui.Image`.

use darxen_core::{parse, Level3Product, RadialData, RadialEncoding};

/// Path prefix that makes [`parse_radar_file`] return a synthetic frame
/// instead of reading a file (scaffolding and render tests).
pub const MOCK_PATH_PREFIX: &str = "mock://";

/// One renderable radar sweep.
///
/// `radial_bytes` is a ready-to-upload RGBA8 texture, `num_bins` texels wide
/// and `num_radials` texels tall:
/// * **row `i`** covers azimuths `[i, i + 1) × 360° / num_radials`, clockwise
///   from north. Rows are in azimuth order, not scan order.
/// * **column `j`** covers ranges `[j, j + 1) × bin_size_km` from the radar.
/// * The level (0–255) is stored in **R**; G = B = 0 and A = 255. `dart:ui`
///   has no single-channel pixel format, and keeping A opaque means
///   premultiplication can never alter the level.
pub struct RadarFrame {
    /// Radar identifier from the AWIPS ID (e.g. `TBW`), or `"UNKNOWN"`.
    pub site_id: String,
    /// Radar latitude, decimal degrees (WGS84).
    pub site_lat: f64,
    /// Radar longitude, decimal degrees (WGS84, negative = west).
    pub site_lon: f64,
    /// Level III product code (e.g. 94 = digital reflectivity).
    pub product_code: u16,
    /// Volume scan start, Unix seconds (UTC).
    pub timestamp_epoch: i64,
    /// Texture height: azimuth rows (360 or 720).
    pub num_radials: u32,
    /// Texture width: range bins counted from the radar (0 km).
    pub num_bins: u32,
    /// Range of the first bin that carries data (bins before it are level 0).
    pub first_bin_km: f32,
    /// Range covered by one bin.
    pub bin_size_km: f32,
    /// `num_bins × bin_size_km`.
    pub max_range_km: f32,
    /// RGBA8 texture, `num_radials × num_bins × 4` bytes (see type docs).
    pub radial_bytes: Vec<u8>,
    /// 256 straight-alpha RGBA entries, indexed by level.
    pub palette_rgba: Vec<u8>,
}

/// Called once by `RustLib.init()`: installs FRB's default panic/backtrace handling.
#[flutter_rust_bridge::frb(init)]
pub fn init_app() {
    flutter_rust_bridge::setup_default_user_utils();
}

/// Decodes a Level III file into a [`RadarFrame`].
///
/// Paths starting with [`MOCK_PATH_PREFIX`] return [`mock_radar_frame`].
pub fn parse_radar_file(path: String) -> Result<RadarFrame, String> {
    if path.starts_with(MOCK_PATH_PREFIX) {
        return Ok(mock_radar_frame());
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("reading {path}: {e}"))?;
    let product = parse(&bytes).map_err(|e| format!("decoding {path}: {e}"))?;
    frame_from_product(&product)
}

/// Synthetic 720 × 460 frame for scaffolding and render tests.
///
/// * Level ramps linearly with range: bin `j` → level `2 + j × 253 / 459`.
/// * 0°–1° and 90°–91° (north and east spokes) are level 0 (transparent).
/// * Bins 100–109 are level 1 (range-folded purple) all the way around.
pub fn mock_radar_frame() -> RadarFrame {
    const ROWS: usize = 720;
    const BINS: usize = 460;
    let mut levels = vec![0u8; ROWS * BINS];
    for (row, radial) in levels.as_chunks_mut::<BINS>().0.iter_mut().enumerate() {
        let azimuth = row as f32 * 0.5;
        let spoke = (0.0..1.0).contains(&azimuth) || (90.0..91.0).contains(&azimuth);
        for (bin, level) in radial.iter_mut().enumerate() {
            *level = match (spoke, bin) {
                (true, _) => 0,
                (false, 100..=109) => 1,
                (false, _) => (2 + bin * 253 / (BINS - 1)) as u8,
            };
        }
    }
    RadarFrame {
        site_id: "MOCK".to_owned(),
        // KTBW, so the mock frame lines up with real Florida overlays.
        site_lat: 27.705,
        site_lon: -82.402,
        product_code: 94,
        timestamp_epoch: 0,
        num_radials: ROWS as u32,
        num_bins: BINS as u32,
        first_bin_km: 0.0,
        bin_size_km: 1.0,
        max_range_km: BINS as f32,
        radial_bytes: levels_to_rgba(&levels),
        palette_rgba: reflectivity_palette(-32.0, 0.5),
    }
}

// ---------------------------------------------------------------------------
// Product → frame
// ---------------------------------------------------------------------------

/// Range-bin size and value scale for the products this renderer supports.
#[derive(Debug, Clone, Copy, PartialEq)]
enum ProductKind {
    Reflectivity,
    Velocity,
}

fn product_kind(code: i16) -> Result<(ProductKind, f32), String> {
    // (kind, bin size in km), ICD 2620001 Table III / product specification.
    Ok(match code {
        19 => (ProductKind::Reflectivity, 1.0),
        20 => (ProductKind::Reflectivity, 2.0),
        27 => (ProductKind::Velocity, 1.0),
        94 => (ProductKind::Reflectivity, 1.0),
        99 => (ProductKind::Velocity, 0.25),
        153 => (ProductKind::Reflectivity, 0.25),
        154 => (ProductKind::Velocity, 0.25),
        180 => (ProductKind::Reflectivity, 0.15),
        182 => (ProductKind::Velocity, 0.15),
        186 => (ProductKind::Reflectivity, 0.3),
        other => return Err(format!("product code {other} is not a supported radial product")),
    })
}

fn frame_from_product(product: &Level3Product) -> Result<RadarFrame, String> {
    let pdb = &product.description;
    let (kind, bin_size_km) = product_kind(pdb.product_code)?;
    let data = product
        .symbology
        .as_ref()
        .and_then(|s| s.radials.first())
        .ok_or_else(|| format!("product {} has no radial packet", pdb.product_code))?;

    let rows = azimuth_rows(data);
    let num_bins = usize::from(data.first_bin) + usize::from(data.bin_count);
    let levels = resample_to_azimuth_grid(data, rows, num_bins);

    let palette_rgba = match (data.encoding, kind) {
        (RadialEncoding::Digital256Level, ProductKind::Reflectivity) => {
            let (min, step) = digital_scale(pdb.thresholds[0], pdb.thresholds[1]);
            reflectivity_palette(min, step)
        }
        (RadialEncoding::Digital256Level, ProductKind::Velocity) => {
            let (min, step) = digital_scale(pdb.thresholds[0], pdb.thresholds[1]);
            velocity_palette(min, step)
        }
        // 16-level products: approximate level n ≈ 5n dBZ (precipitation mode).
        (RadialEncoding::Rle16Level, ProductKind::Reflectivity) => reflectivity_palette(-5.0, 5.0),
        // 16-level velocity: levels 1–7 inbound, 8–14 outbound (approximate).
        (RadialEncoding::Rle16Level, ProductKind::Velocity) => velocity_palette(-70.0, 10.0),
    };

    let site_id = product
        .wmo
        .as_ref()
        .and_then(|w| w.awips_id.as_deref())
        .and_then(|id| id.get(3..))
        .filter(|id| !id.is_empty())
        .unwrap_or("UNKNOWN")
        .to_owned();

    Ok(RadarFrame {
        site_id,
        site_lat: pdb.latitude_deg(),
        site_lon: pdb.longitude_deg(),
        product_code: pdb.product_code as u16,
        timestamp_epoch: pdb
            .volume_scan_timestamp()
            .map_or(0, |t| t.timestamp()),
        num_radials: rows as u32,
        num_bins: num_bins as u32,
        first_bin_km: f32::from(data.first_bin) * bin_size_km,
        bin_size_km,
        max_range_km: num_bins as f32 * bin_size_km,
        radial_bytes: levels_to_rgba(&levels),
        palette_rgba,
    })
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

fn levels_to_rgba(levels: &[u8]) -> Vec<u8> {
    let mut rgba = vec![0u8; levels.len() * 4];
    for (px, &level) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(levels) {
        px[0] = level;
        px[3] = 0xFF;
    }
    rgba
}

/// Digital products: HW31 = minimum value × 10, HW32 = increment × 10.
fn digital_scale(min_raw: u16, step_raw: u16) -> (f32, f32) {
    (f32::from(min_raw as i16) / 10.0, f32::from(step_raw) / 10.0)
}

// ---------------------------------------------------------------------------
// Palettes: level 0 = no data (transparent), level 1 = range folded (purple),
// level n ≥ 2 = min + (n − 2) × step.
// ---------------------------------------------------------------------------

const RANGE_FOLDED: [u8; 4] = [0x77, 0x00, 0x7D, 0xFF];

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
    build_palette(min_dbz, step_dbz, |dbz| {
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
    build_palette(min_ms, step_ms, |v| {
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

fn build_palette(min: f32, step: f32, color: impl Fn(f32) -> [u8; 4]) -> Vec<u8> {
    let mut palette = Vec::with_capacity(256 * 4);
    for level in 0..256u16 {
        let rgba = match level {
            0 => [0; 4],
            1 => RANGE_FOLDED,
            n => color(min + f32::from(n - 2) * step),
        };
        palette.extend_from_slice(&rgba);
    }
    palette
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        format!(
            "{}/../../crates/darxen_core/tests/fixtures/{name}",
            env!("CARGO_MANIFEST_DIR")
        )
    }

    fn level(frame: &RadarFrame, row: usize, bin: usize) -> u8 {
        frame.radial_bytes[(row * frame.num_bins as usize + bin) * 4]
    }

    #[test]
    fn p94_frame_is_azimuth_ordered_rgba() {
        let frame = parse_radar_file(fixture("p94r0-sample.sn")).unwrap();
        assert_eq!(frame.site_id, "TBW");
        assert_eq!(frame.product_code, 94);
        assert_eq!((frame.site_lat, frame.site_lon), (27.705, -82.402));
        assert_eq!((frame.num_radials, frame.num_bins), (360, 460));
        assert_eq!(frame.max_range_km, 460.0);
        assert_eq!(frame.timestamp_epoch, 1_663_526_912); // 2022-09-18T18:48:32Z
        assert_eq!(frame.radial_bytes.len(), 360 * 460 * 4);
        assert!(frame.radial_bytes.as_chunks::<4>().0.iter().all(|p| p[1] == 0 && p[2] == 0 && p[3] == 255));
        assert_eq!(frame.palette_rgba.len(), 1024);

        // Every grid row must equal the source radial that covers its centre azimuth.
        let product = parse(&std::fs::read(fixture("p94r0-sample.sn")).unwrap()).unwrap();
        let data = &product.symbology.unwrap().radials[0];
        for radial in data.radials().take(20) {
            let centre = radial.start_angle_deg + radial.delta_angle_deg / 2.0;
            let row = (centre.rem_euclid(360.0)) as usize;
            for bin in (0..460).step_by(37) {
                assert_eq!(level(&frame, row, bin), radial.bins[bin], "row {row} bin {bin}");
            }
        }
    }

    #[test]
    fn tdwr_frame_uses_its_own_bin_size() {
        let frame = parse_radar_file(fixture("tdwr-base-48nmi-sample.last")).unwrap();
        assert_eq!(frame.site_id, "TPA");
        assert_eq!(frame.product_code, 180);
        assert_eq!(frame.bin_size_km, 0.15);
        assert!((frame.max_range_km - frame.num_bins as f32 * 0.15).abs() < 1e-3);
    }

    #[test]
    fn mock_frame_has_documented_pattern() {
        let frame = parse_radar_file(format!("{MOCK_PATH_PREFIX}test")).unwrap();
        assert_eq!(frame.radial_bytes.len(), 720 * 460 * 4);
        assert_eq!(level(&frame, 0, 200), 0); // north spoke
        assert_eq!(level(&frame, 180, 200), 0); // east spoke (90°)
        assert_eq!(level(&frame, 360, 105), 1); // range-folded ring
        assert_eq!(level(&frame, 360, 0), 2);
        assert_eq!(level(&frame, 360, 459), 255);
    }

    #[test]
    fn palette_maps_levels_through_thresholds() {
        let p = reflectivity_palette(-32.0, 0.5);
        let entry = |l: usize| &p[l * 4..l * 4 + 4];
        assert_eq!(entry(0), &[0, 0, 0, 0]);
        assert_eq!(entry(1), &RANGE_FOLDED);
        assert_eq!(entry(2 + 64)[3], 0, "0 dBZ is transparent");
        assert_eq!(entry(2 + 104), &[0x02, 0xFD, 0x02, 0xFF], "20 dBZ is bright green");
        assert_eq!(entry(2 + 124), &[0x00, 0x8E, 0x00, 0xFF], "30 dBZ is dark green");
    }

    #[test]
    fn unsupported_product_is_reported() {
        assert!(product_kind(58).is_err());
    }

    #[test]
    fn missing_file_is_an_error_string() {
        let err = parse_radar_file("/nonexistent/file".into()).err().unwrap();
        assert!(err.contains("/nonexistent/file"));
    }
}
