//! `darxen-mapprep`: turns raw NOAA / Census shapefiles into compact app assets.
//!
//! ```text
//! darxen-mapprep <extracted-dir> <asset-dir>
//! ```
//!
//! `<extracted-dir>` holds one sub-directory per extracted archive
//! (see `tools/prepare-map-assets.sh`). Outputs, all WGS84/NAD83 lon/lat:
//!
//! | output                | source                       | processing                            |
//! |-----------------------|------------------------------|---------------------------------------|
//! | `states.shp`          | Census `cb_*_us_state_500k`  | shared-border arcs, simplified        |
//! | `counties.shp`        | Census `cb_*_us_county_500k` | shared-border arcs, simplified        |
//! | `rivers.shp`          | NOAA `maj_riv`               | simplified                            |
//! | `highways.shp`        | NOAA `hways`                 | simplified                            |
//! | `cities.shp` + `.dbf` | NOAA `cities`                | `NAME` (cleaned) + `POP` columns only |
//!
//! States and counties come from the Census **cartographic boundary** files
//! (`cb_*_500k`), which are clipped to the shoreline. The TIGER/Line files
//! (`tl_*`) hold legal boundaries instead, which run 3 nmi (9 nmi off Texas
//! and Gulf Florida) out to sea: coastlines would be smooth offshore curves
//! with no bays, inlets or barrier islands.
//!
//! Polygon layers become **arcs**: every border shared by two polygons is
//! emitted once, split at junctions, then simplified once. Neighbouring
//! counties therefore share identical simplified borders (no slivers), and
//! each border is drawn once, which keeps dashed county lines clean.
//!
//! After simplification, parts that cannot show at the viewer's maximum zoom
//! are dropped ([`keep_part`]): fewer than 2 distinct vertices, open parts
//! shorter than the tolerance, and closed rings with a perimeter under 4×
//! the tolerance. Each output line reports how many it dropped.

use std::{
    collections::{HashMap, HashSet},
    fs,
    io::BufReader,
    path::{Path, PathBuf},
};

use anyhow::{bail, Context, Result};
use darxen_core::overlay::clean_city_name;
use clap::Parser;
use geo::{Coord, LineString, Simplify};
use shapefile::{
    dbase::{self, FieldName, FieldValue, Record, TableWriterBuilder},
    record::traits::HasXY,
    Point, Polyline, Shape, ShapeReader, ShapeWriter, Writer,
};

/// Simplification tolerance in degrees (~1e-5° ≈ 1.1 m of latitude).
/// 0.0005° ≈ 55 m: under 4 px of error at the viewer's 100× maximum zoom.
const BOUNDARY_TOLERANCE_DEG: f64 = 0.0005;
/// Rivers are thin context lines and the source is already coarse: 0.002°
/// (~220 m) cuts the asset from 10.9 MB to 4.1 MB.
const RIVER_TOLERANCE_DEG: f64 = 0.002;
const HIGHWAY_TOLERANCE_DEG: f64 = 0.0003;

/// Turns raw NOAA / Census shapefiles into compact app assets.
#[derive(Parser)]
#[command(name = "darxen-mapprep")]
struct Args {
    /// One sub-directory per extracted archive (see `tools/prepare-map-assets.sh`).
    extracted_dir: PathBuf,
    asset_dir: PathBuf,
}

fn main() -> Result<()> {
    let Args { extracted_dir: input, asset_dir: output } = Args::parse();
    fs::create_dir_all(&output)?;

    let report = |name: &str, stats: Stats| {
        let size = fs::metadata(output.join(name)).map(|m| m.len()).unwrap_or(0);
        println!(
            "{name:<14} {:>8} features → {:>7} lines, {:>9} → {:>8} vertices, {:>8} segments, {:>6} parts dropped, {:>6.2} MB",
            stats.features_in,
            stats.lines_out,
            stats.vertices_in,
            stats.vertices_out,
            stats.segments_out,
            stats.parts_dropped,
            size as f64 / 1e6
        );
    };

    report(
        "states.shp",
        write_boundaries(&find_shp(&input, "cb_", "_us_state_500k")?, &output.join("states.shp"), BOUNDARY_TOLERANCE_DEG)?,
    );
    report(
        "counties.shp",
        write_boundaries(&find_shp(&input, "cb_", "_us_county_500k")?, &output.join("counties.shp"), BOUNDARY_TOLERANCE_DEG)?,
    );
    report(
        "rivers.shp",
        write_lines(&input.join("maj_riv/maj_riv.shp"), &output.join("rivers.shp"), RIVER_TOLERANCE_DEG)?,
    );
    report(
        "highways.shp",
        write_lines(&input.join("hways/hways.shp"), &output.join("highways.shp"), HIGHWAY_TOLERANCE_DEG)?,
    );
    let cities = write_cities(&input.join("cities/cities"), &output.join("cities"))?;
    report("cities.shp", cities);
    report("cities.dbf", cities);
    Ok(())
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Stats {
    features_in: usize,
    vertices_in: usize,
    lines_out: usize,
    vertices_out: usize,
    /// Line segments written (vertices − 1 per part).
    segments_out: usize,
    /// Parts removed by [`keep_part`].
    parts_dropped: usize,
}

/// Whether a simplified part is worth drawing: at least 2 distinct vertices,
/// and either a closed ring with a perimeter of at least 4 × `tolerance` or
/// an open part at least `tolerance` long (same units as the coordinates).
fn keep_part(part: &[Coord], tolerance: f64) -> bool {
    let mut distinct = part.to_vec();
    distinct.dedup();
    if distinct.len() < 2 {
        return false;
    }
    let length: f64 = part.windows(2).map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y)).sum();
    let closed = part.len() > 2 && part.first() == part.last();
    length >= if closed { 4.0 * tolerance } else { tolerance }
}

/// Segments in `parts` (vertices − 1 each).
fn segment_count(parts: &[Vec<Coord>]) -> usize {
    parts.iter().map(|p| p.len().saturating_sub(1)).sum()
}

/// Finds `<dir>/<prefix>*<suffix>/<same>.shp`, e.g. the Census year-stamped `cb_2025_us_state_500k`.
fn find_shp(dir: &Path, prefix: &str, suffix: &str) -> Result<PathBuf> {
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.starts_with(prefix) && name.ends_with(suffix) {
            return Ok(dir.join(&name).join(format!("{name}.shp")));
        }
    }
    bail!("no {prefix}*{suffix} directory in {}", dir.display())
}

fn read_shapes(path: &Path) -> Result<ShapeReader<BufReader<fs::File>>> {
    let file = fs::File::open(path).with_context(|| format!("opening {}", path.display()))?;
    Ok(ShapeReader::new(BufReader::new(file))?)
}

fn simplify(points: &[Coord], tolerance: f64) -> Vec<Coord> {
    LineString::new(points.to_vec()).simplify(tolerance).0
}

fn write_polylines(path: &Path, lines: &[Vec<Coord>]) -> Result<()> {
    let mut writer = ShapeWriter::from_path(path)?;
    for line in lines {
        writer.write_shape(&Polyline::new(line.iter().map(|c| Point::new(c.x, c.y)).collect()))?;
    }
    writer.finalize()?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Polygon boundaries → shared arcs
// ---------------------------------------------------------------------------

/// Undirected planar graph of polygon edges, deduplicated by exact vertex.
#[derive(Default)]
struct Topology {
    coords: Vec<Coord>,
    ids: HashMap<u64, u32>,
    adjacency: Vec<Vec<u32>>,
}

impl Topology {
    /// 1e-7° quantisation (~1 cm) merges vertices that differ only by float noise.
    fn key(Coord { x, y }: Coord) -> u64 {
        let q = |v: f64| (v * 1e7).round() as i32 as u32;
        (u64::from(q(x)) << 32) | u64::from(q(y))
    }

    fn vertex(&mut self, p: Coord) -> u32 {
        let next = self.coords.len() as u32;
        let id = *self.ids.entry(Self::key(p)).or_insert(next);
        if id == next {
            self.coords.push(p);
            self.adjacency.push(Vec::new());
        }
        id
    }

    fn add_ring(&mut self, ring: &[Coord]) {
        let mut previous: Option<u32> = None;
        for &p in ring {
            let id = self.vertex(p);
            if let Some(prev) = previous.filter(|&prev| prev != id)
                && !self.adjacency[prev as usize].contains(&id)
            {
                self.adjacency[prev as usize].push(id);
                self.adjacency[id as usize].push(prev);
            }
            previous = Some(id);
        }
    }

    /// Splits the edge graph into arcs between junctions (degree ≠ 2), plus
    /// closed loops for components with no junction (islands, lone rings).
    /// Every edge appears in exactly one arc.
    fn arcs(&self) -> Vec<Vec<Coord>> {
        let edge = |a: u32, b: u32| (u64::from(a.min(b)) << 32) | u64::from(a.max(b));
        let mut visited: HashSet<u64> = HashSet::new();
        let mut arcs = Vec::new();

        let walk = |start: u32, first: u32, visited: &mut HashSet<u64>| {
            let mut arc = vec![self.coords[start as usize]];
            let (mut prev, mut cur) = (start, first);
            visited.insert(edge(prev, cur));
            loop {
                arc.push(self.coords[cur as usize]);
                let neighbours = &self.adjacency[cur as usize];
                if neighbours.len() != 2 || cur == start {
                    break;
                }
                let next = if neighbours[0] == prev { neighbours[1] } else { neighbours[0] };
                if !visited.insert(edge(cur, next)) {
                    break;
                }
                (prev, cur) = (cur, next);
            }
            arc
        };

        for v in 0..self.coords.len() as u32 {
            if self.adjacency[v as usize].len() == 2 {
                continue;
            }
            for &n in &self.adjacency[v as usize] {
                if !visited.contains(&edge(v, n)) {
                    arcs.push(walk(v, n, &mut visited));
                }
            }
        }
        for v in 0..self.coords.len() as u32 {
            if let Some(&n) = self.adjacency[v as usize].iter().find(|&&n| !visited.contains(&edge(v, n))) {
                arcs.push(walk(v, n, &mut visited));
            }
        }
        arcs
    }
}

fn polygon_rings(shape: &Shape) -> Vec<Vec<Coord>> {
    fn rings<P: HasXY>(rings: &[shapefile::PolygonRing<P>]) -> Vec<Vec<Coord>> {
        rings.iter().map(|r| r.points().iter().map(|p| Coord { x: p.x(), y: p.y() }).collect()).collect()
    }
    match shape {
        Shape::Polygon(p) => rings(p.rings()),
        Shape::PolygonM(p) => rings(p.rings()),
        Shape::PolygonZ(p) => rings(p.rings()),
        _ => Vec::new(),
    }
}

/// The shared-border arcs of `polygons`, simplified, with undrawable arcs
/// dropped; returns the arcs and how many were dropped.
fn boundary_arcs(polygons: &[Vec<Vec<Coord>>], tolerance: f64) -> (Vec<Vec<Coord>>, usize) {
    let mut topology = Topology::default();
    for rings in polygons {
        for ring in rings {
            topology.add_ring(ring);
        }
    }
    let simplified: Vec<_> = topology.arcs().into_iter().map(|arc| simplify(&arc, tolerance)).collect();
    let total = simplified.len();
    let kept: Vec<_> = simplified.into_iter().filter(|arc| keep_part(arc, tolerance)).collect();
    let dropped = total - kept.len();
    (kept, dropped)
}

fn write_boundaries(input: &Path, output: &Path, tolerance: f64) -> Result<Stats> {
    let mut reader = read_shapes(input)?;
    let mut polygons = Vec::new();
    let mut stats = Stats::default();
    for shape in reader.iter_shapes() {
        let rings = polygon_rings(&shape?);
        stats.features_in += 1;
        stats.vertices_in += rings.iter().map(Vec::len).sum::<usize>();
        polygons.push(rings);
    }
    let (arcs, dropped) = boundary_arcs(&polygons, tolerance);
    stats.lines_out = arcs.len();
    stats.vertices_out = arcs.iter().map(Vec::len).sum();
    stats.segments_out = segment_count(&arcs);
    stats.parts_dropped = dropped;
    write_polylines(output, &arcs)?;
    Ok(stats)
}

// ---------------------------------------------------------------------------
// Line layers
// ---------------------------------------------------------------------------

fn polyline_parts(shape: &Shape) -> Vec<Vec<Coord>> {
    fn parts<P: HasXY>(parts: &[Vec<P>]) -> Vec<Vec<Coord>> {
        parts.iter().map(|part| part.iter().map(|p| Coord { x: p.x(), y: p.y() }).collect()).collect()
    }
    match shape {
        Shape::Polyline(p) => parts(p.parts()),
        Shape::PolylineM(p) => parts(p.parts()),
        Shape::PolylineZ(p) => parts(p.parts()),
        _ => Vec::new(),
    }
}

fn write_lines(input: &Path, output: &Path, tolerance: f64) -> Result<Stats> {
    let mut reader = read_shapes(input)?;
    let mut stats = Stats::default();
    let mut writer = ShapeWriter::from_path(output)?;
    for shape in reader.iter_shapes() {
        let parts = polyline_parts(&shape?);
        stats.features_in += 1;
        stats.vertices_in += parts.iter().map(Vec::len).sum::<usize>();
        let simplified: Vec<Vec<Coord>> = parts.iter().map(|part| simplify(part, tolerance)).collect();
        let total = simplified.len();
        let kept: Vec<_> = simplified.into_iter().filter(|part| keep_part(part, tolerance)).collect();
        stats.parts_dropped += total - kept.len();
        if kept.is_empty() {
            continue;
        }
        stats.lines_out += 1;
        stats.vertices_out += kept.iter().map(Vec::len).sum::<usize>();
        stats.segments_out += segment_count(&kept);
        let simplified: Vec<Vec<Point>> =
            kept.into_iter().map(|part| part.into_iter().map(|c| Point::new(c.x, c.y)).collect()).collect();
        writer.write_shape(&Polyline::with_parts(simplified))?;
    }
    writer.finalize()?;
    Ok(stats)
}

// ---------------------------------------------------------------------------
// Cities
// ---------------------------------------------------------------------------

/// Keeps the point, a cleaned `NAME`, and `POP` (from NOAA's `POP_2010`).
fn write_cities(input_base: &Path, output_base: &Path) -> Result<Stats> {
    let shp = read_shapes(&input_base.with_extension("shp"))?;
    let dbf = dbase::Reader::from_path(input_base.with_extension("dbf"))?;
    let mut reader = shapefile::Reader::new(shp, dbf);

    let table = TableWriterBuilder::new()
        .add_character_field(FieldName::try_from("NAME").expect("valid field name"), 48)
        .add_numeric_field(FieldName::try_from("POP").expect("valid field name"), 10, 0);
    let mut writer = Writer::from_path(output_base.with_extension("shp"), table)?;

    let mut stats = Stats::default();
    for item in reader.iter_shapes_and_records() {
        let (shape, record) = item?;
        stats.features_in += 1;
        let Shape::Point(point) = shape else { continue };
        let Some(FieldValue::Character(Some(raw_name))) = record.get("NAME") else { continue };
        let name = clean_city_name(raw_name);
        if name.is_empty() {
            continue;
        }
        let population = match record.get("POP_2010") {
            Some(FieldValue::Numeric(Some(p))) => p.max(0.0).round(),
            _ => 0.0,
        };
        let mut out = Record::default();
        out.insert("NAME".into(), FieldValue::Character(Some(name)));
        out.insert("POP".into(), FieldValue::Numeric(Some(population)));
        writer.write_shape_and_record(&point, &out)?;
        stats.vertices_in += 1;
        stats.lines_out += 1;
        stats.vertices_out += 1;
    }
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x0: f64, y0: f64, size: f64) -> Vec<Coord> {
        coords(&[(x0, y0), (x0 + size, y0), (x0 + size, y0 + size), (x0, y0 + size), (x0, y0)])
    }

    fn coords(points: &[(f64, f64)]) -> Vec<Coord> {
        points.iter().copied().map(Coord::from).collect()
    }

    fn edges(arcs: &[Vec<Coord>]) -> Vec<((i64, i64), (i64, i64))> {
        let q = |Coord { x, y }: Coord| ((x * 1e6).round() as i64, (y * 1e6).round() as i64);
        let mut all: Vec<_> = arcs
            .iter()
            .flat_map(|a| a.windows(2).map(|w| (q(w[0]), q(w[1]))))
            .map(|(a, b)| if a < b { (a, b) } else { (b, a) })
            .collect();
        all.sort();
        all
    }

    #[test]
    fn shared_border_is_emitted_once() {
        // Two unit squares sharing the edge x = 1: 7 unique edges, not 8.
        let polygons = vec![vec![square(0.0, 0.0, 1.0)], vec![square(1.0, 0.0, 1.0)]];
        let (arcs, _) = boundary_arcs(&polygons, 0.0);
        let e = edges(&arcs);
        assert_eq!(e.len(), 7);
        let mut dedup = e.clone();
        dedup.dedup();
        assert_eq!(dedup, e, "no edge appears twice");
        // Junctions at (1,0) and (1,1) split the graph into 3 arcs.
        assert_eq!(arcs.len(), 3);
    }

    #[test]
    fn isolated_ring_becomes_one_closed_arc() {
        let (arcs, _) = boundary_arcs(&[vec![square(5.0, 5.0, 2.0)]], 0.0);
        assert_eq!(arcs.len(), 1);
        assert_eq!(arcs[0].first(), arcs[0].last(), "closed");
        assert_eq!(edges(&arcs).len(), 4);
    }

    #[test]
    fn shared_border_is_simplified_identically_for_both_neighbours() {
        // A wiggly shared border between two polygons; after simplification
        // both sides must still meet exactly (it is one arc).
        let wiggle: Vec<Coord> = (0..=100)
            .map(|i| Coord { x: 1.0 + 0.0001 * ((i % 2) as f64), y: i as f64 / 100.0 })
            .collect();
        let mut left = coords(&[(0.0, 0.0)]);
        left.extend(wiggle.iter().copied());
        left.extend(coords(&[(0.0, 1.0), (0.0, 0.0)]));
        let mut right = coords(&[(2.0, 0.0), (2.0, 1.0)]);
        right.extend(wiggle.iter().rev().copied());
        right.push(Coord { x: 2.0, y: 0.0 });

        let (arcs, _) = boundary_arcs(&[vec![left], vec![right]], 0.001);
        let border: Vec<_> = arcs.iter().filter(|a| a.iter().all(|p| (p.x - 1.0).abs() < 0.01)).collect();
        assert_eq!(border.len(), 1, "one shared border arc");
        assert_eq!(border[0].len(), 2, "wiggle simplified away to a single segment");
    }

    #[test]
    fn float_noise_does_not_split_shared_vertices() {
        let a = square(0.0, 0.0, 1.0);
        let b: Vec<_> = square(1.0, 0.0, 1.0).into_iter().map(|c| Coord { x: c.x + 1e-12, y: c.y - 1e-12 }).collect();
        assert_eq!(edges(&boundary_arcs(&[vec![a], vec![b]], 0.0).0).len(), 7);
    }

    #[test]
    fn undrawable_parts_are_dropped() {
        let t = 0.001;
        assert!(!keep_part(&coords(&[(0.0, 0.0)]), t), "one vertex");
        assert!(!keep_part(&coords(&[(0.0, 0.0), (0.0, 0.0)]), t), "one distinct vertex");
        assert!(!keep_part(&coords(&[(0.0, 0.0), (0.0005, 0.0)]), t), "shorter than the tolerance");
        assert!(keep_part(&coords(&[(0.0, 0.0), (0.002, 0.0)]), t));
        // Closed rings need a perimeter of 4 × tolerance.
        assert!(!keep_part(&square(0.0, 0.0, 0.0009), t), "3.6 × tolerance around");
        assert!(keep_part(&square(0.0, 0.0, 0.0011), t));
    }

    #[test]
    fn tiny_islands_are_dropped_from_boundaries() {
        let (arcs, dropped) =
            boundary_arcs(&[vec![square(0.0, 0.0, 1.0)], vec![square(5.0, 5.0, 0.0001)]], 0.001);
        assert_eq!((arcs.len(), dropped), (1, 1));
        assert_eq!(segment_count(&arcs), 4);
    }
}
