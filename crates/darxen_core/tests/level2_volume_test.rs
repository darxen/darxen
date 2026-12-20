//! Level II decoding and the 3D grid, against Hurricane Ian at Tampa:
//! KTBW's volume of 2022-09-28 19:01:42Z (VCP 112, the eyewall offshore to
//! the south-west), with the same volume's Level III super-resolution
//! reflectivity (N0B–N3B: 0.5°, 1.3°, 2.4° and 3.1°), echo tops and VIL.

use darxen_core::{
    level2::{self, Level2Volume, ReflectivitySweep},
    radar::{self, RadarRaster},
    volume::{self, LEVEL_KM, VolumeGrid, code_of, dbz_of},
};

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/samples/ian-ktbw-2022-09-28");

fn volume() -> Level2Volume {
    level2::decode(&std::fs::read(format!("{DIR}/KTBW20220928_190142_V06")).unwrap()).unwrap()
}

fn level3(product: &str) -> RadarRaster {
    let bytes = std::fs::read(format!("{DIR}/TBW_{product}_2022_09_28_19_01_42")).unwrap();
    RadarRaster::from_product(&radar::parse(&bytes).unwrap()).unwrap()
}

/// Points 4 km apart within `max_km` of the radar, off the grid lines.
fn points(max_km: f32) -> impl Iterator<Item = (f32, f32)> {
    (-50..50)
        .flat_map(|yi| (-50..50).map(move |xi| (xi as f32 * 4.0 + 1.3, yi as f32 * 4.0 + 0.7)))
        .filter(move |(x, y)| x.hypot(*y) <= max_km)
}

/// `sweep`'s reflectivity at (`x`, `y`) km, from the nearest radial and gate.
fn sample(sweep: &ReflectivitySweep, x: f32, y: f32) -> Option<f32> {
    let az = x.atan2(y).to_degrees().rem_euclid(360.0);
    let gap = |a: f32| {
        let d = (a - az).abs();
        d.min(360.0 - d)
    };
    let radial = sweep.radials.iter().min_by(|a, b| gap(a.azimuth_deg).total_cmp(&gap(b.azimuth_deg)))?;
    let gate = ((x.hypot(y) - sweep.first_gate_km) / sweep.gate_km).round();
    sweep.dbz(*radial.codes.get(gate as usize)?)
}

/// Of the points where both have echo, how many differ by at most `tolerance`.
fn agreement(pairs: impl Iterator<Item = (Option<f32>, Option<f32>)>, tolerance: f32) -> (usize, usize) {
    pairs.fold((0, 0), |(both, close), pair| match pair {
        (Some(a), Some(b)) => (both + 1, close + usize::from((a - b).abs() <= tolerance)),
        _ => (both, close),
    })
}

#[test]
fn the_volume_decodes_with_every_cut() {
    let v = volume();
    assert_eq!(v.site, "KTBW");
    assert_eq!(v.start_ms, 1_664_391_702_087, "19:01:42.087Z");
    assert_eq!(v.vcp, Some(112));
    assert!((v.lat - 27.7055).abs() < 1e-3 && (v.lon + 82.4018).abs() < 1e-3, "{} {}", v.lat, v.lon);

    // VCP 112: split cuts at 0.5°, 0.9° and 1.3° (a surveillance scan and
    // two Doppler scans each), a SAILS repeat of 0.5°, then 1.8° to 19.5°.
    let numbers: Vec<u8> = v.sweeps.iter().map(|s| s.elevation_number).collect();
    assert_eq!(numbers, (1..=23).collect::<Vec<_>>());
    let first = &v.sweeps[0];
    assert_eq!((first.radials.len(), first.gates()), (720, 1832), "0.5° radials to 460 km");
    assert_eq!((first.first_gate_km, first.gate_km), (2.125, 0.25));
    assert!((first.elevation_deg - 0.53).abs() < 0.01, "{}", first.elevation_deg);
    let top = &v.sweeps[22];
    assert_eq!((top.radials.len(), top.gates()), (360, 244));
    assert!((top.elevation_deg - 19.47).abs() < 0.01, "{}", top.elevation_deg);

    // A known gate: the 101st radial (357.2°) at 102.1 km.
    let r = &first.radials[100];
    assert!((r.azimuth_deg - 357.25).abs() < 0.01, "{}", r.azimuth_deg);
    assert_eq!(first.dbz(r.codes[400]), Some(28.5));
    // The strongest echo of the 0.5° scan: 56 dBZ, 143 km out at 68.8°.
    let (best, az, gate) = first
        .radials
        .iter()
        .flat_map(|r| r.codes.iter().enumerate().map(move |(g, &c)| (c, r.azimuth_deg, g)))
        .max_by_key(|&(c, ..)| c)
        .unwrap();
    assert_eq!(first.dbz(best), Some(56.0));
    assert!((az - 68.77).abs() < 0.01 && gate == 563, "{az} {gate}");
}

#[test]
fn a_cut_short_volume_keeps_its_whole_records() {
    let bytes = std::fs::read(format!("{DIR}/KTBW20220928_190142_V06")).unwrap();
    // Where each record ends: after the 24-byte header, a length and a stream each.
    let mut ends = Vec::new();
    let mut pos = 24;
    while pos + 4 <= bytes.len() {
        pos += 4 + i32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap()).unsigned_abs() as usize;
        ends.push(pos);
    }
    assert_eq!(ends.len(), 106);
    // Halfway into the 11th record: the metadata, then 9 records of 120
    // radials, all of 0.5° (6 records) and half the first Doppler scan.
    let v = level2::decode(&bytes[..(ends[9] + ends[10]) / 2]).unwrap();
    let radials: Vec<usize> = v.sweeps.iter().map(|s| s.radials.len()).collect();
    assert_eq!(radials, [720, 360]);
}

#[test]
fn each_cut_lines_up_with_level_3_of_the_same_scan() {
    let v = volume();
    let cut = |n: u8| v.sweeps.iter().find(|s| s.elevation_number == n).unwrap();
    for (product, number) in [("N0B", 1), ("N1B", 7), ("N2B", 14), ("N3B", 15)] {
        let l3 = level3(product);
        let sweep = cut(number);
        let (both, close) = agreement(
            points(200.0).map(|(x, y)| (sample(sweep, x, y), l3.level_at_km(x, y).and_then(|l| l3.value_of(l)))),
            1.0,
        );
        assert!(both > 3000, "{product}: {both} points with echo in both");
        assert!(close * 100 >= both * 92, "{product} vs cut {number}: {close} of {both} within 1 dB");
    }
}

#[test]
fn the_grid_takes_one_cut_per_angle() {
    let g = VolumeGrid::from_volume(&volume());
    let want = [0.53, 0.92, 1.36, 1.85, 2.46, 3.16, 4.04, 5.14, 6.46, 8.01, 10.03, 12.48, 15.56, 19.47];
    assert_eq!(g.tilts_deg.len(), want.len());
    for (got, want) in g.tilts_deg.iter().zip(want) {
        assert!((got - want).abs() < 0.01, "{got} vs {want}");
    }
    assert_eq!((g.side, g.levels), (460, 40));
    assert_eq!(g.max_dbz, Some(58.5));
    assert!(g.echo_levels >= 30, "Ian's tops reach 15 km: {}", g.echo_levels);
}

#[test]
fn the_grid_on_the_lowest_beam_lines_up_with_n0b() {
    let g = VolumeGrid::from_volume(&volume());
    let n0b = level3("N0B");
    let (both, close) = agreement(
        points(200.0).map(|(x, y)| {
            let up = volume::beam_at(x.hypot(y), g.tilts_deg[0]).0;
            (g.code_at(x, y, up).and_then(volume::dbz_of), n0b.level_at_km(x, y).and_then(|l| n0b.value_of(l)))
        }),
        3.0,
    );
    assert!(both > 4000, "{both}");
    // The grid's 1 km cells average N0B's 0.25 km gates.
    assert!(close * 100 >= both * 70, "{close} of {both} within 3 dB");
}

#[test]
fn the_grids_echo_tops_line_up_with_eet() {
    let g = VolumeGrid::from_volume(&volume());
    let eet = level3("EET");
    // EET is the top of 18 dBZ; the grid's is its highest such cell's top.
    let (mut n, mut sum, mut within) = (0, 0.0, 0);
    for (x, y) in points(200.0) {
        let Some(et) = eet.level_at_km(x, y).and_then(|l| eet.value_of(l)) else { continue };
        let top = (0..g.levels).rev().find(|&k| {
            let up = (k as f32 + 0.5) * volume::LEVEL_KM;
            g.code_at(x, y, up).and_then(volume::dbz_of).is_some_and(|d| d >= 18.0)
        });
        let Some(k) = top else { continue };
        let kft = (k as f32 + 1.0) * volume::LEVEL_KM / 0.3048;
        n += 1;
        sum += kft - et;
        within += usize::from((kft - et).abs() <= 6.0);
    }
    assert!(n > 3000, "{n}");
    assert!((sum / n as f32).abs() < 3.0, "mean difference {} kft", sum / n as f32);
    assert!(within * 100 >= n * 85, "{within} of {n} within 6 kft");
}

/// A supercell fixture's grid.
fn supercell(path: &str) -> VolumeGrid {
    let bytes = std::fs::read(format!("{}/tests/samples/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    VolumeGrid::from_volume(&level2::decode(&bytes).unwrap())
}

/// The strongest cell within `radius` km of (`x`, `y`): its dBZ and height
/// (km), and the top of `dbz` there (km, the top of the highest level).
fn core_near(g: &VolumeGrid, (x, y): (f32, f32), radius: f32, dbz: f32) -> (f32, f32, f32) {
    let n = g.side;
    let threshold = code_of(dbz);
    let (mut best, mut best_up, mut top) = (0u8, 0.0, 0.0f32);
    for level in 0..g.levels {
        for row in 0..n {
            for col in 0..n {
                let (cx, cy) = (col as f32 + 0.5 - n as f32 / 2.0, n as f32 / 2.0 - row as f32 - 0.5);
                if (cx - x).hypot(cy - y) > radius {
                    continue;
                }
                let code = g.codes[(level * n + row) * n + col];
                if code > best {
                    (best, best_up) = (code, (level as f32 + 0.5) * LEVEL_KM);
                }
                if code >= threshold {
                    top = top.max((level as f32 + 1.0) * LEVEL_KM);
                }
            }
        }
    }
    (dbz_of(best).unwrap_or(f32::NAN), best_up, top)
}

#[test]
fn greenfield_a_hail_core_aloft() {
    // KDMX 2024-05-21 20:37:57Z (VCP 212): the Greenfield supercell, about
    // 97 km south-west of the radar, minutes before its tornado.
    let g = supercell("greenfield-kdmx-2024-05-21/KDMX20240521_203757_V06");
    assert_eq!(g.tilts_deg.len(), 14);
    let (max, up, top60) = core_near(&g, (-55.0, -80.0), 20.0, 60.0);
    assert!(max >= 65.0, "the core: {max} dBZ");
    assert!(up >= 4.0, "the strongest echo aloft: {up} km");
    assert!(top60 >= 8.0, "60 dBZ reaching {top60} km");
    assert!(g.max_dbz.unwrap() >= 65.0);
}
