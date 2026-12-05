//! FFI surface for the storm-cell overlays: one volume's detections from
//! the 58 STI, 59 HI, 141 MD and 61 TVS products, joined
//! (`darxen_core::storms`) and flattened for painting.
//!
//! The app watches the four products like a radar loop and hands their
//! cache paths here (`webcache://` paths on the web).

use darxen_core::{
    radar::{self, graphic::Point},
    storms::{az_ran_nmi, HailLevel, MesoInfo, StormProduct, StormScene, TvsInfo},
};

use super::radar::read_frame_bytes;

/// One product's table lines about a storm, verbatim.
#[derive(Debug, Clone, PartialEq)]
pub struct StormTableDto {
    /// `Storm tracking`, `Hail`, `Mesocyclones`, `TVS`.
    pub title: String,
    /// The lines heading the table's columns.
    pub header: Vec<String>,
    pub rows: Vec<String>,
}

/// A mesocyclone, positions km east and north of the radar.
#[derive(Debug, Clone, PartialEq)]
pub struct StormMesoDto {
    pub x_km: f32,
    pub y_km: f32,
    pub radius_km: f32,
    /// Strength rank (1–25), from the table.
    pub rank: Option<u8>,
    /// Rank ≥ 5 and low based.
    pub strong: bool,
    pub circ_id: Option<u16>,
    pub storm_id: Option<String>,
    /// Past positions, `[x, y, …]`.
    pub past: Vec<f32>,
    /// Forecast positions, `[x, y, …]`.
    pub forecast: Vec<f32>,
}

/// A tornado vortex signature.
#[derive(Debug, Clone, PartialEq)]
pub struct StormTvsDto {
    pub x_km: f32,
    pub y_km: f32,
    /// An elevated TVS (ETVS).
    pub elevated: bool,
    pub storm_id: Option<String>,
}

/// One storm cell.
#[derive(Debug, Clone, PartialEq)]
pub struct StormCellDto {
    /// `C0`.
    pub id: String,
    pub x_km: f32,
    pub y_km: f32,
    /// Bearing from the radar, degrees.
    pub azimuth_deg: f32,
    /// Range from the radar, nautical miles.
    pub range_nmi: f32,
    /// Past positions, newest first, `[x, y, …]`.
    pub past: Vec<f32>,
    /// Forecast positions at 15-minute steps, `[x, y, …]`.
    pub forecast: Vec<f32>,
    /// Where it moves from, degrees, and its speed, knots; `None` for a
    /// new cell.
    pub movement_from_deg: Option<f32>,
    pub movement_kts: Option<f32>,
    /// Probability of hail and of severe hail (%), and the largest
    /// expected (whole inches); `None` when unknown.
    pub poh: Option<u8>,
    pub posh: Option<u8>,
    pub max_hail_in: Option<u8>,
    /// The hail marker: `none`, `hail` (green), `severe` (yellow), `large`
    /// (red).
    pub hail_level: String,
    /// The worst thing in it: `none`, `hail`, `severe_hail`, `meso`, `tvs`.
    pub severity: String,
    /// Its mesocyclones and TVSs (also in the scene's own lists).
    pub mesos: Vec<StormMesoDto>,
    pub tvs: Vec<StormTvsDto>,
    /// Each product's table rows about it.
    pub tables: Vec<StormTableDto>,
}

/// One volume's detections.
#[derive(Debug, Clone, PartialEq)]
pub struct StormSceneDto {
    /// The volume's start, Unix seconds; `None` if no product said.
    pub volume_epoch: Option<i64>,
    pub cells: Vec<StormCellDto>,
    /// Every mesocyclone, in a cell or not.
    pub mesos: Vec<StormMesoDto>,
    /// Every TVS, in a cell or not.
    pub tvs: Vec<StormTvsDto>,
}

/// Joins the storm products at `paths` (any of 58, 59, 141 and 61, from
/// one volume, told apart by their product codes) into one scene.
/// Unreadable files are skipped; it fails only when none can be read.
pub fn parse_storm_scene(paths: Vec<String>) -> Result<StormSceneDto, String> {
    let mut products: [Option<radar::Level3Product>; 4] = Default::default();
    let mut errors = Vec::new();
    for path in &paths {
        let parsed = read_frame_bytes(path).and_then(|bytes| radar::parse(&bytes).map_err(|e| format!("{path}: {e}")));
        match parsed {
            Ok(product) => match StormProduct::from_code(product.description.product_code) {
                Some(kind) => {
                    let slot = StormProduct::ALL.iter().position(|&p| p == kind).unwrap_or(0);
                    products[slot] = Some(product);
                }
                None => errors.push(format!("{path}: product {} is not a storm product", product.description.product_code)),
            },
            Err(e) => errors.push(e),
        }
    }
    if products.iter().all(Option::is_none) && !paths.is_empty() {
        return Err(errors.join("; "));
    }
    let [sti, hail, meso, tvs] = &products;
    Ok(scene_dto(&StormScene::from_products(sti.as_ref(), hail.as_ref(), meso.as_ref(), tvs.as_ref())))
}

fn flat(points: &[Point]) -> Vec<f32> {
    points.iter().flat_map(|&(x, y)| [x, y]).collect()
}

fn id_text(id: [u8; 2]) -> String {
    String::from_utf8_lossy(&id).into_owned()
}

fn meso_dto(m: &MesoInfo) -> StormMesoDto {
    StormMesoDto {
        x_km: m.at.0,
        y_km: m.at.1,
        radius_km: m.radius_km,
        rank: m.rank,
        strong: m.strong(),
        circ_id: m.circ_id,
        storm_id: m.storm_id.map(id_text),
        past: flat(&m.past),
        forecast: flat(&m.forecast),
    }
}

fn tvs_dto(t: &TvsInfo) -> StormTvsDto {
    StormTvsDto { x_km: t.at.0, y_km: t.at.1, elevated: t.elevated, storm_id: t.storm_id.map(id_text) }
}

fn title(product: StormProduct) -> &'static str {
    match product {
        StormProduct::Sti => "Storm tracking",
        StormProduct::Hail => "Hail",
        StormProduct::Meso => "Mesocyclones",
        StormProduct::Tvs => "TVS",
    }
}

fn scene_dto(scene: &StormScene) -> StormSceneDto {
    let cells = scene
        .cells
        .iter()
        .map(|c| {
            let (azimuth_deg, range_nmi) = az_ran_nmi(c.at);
            let level = c.hail.and_then(|h| h.level());
            let severity = if !c.tvs.is_empty() {
                "tvs"
            } else if !c.mesos.is_empty() {
                "meso"
            } else {
                match level {
                    Some(HailLevel::Severe | HailLevel::Large) => "severe_hail",
                    Some(HailLevel::Hail) => "hail",
                    None => "none",
                }
            };
            let id = c.id_str();
            StormCellDto {
                tables: scene
                    .rows_for(&id)
                    .into_iter()
                    .map(|t| StormTableDto { title: title(t.product).to_owned(), header: t.header, rows: t.rows })
                    .collect(),
                id,
                x_km: c.at.0,
                y_km: c.at.1,
                azimuth_deg,
                range_nmi,
                past: flat(&c.past),
                forecast: flat(&c.forecast),
                movement_from_deg: c.movement.map(|m| m.0),
                movement_kts: c.movement.map(|m| m.1),
                poh: c.hail.and_then(|h| h.poh),
                posh: c.hail.and_then(|h| h.posh),
                max_hail_in: c.hail.and_then(|h| h.max_size_in),
                hail_level: match level {
                    None => "none",
                    Some(HailLevel::Hail) => "hail",
                    Some(HailLevel::Severe) => "severe",
                    Some(HailLevel::Large) => "large",
                }
                .to_owned(),
                severity: severity.to_owned(),
                mesos: c.mesos.iter().map(meso_dto).collect(),
                tvs: c.tvs.iter().map(tvs_dto).collect(),
            }
        })
        .collect();
    StormSceneDto {
        volume_epoch: scene.volume.map(|v| v.timestamp()),
        cells,
        mesos: scene.cells.iter().flat_map(|c| &c.mesos).chain(&scene.orphan_mesos).map(meso_dto).collect(),
        tvs: scene.cells.iter().flat_map(|c| &c.tvs).chain(&scene.orphan_tvs).map(tvs_dto).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        format!("{}/../../crates/darxen_core/tests/fixtures/storms/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    #[test]
    fn a_volume_flattened() {
        let paths = ["ktlx-58sti.l3", "ktlx-59hi.l3", "ktlx-141md.l3", "ktlx-61tvs.l3"].map(fixture).to_vec();
        let scene = parse_storm_scene(paths).unwrap();
        assert_eq!(scene.volume_epoch, Some(1_369_081_258));
        assert_eq!(scene.cells.len(), 24);
        assert_eq!(scene.mesos.len(), 4);
        assert_eq!(scene.tvs.len(), 3);
        let m0 = scene.cells.iter().find(|c| c.id == "M0").unwrap();
        assert_eq!(m0.severity, "tvs");
        assert_eq!(m0.forecast.len(), 2);
        assert_eq!(m0.tables.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["Storm tracking", "Hail", "Mesocyclones", "TVS"]);
        let y1 = scene.cells.iter().find(|c| c.id == "Y1").unwrap();
        assert_eq!((y1.hail_level.as_str(), y1.severity.as_str()), ("large", "meso"));
        assert_eq!((y1.movement_from_deg, y1.movement_kts), (Some(249.0), Some(21.0)));
        let j2 = scene.cells.iter().find(|c| c.id == "J2").unwrap();
        assert!(j2.forecast.is_empty() && j2.movement_kts.is_none());
    }

    #[test]
    fn any_subset_and_failures() {
        let scene = parse_storm_scene(vec![fixture("ktlx-141md.l3")]).unwrap();
        assert!(scene.cells.is_empty());
        assert_eq!(scene.mesos.len(), 4);
        assert!(parse_storm_scene(vec!["/nonexistent".into()]).is_err());
        // A radar product is not a storm product.
        let radar = format!("{}/../../crates/darxen_core/tests/fixtures/p94r0-sample.sn", env!("CARGO_MANIFEST_DIR"));
        assert!(parse_storm_scene(vec![radar]).is_err());
        assert!(parse_storm_scene(Vec::new()).unwrap().cells.is_empty());
    }
}
