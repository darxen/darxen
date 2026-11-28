//! SAILS cuts: the header fields that identify them, and [`classify_cuts`].
//!
//! The samples were downloaded from tgftp on 2026-11-24 and decoded then:
//! KRTX (VCP 215) wrote both 0.5° cuts of volume 13 to `DS.p94r0`, elevation
//! number 1 at 23:19:36Z and the SAILS repeat at elevation 7 at 23:23:15Z.
//! KMAX `DS.p94rx` held its −0.2° tilt at elevation numbers 1 and 5 (VCP 212).

use darxen_core::{
    annotation::{AnnotationConfig, Corner, annotate},
    radar::{self, CutKey, CutKind, FrameSummary, RadarRaster, classify_cuts, parse_summary},
};

fn sample(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/samples/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn summary(name: &str) -> FrameSummary {
    parse_summary(&sample(name)).unwrap()
}

#[test]
fn krtx_summaries_carry_the_cut_fields() {
    let base = summary("sails-krtx-base.sn");
    let supp = summary("sails-krtx-supp.sn");
    for s in [&base, &supp] {
        assert_eq!((s.vcp, s.volume_scan_number, s.elevation_deg), (215, 13, Some(0.5)));
    }
    assert_eq!((base.elevation_number, supp.elevation_number), (1, 7));
    // Each cut's own start time, 3 min 39 s apart.
    assert_eq!(supp.volume_scan_epoch - base.volume_scan_epoch, 219);
}

#[test]
fn kmax_sub_half_degree_tilt() {
    let s = summary("sub-half-kmax-nxq.sn");
    assert_eq!((s.vcp, s.volume_scan_number), (212, 71));
    assert_eq!(s.elevation_deg, Some(-0.2));
    assert!([1, 5].contains(&s.elevation_number), "{}", s.elevation_number);
    let raster = RadarRaster::from_product(&radar::parse(&sample("sub-half-kmax-nxq.sn")).unwrap()).unwrap();
    assert_eq!(raster.metadata.elevation_deg, Some(-0.2));
    assert_eq!(raster.metadata.elevation_number, s.elevation_number);
    let product = &annotate(&raster.metadata, &AnnotationConfig::default(), None, None)
        .into_iter()
        .find(|b| b.corner == Corner::BottomLeft)
        .unwrap()
        .lines[0];
    assert!(product.starts_with("BR \u{2212}0.2° · max "), "{product}");
}

/// A 0.5° cut in VCP 215.
fn cut(minute: i64, volume: u16, elevation_number: u16) -> CutKey {
    CutKey {
        scan_epoch: 1_795_000_000 + minute * 60,
        vcp: 215,
        volume_scan_number: volume,
        elevation_number,
        elevation_deg: Some(0.5),
    }
}

const SAILS: CutKind = CutKind::Supplemental { index: 1 };

#[test]
fn krtx_alternation() {
    let frames = [cut(0, 13, 1), cut(4, 13, 7), cut(7, 14, 1), cut(11, 14, 7), cut(14, 15, 1)];
    use CutKind::Base;
    assert_eq!(classify_cuts(&frames), [Base, SAILS, Base, SAILS, Base]);
    // Order doesn't matter.
    let reversed: Vec<_> = frames.iter().rev().copied().collect();
    assert_eq!(classify_cuts(&reversed), [Base, SAILS, Base, SAILS, Base]);
}

#[test]
fn the_fixtures_classify() {
    let keys: Vec<CutKey> = ["sails-krtx-base.sn", "sails-krtx-supp.sn"]
        .iter()
        .map(|n| CutKey::from(&summary(n)))
        .collect();
    assert_eq!(classify_cuts(&keys), [CutKind::Base, SAILS]);
}

#[test]
fn meso_sails_numbers_three_repeats() {
    let frames = [cut(0, 20, 1), cut(2, 20, 4), cut(4, 20, 7), cut(6, 20, 10), cut(8, 21, 1), cut(10, 21, 4)];
    assert_eq!(
        classify_cuts(&frames),
        [
            CutKind::Base,
            SAILS,
            CutKind::Supplemental { index: 2 },
            CutKind::Supplemental { index: 3 },
            CutKind::Base,
            SAILS,
        ]
    );
}

#[test]
fn a_repeat_whose_base_scrolled_out_is_still_supplemental() {
    // Volume 13's base is gone; volume 14's base sets the lowest number.
    let frames = [cut(4, 13, 7), cut(7, 14, 1), cut(11, 14, 7)];
    assert_eq!(classify_cuts(&frames), [SAILS, CutKind::Base, SAILS]);
}

#[test]
fn volume_numbers_roll_over() {
    let frames = [cut(0, 79, 1), cut(2, 79, 4), cut(4, 79, 7), cut(7, 80, 1), cut(9, 80, 4), cut(14, 1, 1), cut(16, 1, 4)];
    let index2 = CutKind::Supplemental { index: 2 };
    use CutKind::Base;
    assert_eq!(classify_cuts(&frames), [Base, SAILS, index2, Base, SAILS, Base, SAILS]);

    // Volume 13 again 80 volumes later: a separate volume.
    let later = |f: CutKey| CutKey { scan_epoch: f.scan_epoch + 6 * 3600, ..f };
    let frames = [cut(0, 13, 1), cut(4, 13, 7), later(cut(0, 13, 1)), later(cut(4, 13, 7))];
    assert_eq!(classify_cuts(&frames), [Base, SAILS, Base, SAILS]);
}

#[test]
fn a_vcp_change_starts_new_groups() {
    // VCP 215 with SAILS at elevation 7, then VCP 35 with no SAILS.
    let clear_air = |minute, volume| CutKey { vcp: 35, ..cut(minute, volume, 1) };
    let frames = [cut(0, 13, 1), cut(4, 13, 7), clear_air(10, 14), clear_air(20, 15)];
    use CutKind::Base;
    assert_eq!(classify_cuts(&frames), [Base, SAILS, Base, Base]);
}

#[test]
fn kmax_half_degree_at_elevation_two_is_base() {
    let half = |minute, volume| CutKey { vcp: 212, ..cut(minute, volume, 2) };
    assert_eq!(classify_cuts(&[half(0, 71), half(5, 72)]), [CutKind::Base, CutKind::Base]);
}

#[test]
fn nothing_to_compare_is_unknown() {
    assert_eq!(classify_cuts(&[cut(4, 13, 7)]), [CutKind::Unknown]);
    assert!(classify_cuts(&[]).is_empty());
    let no_angle = CutKey { elevation_deg: None, ..cut(0, 13, 1) };
    assert_eq!(classify_cuts(&[no_angle, no_angle]), [CutKind::Unknown, CutKind::Unknown]);
}

#[test]
fn annotate_marks_supplemental_cuts_only() {
    let meta = RadarRaster::from_product(&radar::parse(&sample("sails-krtx-supp.sn")).unwrap())
        .unwrap()
        .metadata;
    let shown = AnnotationConfig { show_sails: true, ..Default::default() };
    let product = |config: &AnnotationConfig, cut| {
        annotate(&meta, config, None, cut)
            .into_iter()
            .find(|b| b.corner == Corner::BottomLeft)
            .unwrap()
            .lines[0]
            .clone()
    };
    let plain = product(&shown, None);
    assert!(plain.starts_with("BR 0.5° · max "), "{plain}");
    assert_eq!(product(&shown, Some(CutKind::Base)), plain);
    assert_eq!(product(&shown, Some(CutKind::Unknown)), plain);
    // At the end, so the rest of the line stays put.
    assert_eq!(product(&shown, Some(SAILS)), format!("{plain} · SAILS"));
    assert_eq!(product(&shown, Some(CutKind::Supplemental { index: 2 })), format!("{plain} · SAILS 2"));
}

#[test]
fn sails_labels_are_off_by_default() {
    let meta = RadarRaster::from_product(&radar::parse(&sample("sails-krtx-supp.sn")).unwrap())
        .unwrap()
        .metadata;
    let config = AnnotationConfig::default();
    assert!(!config.show_sails);
    let lines = |cut| annotate(&meta, &config, None, cut);
    assert_eq!(lines(Some(SAILS)), lines(None));
}
