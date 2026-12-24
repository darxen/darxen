//! The 3D view's reflectivity volume: finding a site's newest Level II
//! volume in the AWS bucket, and resampling one into a grid the shader can
//! sample ([`VolumeGridDto`]).
//!
//! These build the URLs, read the listings, make the requests ([`level2_get`];
//! on the web, the browser does) and decode the bytes.

use darxen_core::{
    level2,
    radar::{palette::value_color, ProductFamily},
    volume::{self, VolumeGrid},
};
use flutter_rust_bridge::frb;
use darxen_fetch::{
    chrono::{TimeZone, Utc},
    level2::{newest, newest_list_urls, object_url, LEVEL2_BASE},
};

/// One volume in the bucket.
pub struct Level2VolumeKey {
    /// The object key, which [`level2_list_urls`] takes back as `after`.
    pub key: String,
    pub url: String,
    /// The volume's start, Unix seconds.
    pub scan_epoch: i64,
    pub size_bytes: u64,
}

fn base_or_default(base: Option<String>) -> String {
    base.filter(|b| !b.trim().is_empty()).unwrap_or_else(|| LEVEL2_BASE.to_owned())
}

/// The listings that find `site`'s newest volume at `now_epoch`, in order:
/// today's after `after` (the newest key known), then yesterday's, which
/// the app reads only when today's has no volume. `base` overrides the
/// bucket (a local test server).
#[flutter_rust_bridge::frb(sync)]
pub fn level2_list_urls(site: String, now_epoch: i64, after: Option<String>, base: Option<String>) -> Vec<String> {
    let now = Utc.timestamp_opt(now_epoch, 0).single().unwrap_or_else(Utc::now);
    newest_list_urls(&base_or_default(base), &site, now, after.as_deref())
}

/// The newest of `site`'s volumes in a listing that started by
/// `now_epoch`, or `None` when it has none.
#[flutter_rust_bridge::frb(sync)]
pub fn level2_newest(
    xml: String,
    site: String,
    now_epoch: i64,
    base: Option<String>,
) -> Result<Option<Level2VolumeKey>, String> {
    let now = Utc.timestamp_opt(now_epoch, 0).single().unwrap_or_else(Utc::now);
    let key = newest(&xml, &site, now).map_err(|e| e.to_string())?;
    Ok(key.map(|k| Level2VolumeKey {
        url: object_url(&base_or_default(base), &k.key),
        scan_epoch: k.time.timestamp(),
        size_bytes: k.size_bytes,
        key: k.key,
    }))
}

/// In an archive replay, the newest of `site`'s archived Level II volumes
/// (`<event>/<SITE>/L2/`, from `darxen-archive fetch --level2`) that
/// started by `now_epoch`, its `url` the file's path. `None` outside a
/// replay, and when the event has no volumes of `site` by then: the app
/// then asks the bucket, which has the event's days too.
#[flutter_rust_bridge::frb(sync)]
pub fn level2_replay_newest(site: String, now_epoch: i64) -> Option<Level2VolumeKey> {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = (site, now_epoch);
        None
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let event = darxen_fetch::replay::event()?;
        replay_newest(&event.dir, &site, now_epoch)
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn replay_newest(event_dir: &std::path::Path, site: &str, now_epoch: i64) -> Option<Level2VolumeKey> {
    let (path, key) = darxen_fetch::archive::level2_on_disk(event_dir, site)
        .into_iter()
        .rev()
        .find(|(_, k)| k.time.timestamp() <= now_epoch)?;
    Some(Level2VolumeKey {
        url: path.to_string_lossy().into_owned(),
        scan_epoch: key.time.timestamp(),
        size_bytes: key.size_bytes,
        key: key.key,
    })
}

/// The bytes of an archived volume ([`level2_replay_newest`]'s `url`).
pub fn level2_read_file(path: String) -> Result<Vec<u8>, String> {
    #[cfg(target_arch = "wasm32")]
    {
        Err(format!("{path}: no files on the web"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::fs::read(&path).map_err(|e| format!("{path}: {e}"))
    }
}

/// The body of a GET of `url`, a listing or a volume. Here rather than in
/// Dart, whose client reads a volume in small pieces on the UI isolate. Not
/// on the web, where the app's own client is the browser's.
pub fn level2_get(url: String) -> Result<Vec<u8>, String> {
    #[cfg(target_arch = "wasm32")]
    {
        Err(format!("{url}: the browser fetches this"))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        darxen_fetch::level2::get(&url).map_err(|e| e.to_string())
    }
}

/// Heights per atlas pixel: R, G and B (alpha stays 255, so
/// premultiplication can't alter the codes).
pub const LEVELS_PER_TEXEL: u32 = 3;

/// A volume's reflectivity grid as one texture.
///
/// The grid is `side × side` columns of `cell_km`, centred on the radar,
/// `levels` cells of `level_km` up. Level `k` is slice `k / 3`, channel
/// `k % 3` (R, G, B); slice `s` is the atlas tile at column `s % atlas_cols`,
/// row `s / atlas_cols`, each tile `side × side` pixels with row 0 the
/// northernmost and column 0 the westernmost. Cells hold Level II codes
/// (`dBZ = (code − 66) / 2`, 0 empty).
#[frb]
pub struct VolumeGridDto {
    pub site: String,
    /// The volume's start, Unix seconds.
    pub scan_epoch: i64,
    pub vcp: Option<u16>,
    pub side: u32,
    pub levels: u32,
    pub cell_km: f32,
    pub level_km: f32,
    pub atlas_cols: u32,
    pub atlas_rows: u32,
    pub atlas_width: u32,
    pub atlas_height: u32,
    /// `atlas_width × atlas_height × 4` bytes. Settable in Dart, which
    /// empties it once uploaded (13 MB).
    #[frb(non_final)]
    pub atlas_rgba: Vec<u8>,
    /// 256 × 2 RGBA, by code: row 0 the colour, row 1 its alpha in R (both
    /// rows opaque, as the radar's palette textures).
    pub palette_rgba: Vec<u8>,
    /// The tilts used, degrees, lowest first.
    pub tilts_deg: Vec<f32>,
    /// One above the highest level holding echo.
    pub echo_levels: u32,
    pub max_dbz: Option<f32>,
}

/// A resampled volume: its atlas for the GPU, and the grid itself, kept in
/// Rust for cross-sections.
#[frb(non_opaque)]
pub struct BuiltVolume {
    pub dto: VolumeGridDto,
    pub grid: VolumeGridHandle,
}

/// A [VolumeGrid], held by the app while its volume is shown.
#[frb(opaque)]
pub struct VolumeGridHandle(VolumeGrid);

/// A vertical cut through a volume's grid, as an image.
pub struct CrossSectionDto {
    /// From the first point to the second, km.
    pub length_km: f32,
    /// Columns, one every `step_km` from the first point.
    pub width: u32,
    pub step_km: f32,
    /// Rows, one per level, row 0 the highest.
    pub height: u32,
    pub level_km: f32,
    /// `width × height × 4` bytes, straight RGBA, clear where empty.
    pub rgba: Vec<u8>,
    /// The cut's highest reflectivity, dBZ.
    pub max_dbz: Option<f32>,
    /// One above the highest row from the bottom holding echo.
    pub echo_levels: u32,
}

impl VolumeGridHandle {
    /// The cut from (`ax`, `ay`) to (`bx`, `by`), km east and north of the
    /// radar.
    #[frb(sync)]
    pub fn cross_section(&self, ax: f32, ay: f32, bx: f32, by: f32) -> CrossSectionDto {
        let s = self.0.cross_section((ax, ay), (bx, by));
        let mut rgba = Vec::with_capacity(s.codes.len() * 4);
        let mut max_code = 0;
        let mut echo_levels = 0;
        for (i, &code) in s.codes.iter().enumerate() {
            let colour = volume::dbz_of(code).map_or([0; 4], |dbz| value_color(ProductFamily::Reflectivity, dbz));
            rgba.extend_from_slice(&colour);
            if code >= 2 {
                max_code = max_code.max(code);
                echo_levels = echo_levels.max(s.levels - i / s.columns);
            }
        }
        CrossSectionDto {
            length_km: s.length_km,
            width: s.columns as u32,
            step_km: volume::SECTION_STEP_KM,
            height: s.levels as u32,
            level_km: volume::LEVEL_KM,
            rgba,
            max_dbz: volume::dbz_of(max_code),
            echo_levels: echo_levels as u32,
        }
    }
}

/// Decodes a Level II volume and resamples its reflectivity.
pub fn build_volume(bytes: Vec<u8>) -> Result<BuiltVolume, String> {
    let _span = darxen_perf::span("volume", "build_volume").with("bytes", bytes.len());
    let volume = level2::decode(&bytes).map_err(|e| e.to_string())?;
    drop(bytes);
    crate::memory::trim_when_idle();
    let grid = VolumeGrid::from_volume(&volume);
    Ok(BuiltVolume { dto: grid_dto(&volume, &grid), grid: VolumeGridHandle(grid) })
}

fn grid_dto(volume: &level2::Level2Volume, grid: &VolumeGrid) -> VolumeGridDto {
    let side = grid.side as u32;
    let slices = (grid.levels as u32).div_ceil(LEVELS_PER_TEXEL);
    let atlas_cols = slices.min(5);
    let atlas_rows = slices.div_ceil(atlas_cols);
    let (width, height) = (atlas_cols * side, atlas_rows * side);
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    for px in rgba.as_chunks_mut::<4>().0 {
        px[3] = 0xFF;
    }
    let plane = grid.side * grid.side;
    for level in 0..grid.levels {
        let slice = level as u32 / LEVELS_PER_TEXEL;
        let channel = (level as u32 % LEVELS_PER_TEXEL) as usize;
        let (x0, y0) = ((slice % atlas_cols) * side, (slice / atlas_cols) * side);
        let codes = &grid.codes[level * plane..(level + 1) * plane];
        for row in 0..side {
            let src = &codes[(row * side) as usize..((row + 1) * side) as usize];
            let dst = (((y0 + row) * width + x0) * 4) as usize;
            for (col, &code) in src.iter().enumerate() {
                rgba[dst + col * 4 + channel] = code;
            }
        }
    }
    VolumeGridDto {
        site: volume.site.clone(),
        scan_epoch: volume.start_ms.div_euclid(1000),
        vcp: volume.vcp,
        side,
        levels: grid.levels as u32,
        cell_km: volume::CELL_KM,
        level_km: volume::LEVEL_KM,
        atlas_cols,
        atlas_rows,
        atlas_width: width,
        atlas_height: height,
        atlas_rgba: rgba,
        palette_rgba: palette(),
        tilts_deg: grid.tilts_deg.clone(),
        echo_levels: grid.echo_levels as u32,
        max_dbz: grid.max_dbz,
    }
}

/// The reflectivity colours by code, split as [`VolumeGridDto::palette_rgba`].
fn palette() -> Vec<u8> {
    let mut out = vec![0u8; 256 * 2 * 4];
    for code in 0..=255u8 {
        let [r, g, b, a] = volume::dbz_of(code).map_or([0; 4], |dbz| value_color(ProductFamily::Reflectivity, dbz));
        let i = usize::from(code) * 4;
        out[i..i + 4].copy_from_slice(&[r, g, b, 0xFF]);
        let j = (256 + usize::from(code)) * 4;
        out[j..j + 4].copy_from_slice(&[a, 0, 0, 0xFF]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listing_round_trip() {
        let urls = level2_list_urls("KTBW".into(), 1_664_395_080, None, None);
        assert_eq!(urls.len(), 2);
        assert!(urls[0].contains("prefix=2022%2F09%2F28%2FKTBW%2F"), "{}", urls[0]);
        let xml = "<ListBucketResult><Contents><Key>2022/09/28/KTBW/KTBW20220928_190142_V06</Key>\
                   <Size>18626346</Size></Contents></ListBucketResult>";
        let key = level2_newest(xml.into(), "KTBW".into(), 1_664_395_080, None).unwrap().unwrap();
        assert_eq!(key.scan_epoch, 1_664_391_702);
        assert_eq!(key.url, "https://unidata-nexrad-level2.s3.amazonaws.com/2022/09/28/KTBW/KTBW20220928_190142_V06");
        assert!(level2_newest("<Error/>".into(), "KTBW".into(), 1_664_395_080, None).is_err());
    }

    #[test]
    fn the_newest_archived_volume_by_the_replay_clock() {
        let event = tempfile::tempdir().unwrap();
        let l2 = event.path().join("KTBW/L2");
        std::fs::create_dir_all(&l2).unwrap();
        for name in ["KTBW20220928_190142_V06", "KTBW20220928_190822_V06", "KTBW20220928_191501_V06.part"] {
            std::fs::write(l2.join(name), b"volume").unwrap();
        }
        // 19:10Z: the volume that started at 19:08:22, not the partial one.
        let at_1910 = 1_664_392_200;
        let k = replay_newest(event.path(), "KTBW", at_1910).unwrap();
        assert_eq!((k.key.as_str(), k.scan_epoch, k.size_bytes), ("KTBW20220928_190822_V06", 1_664_392_102, 6));
        assert_eq!(level2_read_file(k.url).unwrap(), b"volume");
        assert!(replay_newest(event.path(), "KTBW", 1_664_391_000).is_none(), "before the first");
        assert!(replay_newest(event.path(), "KMLB", at_1910).is_none(), "no volumes there");
        assert!(level2_read_file("/nonexistent/volume".into()).is_err());
    }

    #[test]
    fn atlas_layout() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../crates/darxen_core/tests/samples/ian-ktbw-2022-09-28/KTBW20220928_190142_V06"
        );
        let built = build_volume(std::fs::read(path).unwrap()).unwrap();
        let g = &built.dto;
        assert_eq!((g.side, g.levels), (460, 40));
        // 40 levels in 14 slices of 3: 5 tiles across, 3 down.
        assert_eq!((g.atlas_cols, g.atlas_rows, g.atlas_width, g.atlas_height), (5, 3, 2300, 1380));
        assert_eq!(g.atlas_rgba.len(), 2300 * 1380 * 4);
        assert!(g.atlas_rgba.as_chunks::<4>().0.iter().all(|px| px[3] == 0xFF));
        assert_eq!(g.scan_epoch, 1_664_391_702);
        assert_eq!(g.vcp, Some(112));

        // The grid's cell and its atlas texel agree.
        let volume = level2::decode(&std::fs::read(path).unwrap()).unwrap();
        let grid = VolumeGrid::from_volume(&volume);
        for (level, row, col) in [(0usize, 300usize, 200usize), (4, 330, 180), (11, 250, 250), (20, 260, 170)] {
            let want = grid.codes[(level * 460 + row) * 460 + col];
            let slice = level / 3;
            let (x, y) = ((slice % 5) * 460 + col, (slice / 5) * 460 + row);
            assert_eq!(g.atlas_rgba[(y * 2300 + x) * 4 + level % 3], want, "level {level} row {row} col {col}");
        }
        // Palette: 50 dBZ (code 166) is coloured and opaque; empty is clear.
        assert_eq!(g.palette_rgba[(256 + 166) * 4], 0xFF);
        assert_eq!(g.palette_rgba[256 * 4], 0);

        // A cut south from the radar through Ian's eyewall.
        let s = built.grid.cross_section(0.0, -40.0, 0.0, -160.0);
        assert_eq!((s.width, s.height), (241, 40));
        assert_eq!(s.rgba.len(), 241 * 40 * 4);
        assert!(s.max_dbz.unwrap() >= 45.0, "{:?}", s.max_dbz);
        assert!(s.echo_levels >= 20, "tops above 10 km: {}", s.echo_levels);
        // The bottom row has echo; the clear pixels are fully clear.
        let bottom = &s.rgba[(39 * 241 * 4) as usize..];
        assert!(bottom.as_chunks::<4>().0.iter().any(|px| px[3] == 0xFF));
        assert!(s.rgba.as_chunks::<4>().0.iter().all(|px| px[3] == 0xFF || *px == [0; 4]));
    }
}
