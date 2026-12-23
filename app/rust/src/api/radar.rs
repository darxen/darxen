//! FFI surface for the radar renderer.
//!
//! Rust does all per-bin work once per file: it decodes the product, resamples
//! the radials onto a fixed azimuth grid, and lays the levels out exactly as
//! the GPU texture expects. Dart only wraps the bytes in a `ui.Image`.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};
#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

use darxen_core::radar::{self, RadarRaster, SweepGeometry};
use flutter_rust_bridge::frb;

use super::annotation::FrameInfo;
use darxen_fetch::LIVE_URI_SCHEME;
#[cfg(not(target_arch = "wasm32"))]
use darxen_fetch::{default_cache_dir, AnyRemote, CacheConfig, RadarCache, SourceId};

/// Path prefix that makes [`parse_radar_file`] return a synthetic frame
/// instead of reading a file (scaffolding and render tests).
pub const MOCK_PATH_PREFIX: &str = "mock://";

/// Path prefix of frames held in memory ([`put_cached_frame_bytes`]):
/// `webcache://<site>/<product>/<scan>_<mtime>_<seq>.sn`. The web app has no
/// file system, so its live watcher stores each frame here and hands the
/// path around like a cache file's.
pub const WEB_CACHE_PREFIX: &str = "webcache://";

/// Frames by `webcache://` path. Shared bytes: a decode clones the `Arc`,
/// not the file.
static WEB_FRAMES: Mutex<Option<HashMap<String, Arc<[u8]>>>> = Mutex::new(None);

fn web_frames<T>(f: impl FnOnce(&mut HashMap<String, Arc<[u8]>>) -> T) -> T {
    f(WEB_FRAMES.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_with(HashMap::new))
}

/// Holds `bytes` in memory as `path` (a [`WEB_CACHE_PREFIX`] path), for
/// [`parse_radar_file`]. Replaces any earlier bytes at that path.
#[flutter_rust_bridge::frb(sync)]
pub fn put_cached_frame_bytes(path: String, bytes: Vec<u8>) -> Result<(), String> {
    if !path.starts_with(WEB_CACHE_PREFIX) {
        return Err(format!("not a {WEB_CACHE_PREFIX} path: {path}"));
    }
    web_frames(|frames| frames.insert(path, bytes.into()));
    Ok(())
}

/// Frees the in-memory frames under `prefix` that are not in `keep_paths`
/// (a watch's window moved on). Returns how many were freed.
#[flutter_rust_bridge::frb(sync)]
pub fn retain_cached_frames(prefix: String, keep_paths: Vec<String>) -> u32 {
    web_frames(|frames| {
        let before = frames.len();
        frames.retain(|path, _| !path.starts_with(&prefix) || keep_paths.contains(path));
        (before - frames.len()) as u32
    })
}

/// The process-wide live-data cache, created on first use at
/// [`default_cache_dir`] unless [`set_radar_cache_dir`] chose another root,
/// with the root it was asked for. In an archive replay it reads the event
/// (and keeps its frames apart: see [`RadarCache::auto`]).
#[cfg(not(target_arch = "wasm32"))]
static LIVE_CACHE: Mutex<Option<(PathBuf, Arc<RadarCache<AnyRemote>>)>> = Mutex::new(None);

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn live_cache() -> Arc<RadarCache<AnyRemote>> {
    let mut cache = LIVE_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    let (_, cache) = cache.get_or_insert_with(|| {
        let root = default_cache_dir();
        (root.clone(), Arc::new(RadarCache::auto(CacheConfig::new(root))))
    });
    Arc::clone(cache)
}

/// One renderable radar frame: a polar sweep or a whole-volume grid.
///
/// `radial_bytes` is a ready-to-upload RGBA8 texture, `texture_width` ×
/// `texture_height` texels. For a polar sweep (`grid` false) that is
/// `num_bins` × `num_radials`:
/// * **row `i`** covers azimuths `[i, i + 1) × 360° / num_radials`, clockwise
///   from north. Rows are in azimuth order, not scan order.
/// * **column `j`** covers ranges `[j, j + 1) × bin_size_km` from the radar.
///
/// For a grid (`grid` true) it is `cols` × `rows` square cells of `cell_km`,
/// centred on the radar, row 0 the northernmost and column 0 the westernmost.
///
/// Each texel is [`RadarRaster::level_texels`]: the level (0–255) in **R**,
/// its smoothing code in **G**, its kind in **B** (0 empty, 128 flag, 255
/// value), and A = 255. Keeping A opaque means premultiplication can never
/// alter the other channels.
#[frb]
pub struct RadarFrame {
    /// Radar identifier from the AWIPS ID (e.g. `TBW`), or `"UNKNOWN"`.
    pub site_id: String,
    /// Radar latitude, decimal degrees (WGS84).
    pub site_lat: f64,
    /// Radar longitude, decimal degrees (WGS84, negative = west).
    pub site_lon: f64,
    /// Product, scan and value-scale details, for `annotate_frame`.
    pub info: FrameInfo,
    /// A whole-volume grid, not a polar sweep.
    pub grid: bool,
    /// Texture width: range bins, or grid columns.
    pub texture_width: u32,
    /// Texture height: azimuth rows, or grid rows.
    pub texture_height: u32,
    /// Polar: azimuth rows (360 or 720); 0 for a grid.
    pub num_radials: u32,
    /// Polar: range bins counted from the radar (0 km); 0 for a grid.
    pub num_bins: u32,
    /// Polar: range of the first bin that carries data (bins before it are
    /// level 0).
    pub first_bin_km: f32,
    /// Polar: range covered by one bin.
    pub bin_size_km: f32,
    /// Grid: columns and rows; 0 for a polar sweep.
    pub cols: u32,
    pub rows: u32,
    /// Grid: the side of one cell, km.
    pub cell_km: f32,
    /// How far the data reaches: `num_bins × bin_size_km`, or half the
    /// grid's width.
    pub max_range_km: f32,
    /// RGBA8 texture, `texture_width × texture_height × 4` bytes (see type
    /// docs).
    ///
    /// Settable in Dart, which empties it once uploaded: 5 MB for a
    /// super-resolution sweep.
    #[frb(non_final)]
    pub radial_bytes: Vec<u8>,
    /// 256 straight-alpha RGBA entries, indexed by level.
    pub palette_rgba: Vec<u8>,
    /// Whether the frame can be drawn smoothed (every product but HCA).
    pub smoothable: bool,
    /// 256 straight-alpha RGBA entries, indexed by smoothing code.
    pub code_palette_rgba: Vec<u8>,
}

/// Called once by `RustLib.init()`: installs FRB's default panic/backtrace
/// handling and logger, capped at info: FRB's Android logger passes
/// everything, and `ureq` traces each response as a hex dump (thousands of
/// logcat lines a fetch, pushing everything else out of the buffer).
#[flutter_rust_bridge::frb(init)]
pub fn init_app() {
    flutter_rust_bridge::setup_default_user_utils();
    log::set_max_level(log::LevelFilter::Info);
}

/// Where live frames are cached (`<dir>/level3/<site>/<product>/`). Call
/// before the first `live://` load on platforms without a usable default
/// (mobile: pass the app's cache directory). Frames already loaded stay valid;
/// later loads use the new directory. Not used on the web (no files).
#[flutter_rust_bridge::frb(sync)]
pub fn set_radar_cache_dir(path: String) -> Result<(), String> {
    #[cfg(target_arch = "wasm32")]
    {
        Err(format!("no cache directory on the web: {path}"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let root = PathBuf::from(&path);
        if !root.is_absolute() {
            return Err(format!("cache directory must be absolute: {path}"));
        }
        let mut cache = LIVE_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
        if cache.as_ref().is_none_or(|(asked, _)| *asked != root) {
            // Shares the one tgftp connection with any previous cache.
            *cache = Some((root.clone(), Arc::new(RadarCache::auto(CacheConfig::new(root)))));
        }
        Ok(())
    }
}

/// Decodes a Level III file into a [`RadarFrame`].
///
/// * Paths starting with [`MOCK_PATH_PREFIX`] return [`mock_radar_frame`].
/// * [`WEB_CACHE_PREFIX`] paths decode the bytes [`put_cached_frame_bytes`]
///   stored.
/// * `live://<site>[/<product>]` (e.g. `live://KTBW/P94R0`, `live://KTBW`)
///   loads the newest scan from the NWS server through the on-disk cache:
///   cached scans are never downloaded twice, the server is listed at most
///   once a minute per product, and when it is unreachable the newest cached
///   scan is used.
pub fn parse_radar_file(path: String) -> Result<RadarFrame, String> {
    let _span = darxen_perf::span("decode", "parse_radar_file").with("path", &path);
    if path.starts_with(MOCK_PATH_PREFIX) {
        return Ok(mock_radar_frame());
    }
    if path.get(..LIVE_URI_SCHEME.len()).is_some_and(|s| s.eq_ignore_ascii_case(LIVE_URI_SCHEME)) {
        return load_live(&path).map_err(|e| format!("{path}: {e}"));
    }
    parse_radar_bytes(read_frame_bytes(&path)?).map_err(|e| format!("{path}: {e}"))
}

/// A cached file's bytes: one the web watcher holds in memory
/// ([`WEB_CACHE_PREFIX`]), else one on disk.
pub(crate) fn read_frame_bytes(path: &str) -> Result<Vec<u8>, String> {
    if path.starts_with(WEB_CACHE_PREFIX) {
        return web_frames(|frames| frames.get(path).map(|b| b.to_vec()))
            .ok_or_else(|| format!("{path}: not in the web cache (evicted?)"));
    }
    let mut span = darxen_perf::span("decode", "read");
    let bytes = std::fs::read(path).map_err(|e| format!("reading {path}: {e}"))?;
    span.arg("bytes", bytes.len());
    Ok(bytes)
}

/// Decodes an in-memory Level III file into a [`RadarFrame`].
///
/// For platforms without a file system path to hand (web, Android content
/// URIs, network downloads); [`parse_radar_file`] reads the file and calls this.
pub fn parse_radar_bytes(bytes: Vec<u8>) -> Result<RadarFrame, String> {
    let mut span = darxen_perf::span("decode", "parse").with("bytes", bytes.len());
    let product = radar::parse(&bytes).map_err(|e| format!("decoding: {e}"))?;
    span.arg("product", product.description.product_code);
    drop(span);
    crate::memory::trim_when_idle();
    let raster = {
        let _span = darxen_perf::span("decode", "raster");
        RadarRaster::from_product(&product).map_err(|e| e.to_string())?
    };
    let mut span = darxen_perf::span("decode", "texels");
    let frame = RadarFrame::from(raster);
    span.arg("texture", format_args!("{}x{}", frame.texture_width, frame.texture_height));
    Ok(frame)
}

#[cfg(target_arch = "wasm32")]
fn load_live(_uri: &str) -> Result<RadarFrame, String> {
    Err("live:// is loaded by the web live watcher, not here".to_owned())
}

#[cfg(not(target_arch = "wasm32"))]
fn load_live(uri: &str) -> Result<RadarFrame, String> {
    let source = SourceId::parse_live_uri(uri).map_err(|e| e.to_string())?;
    let frame = {
        let _span = darxen_perf::span("fetch", "fetch_latest").with("source", &source);
        live_cache().fetch_latest(&source).map_err(|e| e.to_string())?
    };
    parse_radar_bytes(frame.read().map_err(|e| e.to_string())?)
}

/// Synthetic 720 × 460 frame for scaffolding and render tests
/// (see [`RadarRaster::mock`] for the pattern).
pub fn mock_radar_frame() -> RadarFrame {
    RadarFrame::from(RadarRaster::mock())
}

impl From<RadarRaster> for RadarFrame {
    fn from(r: RadarRaster) -> Self {
        let (texture_width, texture_height) = r.geometry.texture_size();
        let mut frame = RadarFrame {
            radial_bytes: r.level_texels(),
            info: FrameInfo::from(&r.metadata),
            site_id: r.site_id,
            site_lat: r.site_lat,
            site_lon: r.site_lon,
            grid: false,
            texture_width,
            texture_height,
            num_radials: 0,
            num_bins: 0,
            first_bin_km: 0.0,
            bin_size_km: 0.0,
            cols: 0,
            rows: 0,
            cell_km: 0.0,
            max_range_km: r.max_range_km,
            palette_rgba: r.palette_rgba,
            smoothable: r.smoothable,
            code_palette_rgba: r.code_palette_rgba,
        };
        match r.geometry {
            SweepGeometry::Polar { num_radials, num_bins, first_bin_km, bin_size_km } => {
                (frame.num_radials, frame.num_bins) = (num_radials, num_bins);
                (frame.first_bin_km, frame.bin_size_km) = (first_bin_km, bin_size_km);
            }
            SweepGeometry::Grid { cols, rows, cell_km } => {
                (frame.grid, frame.cols, frame.rows, frame.cell_km) = (true, cols, rows, cell_km);
            }
        }
        frame
    }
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
        assert_eq!(frame.info.product_code, 94);
        assert_eq!(frame.info.site_icao, "KTBW");
        assert_eq!((frame.site_lat, frame.site_lon), (27.705, -82.402));
        assert_eq!((frame.num_radials, frame.num_bins), (360, 460));
        assert_eq!(frame.max_range_km, 460.0);
        assert_eq!(frame.info.volume_scan_epoch, 1_663_526_912); // 2022-09-18T18:48:32Z
        assert_eq!(frame.radial_bytes.len(), 360 * 460 * 4);
        // G and B carry the smoothing code and kind: 0 for an empty level,
        // a code for a value.
        assert!(frame.radial_bytes.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        assert!(frame.radial_bytes.as_chunks::<4>().0.iter().all(|p| p[0] > 1 || p[1] == 0 && p[2] == 0));
        assert!(frame.radial_bytes.as_chunks::<4>().0.iter().any(|p| p[1] > 0 && p[2] == 255));
        assert_eq!(frame.palette_rgba.len(), 1024);
        assert!(frame.smoothable);
        assert_eq!(frame.code_palette_rgba.len(), 1024);

        // Every grid row must equal the source radial that covers its centre azimuth.
        let product = radar::parse(&std::fs::read(fixture("p94r0-sample.sn")).unwrap()).unwrap();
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
        assert_eq!(frame.info.product_code, 180);
        assert_eq!(frame.info.site_icao, "TTPA");
        assert_eq!(frame.bin_size_km, 0.15);
        assert!((frame.max_range_km - frame.num_bins as f32 * 0.15).abs() < 1e-3);
    }

    #[test]
    fn mock_frame_has_documented_pattern() {
        let frame = parse_radar_file(format!("{MOCK_PATH_PREFIX}test")).unwrap();
        assert_eq!(frame.radial_bytes.len(), 720 * 460 * 4);
        assert_eq!(level(&frame, 0, 200), 0); // north spoke
        assert_eq!(level(&frame, 180, 200), 0); // east spoke (90°)
        assert_eq!(level(&frame, 360, 105), RadarRaster::MOCK_RING_LEVEL); // marker ring
        assert_eq!(level(&frame, 360, 0), 2);
        assert_eq!(level(&frame, 360, 459), 255);
    }

    #[test]
    fn bytes_and_file_paths_decode_identically() {
        let path = fixture("p94r0-sample.sn");
        let from_bytes = parse_radar_bytes(std::fs::read(&path).unwrap()).unwrap();
        let from_file = parse_radar_file(path).unwrap();
        assert_eq!(from_bytes.radial_bytes, from_file.radial_bytes);
        assert_eq!(from_bytes.palette_rgba, from_file.palette_rgba);
        assert_eq!((from_bytes.site_id, from_bytes.info.volume_scan_epoch), (from_file.site_id, from_file.info.volume_scan_epoch));
        assert!(parse_radar_bytes(vec![1, 2, 3]).err().unwrap().starts_with("decoding"));
    }

    #[test]
    fn live_uris_load_from_a_fresh_cache_without_the_network() {
        use darxen_fetch::{listing::RingEntry, DiskCache};

        let dir = tempfile::tempdir().unwrap();
        let source = SourceId::new("KTBW", "N0Q").unwrap();
        let bytes = std::fs::read(fixture("p94r0-sample.sn")).unwrap();
        let disk = DiskCache::new(dir.path());
        let now = darxen_fetch::chrono::Utc::now();
        let entry = RingEntry { seq: 42, size: Some(bytes.len() as u64), mtime: now };
        disk.store(&source, &entry, &bytes).unwrap();
        disk.mark_checked(&source, now).unwrap(); // fresh: no LIST needed

        assert!(set_radar_cache_dir("relative/dir".into()).is_err());
        set_radar_cache_dir(dir.path().to_str().unwrap().into()).unwrap();
        let live = parse_radar_file("live://KTBW/P94R0".into()).unwrap();
        let file = parse_radar_file(fixture("p94r0-sample.sn")).unwrap();
        assert_eq!((live.site_id, live.info.volume_scan_epoch), (file.site_id, file.info.volume_scan_epoch));
        assert_eq!(live.radial_bytes, file.radial_bytes);
        assert_eq!(parse_radar_file("live://tbw".into()).unwrap().info.volume_scan_epoch, file.info.volume_scan_epoch);

        let err = parse_radar_file("live://KT/N0Q".into()).err().unwrap();
        assert!(err.starts_with("live://KT/N0Q: invalid live URI"), "{err}");
    }

    #[test]
    fn missing_file_is_an_error_string() {
        let err = parse_radar_file("/nonexistent/file".into()).err().unwrap();
        assert!(err.contains("/nonexistent/file"));
    }
}
