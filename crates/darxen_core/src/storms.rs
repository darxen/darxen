//! The RPG's storm-cell detections of one volume, joined across products:
//! storm tracks and forecasts (58 STI), hail (59 HI), mesocyclones (141 MD)
//! and tornado vortex signatures (61 TVS), all keyed by storm ID.
//!
//! [`StormScene::from_products`] takes any subset of the four. Positions are
//! km east and north of the radar, as [`crate::radar::graphic`] gives them.
//!
//! Joins:
//! * hail by position: HI's packet 19 sits exactly on the STI storm ID
//!   (within [`HAIL_JOIN_KM`]); HI carries no IDs of its own;
//! * mesocyclones by the MD table's `STM ID` column, else the nearest cell
//!   within [`NEAR_CELL_KM`];
//! * TVSs by the storm ID packet after them, else the nearest cell within
//!   [`NEAR_CELL_KM`].

use chrono::{DateTime, Utc};

use crate::radar::{
    alphanumeric::TabularBlock,
    graphic::{GraphicPacket, Point},
    Level3Product,
};

/// Hail markers join the storm ID at the same position, to this many km.
pub const HAIL_JOIN_KM: f32 = 0.5;
/// Detections without a storm ID join the nearest cell this close (km).
pub const NEAR_CELL_KM: f32 = 10.0;

const KM_PER_NMI: f32 = 1.852;

/// The four storm products.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StormProduct {
    /// 58: storm tracking information.
    Sti,
    /// 59: hail index.
    Hail,
    /// 141: mesocyclone detection.
    Meso,
    /// 61: tornado vortex signature.
    Tvs,
}

impl StormProduct {
    pub const ALL: [StormProduct; 4] = [Self::Sti, Self::Hail, Self::Meso, Self::Tvs];

    /// The product code.
    pub fn code(self) -> i16 {
        match self {
            Self::Sti => 58,
            Self::Hail => 59,
            Self::Meso => 141,
            Self::Tvs => 61,
        }
    }

    /// The short name, as the archive and the app's aliases spell it.
    pub fn alias(self) -> &'static str {
        match self {
            Self::Sti => "NST",
            Self::Hail => "NHI",
            Self::Meso => "NMD",
            Self::Tvs => "NTV",
        }
    }

    /// The product, by code.
    pub fn from_code(code: i16) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.code() == code)
    }
}

/// A storm's hail estimate (packet 19).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HailInfo {
    /// Probability of hail, %; `None` beyond the algorithm's range.
    pub poh: Option<u8>,
    /// Probability of severe hail, %.
    pub posh: Option<u8>,
    /// Maximum expected size, whole inches (the table has hundredths).
    pub max_size_in: Option<u8>,
}

/// How a hail marker is drawn: green, yellow, red.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HailLevel {
    /// Probability of hail ≥ 30 %.
    Hail,
    /// Probability of severe hail ≥ 30 %.
    Severe,
    /// Probability of severe hail ≥ 70 %, or 2 in or larger.
    Large,
}

impl HailInfo {
    /// The marker for this estimate; `None` below 30 % probability of hail
    /// (or unknown), which draws none.
    pub fn level(&self) -> Option<HailLevel> {
        let posh = self.posh.unwrap_or(0);
        if posh >= 70 || (self.max_size_in.is_some_and(|s| s >= 2) && self.poh.is_some()) {
            Some(HailLevel::Large)
        } else if posh >= 30 {
            Some(HailLevel::Severe)
        } else if self.poh.unwrap_or(0) >= 30 {
            Some(HailLevel::Hail)
        } else {
            None
        }
    }
}

/// How much older than a radar frame a storm scene may be and still be
/// shown with it, seconds.
pub const SCENE_MAX_AGE_SECS: i64 = 600;

/// Which scene goes with a frame of the volume starting at `frame_volume`
/// (Unix seconds), given the scenes' volumes: the same volume (a SAILS cut
/// belongs to its volume), else the newest up to [`SCENE_MAX_AGE_SECS`]
/// older; else none.
pub fn scene_for_volume(frame_volume: i64, scene_volumes: &[i64]) -> Option<usize> {
    scene_volumes
        .iter()
        .enumerate()
        .filter(|&(_, &v)| v <= frame_volume && frame_volume - v <= SCENE_MAX_AGE_SECS)
        .max_by_key(|&(_, &v)| v)
        .map(|(i, _)| i)
}

/// One mesocyclone (MDA circulation, or a legacy mesocyclone).
#[derive(Debug, Clone, PartialEq)]
pub struct MesoInfo {
    /// The circulation ID (`820`), from the text beside it.
    pub circ_id: Option<u16>,
    pub at: Point,
    pub radius_km: f32,
    /// Strength rank from the table (1–25; `9` of `9L`).
    pub rank: Option<u8>,
    /// Point feature type: 9 rank ≥ 5 low based, 10 rank ≥ 5 elevated,
    /// 11 rank < 5; 1–4 legacy mesocyclones.
    pub kind: u16,
    /// The storm the table puts it in.
    pub storm_id: Option<[u8; 2]>,
    pub past: Vec<Point>,
    pub forecast: Vec<Point>,
}

impl MesoInfo {
    /// Rank ≥ 5 with a low base (type 9): the one to watch for tornadoes.
    pub fn strong(&self) -> bool {
        self.kind == 9
    }
}

/// One tornado vortex signature.
#[derive(Debug, Clone, PartialEq)]
pub struct TvsInfo {
    pub at: Point,
    pub elevated: bool,
    pub storm_id: Option<[u8; 2]>,
}

/// One storm cell and everything joined to it.
#[derive(Debug, Clone, PartialEq)]
pub struct StormCell {
    /// Two characters: `C0`.
    pub id: [u8; 2],
    pub at: Point,
    /// Past positions, newest first.
    pub past: Vec<Point>,
    /// Forecast positions at 15-minute steps.
    pub forecast: Vec<Point>,
    /// Where the storm moves from (degrees) and its speed (knots), from the
    /// table; `None` for a new cell.
    pub movement: Option<(f32, f32)>,
    pub hail: Option<HailInfo>,
    pub mesos: Vec<MesoInfo>,
    pub tvs: Vec<TvsInfo>,
}

impl StormCell {
    /// The ID as text: `C0`.
    pub fn id_str(&self) -> String {
        String::from_utf8_lossy(&self.id).into_owned()
    }
}

/// Bearing (degrees clockwise from north) and range (nautical miles) of a
/// position from the radar, as the tables give them.
pub fn az_ran_nmi(at: Point) -> (f32, f32) {
    let az = at.0.atan2(at.1).to_degrees().rem_euclid(360.0);
    (az, at.0.hypot(at.1) / KM_PER_NMI)
}

/// A product's table, kept for [`StormScene::rows_for`].
#[derive(Debug, Clone, PartialEq)]
struct Table {
    product: StormProduct,
    pages: Vec<Vec<String>>,
}

/// One product's lines about a storm, with the header lines of their table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableRows {
    pub product: StormProduct,
    pub header: Vec<String>,
    pub rows: Vec<String>,
}

/// Every detection of one volume.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StormScene {
    /// The volume's start, from the first product given.
    pub volume: Option<DateTime<Utc>>,
    pub cells: Vec<StormCell>,
    /// Mesocyclones in no known cell.
    pub orphan_mesos: Vec<MesoInfo>,
    /// TVSs in no known cell.
    pub orphan_tvs: Vec<TvsInfo>,
    tables: Vec<Table>,
}

impl StormScene {
    /// Joins whichever of the four products are given (each decoded with
    /// [`crate::radar::parse`]). A product without a symbology block (61
    /// with no TVS) adds no detections.
    pub fn from_products(
        sti: Option<&Level3Product>,
        hail: Option<&Level3Product>,
        meso: Option<&Level3Product>,
        tvs: Option<&Level3Product>,
    ) -> StormScene {
        let mut scene = StormScene {
            volume: [sti, hail, meso, tvs].into_iter().flatten().find_map(|p| p.description.volume_scan_timestamp()),
            ..StormScene::default()
        };
        for (product, kind) in [(sti, StormProduct::Sti), (hail, StormProduct::Hail), (meso, StormProduct::Meso), (tvs, StormProduct::Tvs)] {
            if let Some(TabularBlock { pages }) = product.and_then(|p| p.tabular.as_ref()) {
                scene.tables.push(Table { product: kind, pages: pages.clone() });
            }
        }
        if let Some(sti) = sti {
            scene.cells = sti_cells(graphics(sti));
            let movement = sti_movement(scene.table(StormProduct::Sti));
            for cell in &mut scene.cells {
                cell.movement = movement.iter().find(|(id, _)| *id == cell.id).and_then(|(_, m)| *m);
            }
        }
        if let Some(hail) = hail {
            for packet in graphics(hail) {
                if let GraphicPacket::Hail { at, poh, posh, max_size_in } = *packet
                    && let Some(cell) = scene.cells.iter_mut().find(|c| distance(c.at, at) <= HAIL_JOIN_KM)
                {
                    cell.hail = Some(HailInfo { poh, posh, max_size_in });
                }
            }
        }
        if let Some(meso) = meso {
            let rows = md_rows(scene.table(StormProduct::Meso));
            for mut m in md_circulations(graphics(meso)) {
                if let Some(row) = m.circ_id.and_then(|id| rows.iter().find(|r| r.circ_id == id)) {
                    m.rank = m.rank.or(row.rank);
                    m.storm_id = row.storm_id;
                }
                match scene.cell_for(m.storm_id, m.at) {
                    Some(i) => scene.cells[i].mesos.push(m),
                    None => scene.orphan_mesos.push(m),
                }
            }
        }
        if let Some(tvs) = tvs {
            for t in tvs_detections(graphics(tvs)) {
                match scene.cell_for(t.storm_id, t.at) {
                    Some(i) => scene.cells[i].tvs.push(t),
                    None => scene.orphan_tvs.push(t),
                }
            }
        }
        scene
    }

    /// A scene of these cells alone (tests, hand-made scenes).
    pub fn from_cells(cells: Vec<StormCell>) -> StormScene {
        StormScene { cells, ..StormScene::default() }
    }

    /// The cell with `id`.
    pub fn cell(&self, id: [u8; 2]) -> Option<&StormCell> {
        self.cells.iter().find(|c| c.id == id)
    }

    /// The cell named `id`, else the nearest within [`NEAR_CELL_KM`] of `at`.
    fn cell_for(&self, id: Option<[u8; 2]>, at: Point) -> Option<usize> {
        if let Some(i) = id.and_then(|id| self.cells.iter().position(|c| c.id == id)) {
            return Some(i);
        }
        self.cells
            .iter()
            .enumerate()
            .map(|(i, c)| (i, distance(c.at, at)))
            .filter(|&(_, d)| d <= NEAR_CELL_KM)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    fn table(&self, product: StormProduct) -> Option<&Table> {
        self.tables.iter().find(|t| t.product == product)
    }

    /// Each product's table rows about storm `id`, verbatim, with the
    /// lines heading their columns: STI and HI rows that start with the
    /// ID, MD rows whose `STM ID` column is it, TVS rows naming it.
    pub fn rows_for(&self, id: &str) -> Vec<TableRows> {
        let mut out = Vec::new();
        for table in &self.tables {
            let stm_column = (table.product == StormProduct::Meso)
                .then(|| table.pages.iter().flatten().find_map(|l| l.find(" STM ").map(|i| i + 1)))
                .flatten();
            let is_row = |line: &str| data_row(table.product, line);
            let matches = |line: &str| match table.product {
                StormProduct::Sti | StormProduct::Hail => first_token(line) == Some(id),
                StormProduct::Tvs => line.split_whitespace().nth(1) == Some(id),
                StormProduct::Meso => stm_column.is_some_and(|c| column(line, c, 3).trim() == id),
            };
            let mut header = Vec::new();
            let mut rows = Vec::new();
            for page in &table.pages {
                for (i, line) in page.iter().enumerate() {
                    if is_row(line) && matches(line) {
                        if header.is_empty() {
                            header = header_above(table.product, page, i);
                        }
                        rows.push(line.clone());
                    }
                }
            }
            if !rows.is_empty() {
                out.push(TableRows { product: table.product, header, rows });
            }
        }
        out
    }
}

fn graphics(product: &Level3Product) -> &[GraphicPacket] {
    product.symbology.as_ref().map_or(&[], |s| s.graphics.as_slice())
}

fn distance(a: Point, b: Point) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// STI: per cell a current-position symbol, the storm ID at the same place,
/// then (unless new) its past and forecast tracks.
fn sti_cells(packets: &[GraphicPacket]) -> Vec<StormCell> {
    let mut cells: Vec<StormCell> = Vec::new();
    for packet in packets {
        match packet {
            GraphicPacket::StormId { at, id } => cells.push(StormCell {
                id: *id,
                at: *at,
                past: Vec::new(),
                forecast: Vec::new(),
                movement: None,
                hail: None,
                mesos: Vec::new(),
                tvs: Vec::new(),
            }),
            GraphicPacket::Track { forecast, packets } => {
                if let Some(cell) = cells.last_mut() {
                    let points = track_points(packets, cell.at);
                    if *forecast {
                        cell.forecast = points;
                    } else {
                        cell.past = points;
                    }
                }
            }
            _ => {}
        }
    }
    cells
}

/// A track's positions, in the order its line runs, without the starting
/// point `from` (the current position): the line's points, or the symbols'
/// when there is no line.
fn track_points(packets: &[GraphicPacket], from: Point) -> Vec<Point> {
    let line = packets.iter().find_map(|p| match p {
        GraphicPacket::LinkedVector { points, .. } if points.len() >= 2 => Some(points.clone()),
        _ => None,
    });
    let mut points = line.unwrap_or_else(|| {
        packets
            .iter()
            .filter_map(|p| match p {
                GraphicPacket::SpecialSymbol { at, .. } => Some(*at),
                _ => None,
            })
            .collect()
    });
    if points.first().is_some_and(|&p| distance(p, from) < 0.5) {
        points.remove(0);
    }
    points
}

/// MD: a point feature (or legacy mesocyclone), the circulation ID as text
/// beside it, then its tracks.
fn md_circulations(packets: &[GraphicPacket]) -> Vec<MesoInfo> {
    let mut mesos: Vec<MesoInfo> = Vec::new();
    let new = |at: Point, radius_km: f32, kind: u16| MesoInfo {
        circ_id: None,
        at,
        radius_km,
        rank: None,
        kind,
        storm_id: None,
        past: Vec::new(),
        forecast: Vec::new(),
    };
    for packet in packets {
        match packet {
            GraphicPacket::PointFeature { at, kind, attribute } if matches!(kind, 1..=4 | 9..=11) => {
                mesos.push(new(*at, f32::from(*attribute) * 0.25, *kind));
            }
            GraphicPacket::Mesocyclone { at, radius_km, correlated_shear } => {
                mesos.push(new(*at, *radius_km, if *correlated_shear { 11 } else { 3 }));
            }
            GraphicPacket::Text { text, .. } => {
                if let Some(m) = mesos.last_mut()
                    && m.circ_id.is_none()
                {
                    m.circ_id = text.trim().parse().ok();
                }
            }
            GraphicPacket::Track { forecast, packets } => {
                if let Some(m) = mesos.last_mut() {
                    let points = track_points(packets, m.at);
                    if *forecast {
                        m.forecast = points;
                    } else {
                        m.past = points;
                    }
                }
            }
            _ => {}
        }
    }
    mesos
}

/// TVS: a TVS (12) or elevated TVS (26), with the storm ID packet that
/// follows it, when there is one (placed at the cell, not the TVS).
fn tvs_detections(packets: &[GraphicPacket]) -> Vec<TvsInfo> {
    let mut out: Vec<TvsInfo> = Vec::new();
    for packet in packets {
        match packet {
            GraphicPacket::Tvs { at, elevated } => out.push(TvsInfo { at: *at, elevated: *elevated, storm_id: None }),
            &GraphicPacket::PointFeature { at, kind: kind @ 5..=8, .. } => {
                out.push(TvsInfo { at, elevated: kind == 6 || kind == 8, storm_id: None });
            }
            GraphicPacket::StormId { id, .. } => {
                if let Some(t) = out.last_mut()
                    && t.storm_id.is_none()
                {
                    t.storm_id = Some(*id);
                }
            }
            _ => {}
        }
    }
    out
}

fn first_token(line: &str) -> Option<&str> {
    line.split_whitespace().next()
}

/// Whether `line` is one of `product`'s data rows (not a title or header).
fn data_row(product: StormProduct, line: &str) -> bool {
    let Some(first) = first_token(line) else { return false };
    match product {
        StormProduct::Sti => storm_id(first).is_some() && line.contains('/'),
        // `Y1   100   100   2.75`: no slashes.
        StormProduct::Hail => storm_id(first).is_some() && line.split_whitespace().count() >= 3,
        StormProduct::Meso => first.parse::<u16>().is_ok() && line.contains('/'),
        StormProduct::Tvs => first == "TVS" || first == "ETVS",
    }
}

/// `C0` as a storm ID: a letter and a digit.
fn storm_id(token: &str) -> Option<[u8; 2]> {
    match token.as_bytes() {
        &[a, b] if a.is_ascii_uppercase() && b.is_ascii_digit() => Some([a, b]),
        _ => None,
    }
}

/// `width` characters of `line` from `start` (blank past its end).
fn column(line: &str, start: usize, width: usize) -> &str {
    let end = (start + width).min(line.len());
    line.get(start.min(end)..end).unwrap_or("")
}

/// The header lines above data row `row` of `page`: past the rows above
/// it and the blank lines above them, the non-blank run before that.
fn header_above(product: StormProduct, page: &[String], row: usize) -> Vec<String> {
    let mut i = row;
    while i > 0 && data_row(product, &page[i - 1]) {
        i -= 1;
    }
    while i > 0 && page[i - 1].trim().is_empty() {
        i -= 1;
    }
    let end = i;
    while i > 0 && !page[i - 1].trim().is_empty() {
        i -= 1;
    }
    page[i..end].to_vec()
}

/// Where a storm moves from (degrees) and its speed (knots).
type Movement = (f32, f32);

/// STI's movement column: `(id, Some((from °, kts)))`, `None` for `NEW`.
fn sti_movement(table: Option<&Table>) -> Vec<([u8; 2], Option<Movement>)> {
    let Some(table) = table else { return Vec::new() };
    table
        .pages
        .iter()
        .flatten()
        .filter(|l| data_row(StormProduct::Sti, l))
        .filter_map(|line| {
            // `Y1     214/ 90   249/ 21     212/ 86 …`: join `214/ 90`.
            let joined = line.replace("/ ", "/").replace("/ ", "/");
            let mut tokens = joined.split_whitespace();
            let id = storm_id(tokens.next()?)?;
            let _az_ran = tokens.next()?;
            let movement = tokens.next()?.split_once('/').and_then(|(d, s)| Some((d.parse().ok()?, s.parse().ok()?)));
            Some((id, movement))
        })
        .collect()
}

/// One MD table row: circulation ID, strength rank, storm ID.
struct MdRow {
    circ_id: u16,
    rank: Option<u8>,
    storm_id: Option<[u8; 2]>,
}

/// MD's rows, read by the header's columns: `CIRC  AZRAN   SR STM`.
fn md_rows(table: Option<&Table>) -> Vec<MdRow> {
    let Some(table) = table else { return Vec::new() };
    let lines: Vec<&String> = table.pages.iter().flatten().collect();
    let Some(header) = lines.iter().find(|l| l.contains(" STM ") && l.contains(" SR ")) else { return Vec::new() };
    // Right-aligned under `SR`, with an `L` (low-level) after it: ` 9L`, `10 `.
    let sr = header.find(" SR ").unwrap_or(0);
    let stm = header.find(" STM ").map(|i| i + 1).unwrap_or(0);
    lines
        .iter()
        .filter(|l| data_row(StormProduct::Meso, l))
        .filter_map(|line| {
            let circ_id = first_token(line)?.parse().ok()?;
            let rank = column(line, sr, 3).trim().trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse().ok();
            let storm_id = storm_id(column(line, stm, 3).trim());
            Some(MdRow { circ_id, rank, storm_id })
        })
        .collect()
}
