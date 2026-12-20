//! A Level II volume's reflectivity resampled into a 3D grid centred on the
//! radar, for the 3D view: km throughout, x east, y north, z up from the
//! radar.
//!
//! * One sweep per elevation angle ([`pick_tilts`]): split cuts and SAILS
//!   repeat the low angles, and the cut with the most gates (the surveillance
//!   scan, reaching furthest) stands for its angle, the first on a tie: the
//!   scan the volume's Level III base products come from, not a SAILS
//!   rescan minutes later.
//! * Each column, at ground distance `s` from the radar, meets each tilt's
//!   beam at a height and slant range given by the 4/3-earth model
//!   ([`beam_at`]). A cell takes the reflectivity of the two beams that
//!   bracket its centre, interpolated by height; with only one of them
//!   echoing, that one, if the cell is in its half of the gap.
//! * The lowest beam reaches half a beam width below its centre, and the
//!   highest half a beam width above; outside them the cells are empty.
//!
//! Cells hold reflectivity codes as Level II's (`dBZ × 2 + 66`, so 0.5 dB
//! steps from −32 dBZ at 2), with 0 for empty.

use crate::{
    level2::{Level2Volume, ReflectivitySweep},
    overlay::EARTH_RADIUS_KM,
};

/// Horizontal cell size, km.
pub const CELL_KM: f32 = 1.0;
/// Vertical cell size, km.
pub const LEVEL_KM: f32 = 0.5;
/// How far the grid reaches from the radar, km (its half-width).
pub const RANGE_KM: f32 = 230.0;
/// How high it reaches, km.
pub const TOP_KM: f32 = 20.0;
/// Half the WSR-88D's beam width, degrees.
const HALF_BEAM_DEG: f32 = 0.475;
/// Tilts closer than this share an angle, degrees.
const SAME_TILT_DEG: f32 = 0.2;

/// The effective Earth radius of standard refraction, km.
fn effective_radius_km() -> f64 {
    EARTH_RADIUS_KM * 4.0 / 3.0
}

/// Where a beam at `elevation_deg` is above ground `ground_km` from the
/// radar: its height above the radar and its slant range, km.
pub fn beam_at(ground_km: f32, elevation_deg: f32) -> (f32, f32) {
    let re = effective_radius_km();
    let theta = f64::from(elevation_deg).to_radians();
    let phi = f64::from(ground_km) / re;
    // The radar, the beam's point and the Earth's centre: the angle at the
    // point is 90° − (θ + φ).
    let height = re * theta.cos() / (theta + phi).cos() - re;
    let slant = (re + height) * phi.sin() / theta.cos();
    (height as f32, slant as f32)
}

/// The Level II code of `dbz` (see the module note).
pub fn code_of(dbz: f32) -> u8 {
    (dbz * 2.0 + 66.0).round().clamp(2.0, 255.0) as u8
}

/// The reflectivity of a cell's code, or `None` for empty.
pub fn dbz_of(code: u8) -> Option<f32> {
    (code >= 2).then(|| (f32::from(code) - 66.0) / 2.0)
}

/// The sweeps the grid is built from, lowest first: one per angle (see the
/// module note).
pub fn pick_tilts(volume: &Level2Volume) -> Vec<&ReflectivitySweep> {
    let mut picked: Vec<&ReflectivitySweep> = Vec::new();
    for sweep in &volume.sweeps {
        match picked.iter_mut().find(|p| (p.elevation_deg - sweep.elevation_deg).abs() < SAME_TILT_DEG) {
            Some(p) if sweep.gates() > p.gates() => *p = sweep,
            Some(_) => {}
            None => picked.push(sweep),
        }
    }
    picked.sort_by(|a, b| a.elevation_deg.total_cmp(&b.elevation_deg));
    picked
}

/// A sweep, looked up by azimuth and range.
struct Tilt<'a> {
    sweep: &'a ReflectivitySweep,
    /// The radial nearest each half degree of azimuth.
    by_azimuth: Vec<u16>,
}

/// Azimuth lookup steps per degree.
const AZ_STEPS: usize = 2;

impl<'a> Tilt<'a> {
    fn new(sweep: &'a ReflectivitySweep) -> Self {
        let mut order: Vec<(f32, u16)> =
            sweep.radials.iter().enumerate().map(|(i, r)| (r.azimuth_deg.rem_euclid(360.0), i as u16)).collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        let by_azimuth = (0..360 * AZ_STEPS)
            .map(|step| {
                let az = (step as f32 + 0.5) / AZ_STEPS as f32;
                let i = order.partition_point(|&(a, _)| a < az);
                let after = order[i % order.len()];
                let before = order[(i + order.len() - 1) % order.len()];
                let gap = |a: f32| {
                    let d = (a - az).abs();
                    d.min(360.0 - d)
                };
                if gap(after.0) < gap(before.0) { after.1 } else { before.1 }
            })
            .collect();
        Tilt { sweep, by_azimuth }
    }

    /// The reflectivity at `azimuth_deg` and slant range `range_km`.
    fn dbz(&self, azimuth_deg: f32, range_km: f32) -> Option<f32> {
        let step = ((azimuth_deg * AZ_STEPS as f32) as usize).min(360 * AZ_STEPS - 1);
        let radial = &self.sweep.radials[usize::from(self.by_azimuth[step])];
        let gate = ((range_km - self.sweep.first_gate_km) / self.sweep.gate_km).round();
        if gate < 0.0 {
            return None;
        }
        self.sweep.dbz(*radial.codes.get(gate as usize)?)
    }
}

/// Columns of a [CrossSection] are this far apart, km.
pub const SECTION_STEP_KM: f32 = 0.5;

/// A vertical cut through a [VolumeGrid] ([VolumeGrid::cross_section]).
#[derive(Debug, Clone, PartialEq)]
pub struct CrossSection {
    /// From the first point to the second, km.
    pub length_km: f32,
    /// One every [SECTION_STEP_KM] from the first point, the first at it.
    pub columns: usize,
    /// One per grid level.
    pub levels: usize,
    /// Codes by row (row 0 the highest level), then column.
    pub codes: Vec<u8>,
}

/// The reflectivity grid of a volume (see the module note).
#[derive(Debug, Clone, PartialEq)]
pub struct VolumeGrid {
    /// Cells along each side: `2 × RANGE_KM / CELL_KM`.
    pub side: usize,
    /// Cells up: `TOP_KM / LEVEL_KM`.
    pub levels: usize,
    /// Codes by level (from the bottom), then row (from the north), then
    /// column (from the west): `side × side` per level.
    pub codes: Vec<u8>,
    /// The tilts used, degrees, lowest first.
    pub tilts_deg: Vec<f32>,
    /// One above the highest level holding any echo; 0 for none.
    pub echo_levels: usize,
    /// The highest reflectivity in the grid, dBZ.
    pub max_dbz: Option<f32>,
}

impl VolumeGrid {
    /// Resamples `volume` (see the module note).
    pub fn from_volume(volume: &Level2Volume) -> Self {
        let side = (2.0 * RANGE_KM / CELL_KM).round() as usize;
        let levels = (TOP_KM / LEVEL_KM).round() as usize;
        let tilts: Vec<Tilt> = pick_tilts(volume).into_iter().map(Tilt::new).collect();
        let mut codes = vec![0u8; side * side * levels];
        let mut echo_levels = 0;
        let mut max_code = 0u8;
        // Per column: each tilt's beam height and reflectivity there.
        let mut beams: Vec<(f32, f32, Option<f32>)> = Vec::with_capacity(tilts.len());
        for row in 0..side {
            let y = RANGE_KM - (row as f32 + 0.5) * CELL_KM;
            for col in 0..side {
                let x = (col as f32 + 0.5) * CELL_KM - RANGE_KM;
                let ground = x.hypot(y);
                if ground > RANGE_KM || tilts.is_empty() {
                    continue;
                }
                let azimuth = x.atan2(y).to_degrees().rem_euclid(360.0);
                beams.clear();
                for tilt in &tilts {
                    let (h, slant) = beam_at(ground, tilt.sweep.elevation_deg);
                    beams.push((h, slant, tilt.dbz(azimuth, slant)));
                }
                if beams.iter().all(|b| b.2.is_none()) {
                    continue;
                }
                let (lo_h, lo_r, _) = beams[0];
                let (hi_h, hi_r, _) = beams[beams.len() - 1];
                let half_beam = HALF_BEAM_DEG.to_radians().tan();
                let bottom = lo_h - lo_r * half_beam;
                let top = hi_h + hi_r * half_beam;
                for level in 0..levels {
                    let z = (level as f32 + 0.5) * LEVEL_KM;
                    if z < bottom || z > top {
                        continue;
                    }
                    let i = beams.partition_point(|b| b.0 <= z);
                    let dbz = match i {
                        0 => beams[0].2,
                        i if i == beams.len() => beams[i - 1].2,
                        i => {
                            let (h0, _, v0) = beams[i - 1];
                            let (h1, _, v1) = beams[i];
                            let f = (z - h0) / (h1 - h0).max(1e-6);
                            match (v0, v1) {
                                (Some(a), Some(b)) => Some(a + (b - a) * f),
                                (Some(a), None) if f < 0.5 => Some(a),
                                (None, Some(b)) if f >= 0.5 => Some(b),
                                _ => None,
                            }
                        }
                    };
                    if let Some(dbz) = dbz {
                        let code = code_of(dbz);
                        codes[(level * side + row) * side + col] = code;
                        echo_levels = echo_levels.max(level + 1);
                        max_code = max_code.max(code);
                    }
                }
            }
        }
        VolumeGrid {
            side,
            levels,
            codes,
            tilts_deg: tilts.iter().map(|t| t.sweep.elevation_deg).collect(),
            echo_levels,
            max_dbz: dbz_of(max_code),
        }
    }

    /// A vertical cut through the grid from `a` to `b` (km east and north),
    /// one column every [SECTION_STEP_KM] from `a` and one row per level.
    pub fn cross_section(&self, a: (f32, f32), b: (f32, f32)) -> CrossSection {
        let length_km = (b.0 - a.0).hypot(b.1 - a.1);
        let columns = (length_km / SECTION_STEP_KM).floor() as usize + 1;
        let mut codes = vec![0u8; columns * self.levels];
        for col in 0..columns {
            let f = if length_km > 0.0 { (col as f32 * SECTION_STEP_KM / length_km).min(1.0) } else { 0.0 };
            let (x, y) = (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
            for level in 0..self.levels {
                let up = (level as f32 + 0.5) * LEVEL_KM;
                let row = self.levels - 1 - level;
                codes[row * columns + col] = self.code_at(x, y, up).unwrap_or(0);
            }
        }
        CrossSection { length_km, columns, levels: self.levels, codes }
    }

    /// The code of the cell holding (`east_km`, `north_km`, `up_km`), or
    /// `None` outside the grid.
    pub fn code_at(&self, east_km: f32, north_km: f32, up_km: f32) -> Option<u8> {
        let col = ((east_km + RANGE_KM) / CELL_KM).floor();
        let row = ((RANGE_KM - north_km) / CELL_KM).floor();
        let level = (up_km / LEVEL_KM).floor();
        let inside = |v: f32, n: usize| v >= 0.0 && (v as usize) < n;
        (inside(col, self.side) && inside(row, self.side) && inside(level, self.levels))
            .then(|| self.codes[(level as usize * self.side + row as usize) * self.side + col as usize])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level2::Radial;

    #[test]
    fn beam_heights_follow_four_thirds_earth() {
        // At 0°, the beam rises only with the Earth's curve: s² / 2Re.
        let (h, r) = beam_at(100.0, 0.0);
        assert!((h - 100.0f32.powi(2) / (2.0 * 8495.0)).abs() < 0.01, "{h}");
        assert!((r - 100.0).abs() < 0.01, "{r}");
        // 0.5° at 100 km: about 1.46 km (0.87 from the angle, 0.59 from the curve).
        let (h, _) = beam_at(100.0, 0.5);
        assert!((h - 1.46).abs() < 0.02, "{h}");
        // Straight up-ish: 19.5° at 50 km is about 17.9 km.
        let (h, r) = beam_at(50.0, 19.5);
        assert!((h - 17.85).abs() < 0.1, "{h}");
        assert!((r - 53.0).abs() < 0.2, "{r}");
    }

    #[test]
    fn codes_round_trip() {
        assert_eq!(code_of(0.0), 66);
        assert_eq!(code_of(50.25), 167);
        assert_eq!(code_of(-50.0), 2);
        assert_eq!(dbz_of(0), None);
        assert_eq!(dbz_of(166), Some(50.0));
    }

    /// A volume of `tilts`, each 360 radials of `gates` 1 km gates, with
    /// `dbz(elevation, azimuth, range)`.
    fn synthetic(tilts: &[f32], dbz: impl Fn(f32, f32, f32) -> Option<f32>) -> Level2Volume {
        let sweeps = tilts
            .iter()
            .enumerate()
            .map(|(i, &el)| ReflectivitySweep {
                elevation_number: i as u8 + 1,
                elevation_deg: el,
                start_ms: 0,
                first_gate_km: 0.5,
                gate_km: 1.0,
                scale: 2.0,
                offset: 66.0,
                radials: (0..360)
                    .map(|a| Radial {
                        azimuth_deg: a as f32 + 0.5,
                        elevation_deg: el,
                        codes: (0..240).map(|g| dbz(el, a as f32 + 0.5, g as f32 + 0.5).map_or(0, code_of)).collect(),
                    })
                    .collect(),
            })
            .collect();
        Level2Volume { site: "KTST".into(), start_ms: 0, vcp: Some(212), lat: 0.0, lon: 0.0, height_m: 0.0, sweeps }
    }

    #[test]
    fn a_tilt_lands_at_its_beam_height() {
        // 30 dBZ on the 1.5° tilt only, between empty 0.5° and 3.5° tilts.
        let v = synthetic(&[0.5, 1.5, 3.5], |el, _, _| (el == 1.5).then_some(30.0));
        let g = VolumeGrid::from_volume(&v);
        let (h, _) = beam_at(100.0, 1.5);
        assert_eq!(g.code_at(0.2, 100.0, h).and_then(dbz_of), Some(30.0), "on the beam at {h} km");
        assert_eq!(g.code_at(0.2, 100.0, 0.5), Some(0), "below, nearer the empty 0.5° beam");
        assert_eq!(g.code_at(0.2, 100.0, beam_at(100.0, 3.5).0), Some(0), "at the empty 3.5° beam");
        assert_eq!(g.tilts_deg, vec![0.5, 1.5, 3.5]);
        assert_eq!(g.max_dbz, Some(30.0));
    }

    #[test]
    fn between_two_echoing_tilts_it_interpolates() {
        let v = synthetic(&[0.5, 2.5], |el, _, _| Some(if el == 0.5 { 20.0 } else { 40.0 }));
        let g = VolumeGrid::from_volume(&v);
        let (h0, _) = beam_at(60.0, 0.5);
        let (h1, _) = beam_at(60.0, 2.5);
        let mid = (h0 + h1) / 2.0;
        let level_centre = ((mid / LEVEL_KM).floor() + 0.5) * LEVEL_KM;
        let want = 20.0 + 20.0 * (level_centre - h0) / (h1 - h0);
        let got = g.code_at(0.0, 60.0, mid).and_then(dbz_of).unwrap();
        assert!((got - want).abs() <= 0.5, "{got} vs {want}");
        // Nothing above the top beam's upper edge.
        assert_eq!(g.code_at(0.0, 60.0, h1 + 60.0 * 0.0083 + LEVEL_KM), Some(0));
        assert!(g.echo_levels > 0);
    }

    #[test]
    fn columns_follow_azimuth() {
        // Echo only to the east (azimuth 80–100°).
        let v = synthetic(&[0.5, 1.5], |_, az, _| (80.0..100.0).contains(&az).then_some(45.0));
        let g = VolumeGrid::from_volume(&v);
        let (h, _) = beam_at(50.0, 0.5);
        assert_eq!(g.code_at(50.0, 0.5, h).and_then(dbz_of), Some(45.0), "east");
        assert_eq!(g.code_at(-50.0, 0.5, h), Some(0), "west");
        assert_eq!(g.code_at(0.5, 50.0, h), Some(0), "north");
    }

    /// An empty grid with a 45 dBZ column 4 km across at (50, 0), 8 km tall.
    fn column_grid() -> VolumeGrid {
        let (side, levels) = (460, 40);
        let mut codes = vec![0u8; side * side * levels];
        for level in 0..16 {
            for row in 228..232 {
                for col in 278..282 {
                    codes[(level * side + row) * side + col] = code_of(45.0);
                }
            }
        }
        VolumeGrid { side, levels, codes, tilts_deg: vec![0.5], echo_levels: 16, max_dbz: Some(45.0) }
    }

    #[test]
    fn a_cross_section_cuts_through_a_column() {
        let g = column_grid();
        let s = g.cross_section((0.0, 0.0), (100.0, 0.0));
        assert_eq!((s.length_km, s.columns, s.levels), (100.0, 201, 40));
        let at = |row: usize, col: usize| s.codes[row * s.columns + col];
        // The column spans x = 48–52 km: columns 96–103; 16 levels up from
        // the bottom row (39).
        for col in [96, 100, 103] {
            assert_eq!(at(39, col), code_of(45.0), "bottom, column {col}");
            assert_eq!(at(24, col), code_of(45.0), "8 km up, column {col}");
            assert_eq!(at(23, col), 0, "above the top, column {col}");
        }
        assert_eq!(at(39, 95), 0);
        assert_eq!(at(39, 104), 0);
        assert_eq!(at(39, 0), 0);
    }

    #[test]
    fn a_cross_section_any_way_round_and_past_the_grid() {
        let g = column_grid();
        // Back from (50, 30) to (50, -30), north to south through the column.
        let s = g.cross_section((50.0, 30.0), (50.0, -30.0));
        assert_eq!(s.columns, 121);
        assert_eq!(s.codes[39 * s.columns + 60], code_of(45.0), "the middle, at y = 0");
        assert_eq!(s.codes[39 * s.columns], 0);
        // Out past the grid's edge: empty, not a panic.
        let s = g.cross_section((200.0, 0.0), (300.0, 0.0));
        assert!(s.codes.iter().all(|&c| c == 0));
        // A point: one column.
        assert_eq!(g.cross_section((50.0, 0.5), (50.0, 0.5)).columns, 1);
    }

    #[test]
    fn one_sweep_per_angle_the_longest_then_first() {
        let mut v = synthetic(&[0.5, 0.5, 0.9, 0.48], |_, _, _| Some(10.0));
        for r in &mut v.sweeps[1].radials {
            r.codes.truncate(100); // the Doppler cut: shorter
        }
        let picked = pick_tilts(&v);
        assert_eq!(picked.len(), 2);
        assert_eq!(picked[0].elevation_number, 1, "the first, not the SAILS repeat as long");
        assert_eq!(picked[1].elevation_number, 3);
    }
}
