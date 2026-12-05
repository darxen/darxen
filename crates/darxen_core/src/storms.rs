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

pub use crate::radar::graphic::{AzRan, Point, StormId};
use crate::radar::{alphanumeric::TabularBlock, graphic::GraphicPacket, Level3Product};

/// Hail markers join the storm ID at the same position, to this many km.
pub const HAIL_JOIN_KM: f32 = 0.5;
/// Detections without a storm ID join the nearest cell this close (km).
pub const NEAR_CELL_KM: f32 = 10.0;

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

/// What kind of circulation a mesocyclone is (its point feature type).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MesoKind {
    /// Type 9: MDA rank ≥ 5 with a low base, the one to watch for tornadoes.
    LowBased,
    /// Type 10: MDA rank ≥ 5, elevated.
    Elevated,
    /// Type 11: MDA rank < 5.
    Weak,
    /// Types 1–4: a legacy mesocyclone (the type as given).
    Legacy(u8),
}

impl MesoKind {
    /// The kind for a point feature of type `kind`; `None` for a type that
    /// is no mesocyclone.
    pub fn from_point_feature(kind: u16) -> Option<MesoKind> {
        match kind {
            9 => Some(MesoKind::LowBased),
            10 => Some(MesoKind::Elevated),
            11 => Some(MesoKind::Weak),
            1..=4 => Some(MesoKind::Legacy(kind as u8)),
            _ => None,
        }
    }
}

/// Where a storm moves from and how fast, from the STI table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Movement {
    /// The direction it moves *from*, degrees true.
    pub from_deg: f32,
    pub speed_kt: f32,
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
    pub kind: MesoKind,
    /// The storm the table puts it in.
    pub storm_id: Option<StormId>,
    pub past: Vec<Point>,
    pub forecast: Vec<Point>,
}

impl MesoInfo {
    /// Rank ≥ 5 with a low base (type 9): the one to watch for tornadoes.
    pub fn strong(&self) -> bool {
        self.kind == MesoKind::LowBased
    }
}

/// One tornado vortex signature.
#[derive(Debug, Clone, PartialEq)]
pub struct TvsInfo {
    pub at: Point,
    pub elevated: bool,
    pub storm_id: Option<StormId>,
}

/// One storm cell and everything joined to it.
#[derive(Debug, Clone, PartialEq)]
pub struct StormCell {
    pub id: StormId,
    pub at: Point,
    /// Past positions, newest first.
    pub past: Vec<Point>,
    /// Forecast positions at 15-minute steps.
    pub forecast: Vec<Point>,
    /// `None` for a new cell.
    pub movement: Option<Movement>,
    pub hail: Option<HailInfo>,
    pub mesos: Vec<MesoInfo>,
    pub tvs: Vec<TvsInfo>,
}

impl StormCell {
    /// A cell at `at` with nothing joined yet.
    pub fn new(id: StormId, at: Point) -> StormCell {
        StormCell {
            id,
            at,
            past: Vec::new(),
            forecast: Vec::new(),
            movement: None,
            hail: None,
            mesos: Vec::new(),
            tvs: Vec::new(),
        }
    }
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
    volume: Option<DateTime<Utc>>,
    cells: Vec<StormCell>,
    orphan_mesos: Vec<MesoInfo>,
    orphan_tvs: Vec<TvsInfo>,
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
            scene.cells = sti_cells(sti.graphics());
            let movement = scene.table(StormProduct::Sti).map(Table::sti_movement).unwrap_or_default();
            for cell in &mut scene.cells {
                cell.movement = movement.iter().find(|(id, _)| *id == cell.id).and_then(|(_, m)| *m);
            }
        }
        if let Some(hail) = hail {
            for packet in hail.graphics() {
                if let GraphicPacket::Hail { at, poh, posh, max_size_in } = *packet
                    && let Some(cell) = scene.cells.iter_mut().find(|c| c.at.distance_km(at) <= HAIL_JOIN_KM)
                {
                    cell.hail = Some(HailInfo { poh, posh, max_size_in });
                }
            }
        }
        if let Some(meso) = meso {
            let rows = scene.table(StormProduct::Meso).map(Table::md_rows).unwrap_or_default();
            for mut m in md_circulations(meso.graphics()) {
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
            for t in tvs_detections(tvs.graphics()) {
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

    /// The volume's start, from the first product given.
    pub fn volume(&self) -> Option<DateTime<Utc>> {
        self.volume
    }

    /// The storm cells, in the STI's order.
    pub fn cells(&self) -> &[StormCell] {
        &self.cells
    }

    /// Mesocyclones in no known cell.
    pub fn orphan_mesos(&self) -> &[MesoInfo] {
        &self.orphan_mesos
    }

    /// TVSs in no known cell.
    pub fn orphan_tvs(&self) -> &[TvsInfo] {
        &self.orphan_tvs
    }

    /// Every mesocyclone: the cells' in order, then the orphans.
    pub fn mesos(&self) -> impl Iterator<Item = &MesoInfo> {
        self.cells.iter().flat_map(|c| &c.mesos).chain(&self.orphan_mesos)
    }

    /// Every TVS: the cells' in order, then the orphans.
    pub fn tvs(&self) -> impl Iterator<Item = &TvsInfo> {
        self.cells.iter().flat_map(|c| &c.tvs).chain(&self.orphan_tvs)
    }

    /// The cell with `id`.
    pub fn cell(&self, id: StormId) -> Option<&StormCell> {
        self.cells.iter().find(|c| c.id == id)
    }

    /// The cell named `id`, else the nearest within [`NEAR_CELL_KM`] of `at`.
    fn cell_for(&self, id: Option<StormId>, at: Point) -> Option<usize> {
        if let Some(i) = id.and_then(|id| self.cells.iter().position(|c| c.id == id)) {
            return Some(i);
        }
        self.cells
            .iter()
            .enumerate()
            .map(|(i, c)| (i, c.at.distance_km(at)))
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
    pub fn rows_for(&self, id: StormId) -> Vec<TableRows> {
        let id = id.to_string();
        let id = id.as_str();
        let mut out = Vec::new();
        for table in &self.tables {
            let stm_column = (table.product == StormProduct::Meso)
                .then(|| table.lines().find_map(|l| l.find(" STM ").map(|i| i + 1)))
                .flatten();
            let matches = |line: &str| match table.product {
                StormProduct::Sti | StormProduct::Hail => first_token(line) == Some(id),
                StormProduct::Tvs => line.split_whitespace().nth(1) == Some(id),
                StormProduct::Meso => stm_column.is_some_and(|c| column(line, c, 3).trim() == id),
            };
            let mut header = Vec::new();
            let mut rows = Vec::new();
            for page in &table.pages {
                for (i, line) in page.iter().enumerate() {
                    if table.product.is_data_row(line) && matches(line) {
                        if header.is_empty() {
                            header = table.product.header_above(page, i);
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

/// STI: per cell a current-position symbol, the storm ID at the same place,
/// then (unless new) its past and forecast tracks.
fn sti_cells(packets: &[GraphicPacket]) -> Vec<StormCell> {
    let mut cells: Vec<StormCell> = Vec::new();
    for packet in packets {
        match packet {
            GraphicPacket::StormId { at, id } => cells.push(StormCell::new(*id, *at)),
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
    if points.first().is_some_and(|&p| p.distance_km(from) < 0.5) {
        points.remove(0);
    }
    points
}

/// MD: a point feature (or legacy mesocyclone), the circulation ID as text
/// beside it, then its tracks.
fn md_circulations(packets: &[GraphicPacket]) -> Vec<MesoInfo> {
    let mut mesos: Vec<MesoInfo> = Vec::new();
    let new = |at: Point, radius_km: f32, kind: MesoKind| MesoInfo {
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
            GraphicPacket::PointFeature { at, kind, attribute } => {
                if let Some(kind) = MesoKind::from_point_feature(*kind) {
                    mesos.push(new(*at, f32::from(*attribute) * 0.25, kind));
                }
            }
            GraphicPacket::Mesocyclone { at, radius_km, correlated_shear } => {
                let kind = if *correlated_shear { MesoKind::Weak } else { MesoKind::Legacy(3) };
                mesos.push(new(*at, *radius_km, kind));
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

/// `width` characters of `line` from `start` (blank past its end).
fn column(line: &str, start: usize, width: usize) -> &str {
    let end = (start + width).min(line.len());
    line.get(start.min(end)..end).unwrap_or("")
}

impl StormProduct {
    /// Whether `line` is one of this product's table rows (not a title or
    /// header).
    fn is_data_row(self, line: &str) -> bool {
        let Some(first) = first_token(line) else { return false };
        match self {
            StormProduct::Sti => StormId::parse(first).is_some() && line.contains('/'),
            // `Y1   100   100   2.75`: no slashes.
            StormProduct::Hail => StormId::parse(first).is_some() && line.split_whitespace().count() >= 3,
            StormProduct::Meso => first.parse::<u16>().is_ok() && line.contains('/'),
            StormProduct::Tvs => first == "TVS" || first == "ETVS",
        }
    }

    /// The header lines above data row `row` of `page`: past the rows
    /// above it and the blank lines above them, the non-blank run before
    /// that.
    fn header_above(self, page: &[String], row: usize) -> Vec<String> {
        let mut i = row;
        while i > 0 && self.is_data_row(&page[i - 1]) {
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
}

/// One MD table row: circulation ID, strength rank, storm ID.
struct MdRow {
    circ_id: u16,
    rank: Option<u8>,
    storm_id: Option<StormId>,
}

impl Table {
    fn lines(&self) -> impl Iterator<Item = &str> {
        self.pages.iter().flatten().map(String::as_str)
    }

    /// STI's movement column: `(id, Some(movement))`, `None` for `NEW`.
    fn sti_movement(&self) -> Vec<(StormId, Option<Movement>)> {
        self.lines()
            .filter(|l| StormProduct::Sti.is_data_row(l))
            .filter_map(|line| {
                // `Y1     214/ 90   249/ 21     212/ 86 …`: join `214/ 90`.
                let joined = line.replace("/ ", "/").replace("/ ", "/");
                let mut tokens = joined.split_whitespace();
                let id = StormId::parse(tokens.next()?)?;
                let _az_ran = tokens.next()?;
                let movement = tokens.next()?.split_once('/').and_then(|(d, s)| {
                    Some(Movement { from_deg: d.parse().ok()?, speed_kt: s.parse().ok()? })
                });
                Some((id, movement))
            })
            .collect()
    }

    /// MD's rows, read by the header's columns: `CIRC  AZRAN   SR STM`.
    fn md_rows(&self) -> Vec<MdRow> {
        let Some(header) = self.lines().find(|l| l.contains(" STM ") && l.contains(" SR ")) else {
            return Vec::new();
        };
        // Right-aligned under `SR`, with an `L` (low-level) after it: ` 9L`, `10 `.
        let sr = header.find(" SR ").unwrap_or(0);
        let stm = header.find(" STM ").map(|i| i + 1).unwrap_or(0);
        self.lines()
            .filter(|l| StormProduct::Meso.is_data_row(l))
            .filter_map(|line| {
                let circ_id = first_token(line)?.parse().ok()?;
                let rank = column(line, sr, 3).trim().trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse().ok();
                let storm_id = StormId::parse(column(line, stm, 3).trim());
                Some(MdRow { circ_id, rank, storm_id })
            })
            .collect()
    }
}
