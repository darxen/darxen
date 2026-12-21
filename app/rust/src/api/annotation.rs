//! FFI surface for the radar overlay text and legend.
//!
//! The content comes from `darxen_core::annotation`, the same code that
//! labels `darxen-render` PNGs; Flutter only lays it out and draws it. These
//! are small mirror types of the core ones, without bytes.

use darxen_core::{
    annotation as shared,
    radar::{CutKind, LayerKft, MaxValue, PrecipPeriod, RadarMetadata, ValueScale, pdb::OperationalMode},
};

/// What a frame is within its loop (`darxen_core::radar::CutKind`):
/// a SAILS repeat of the lowest tilt carries its number in `sails_index`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameCut {
    /// The tilt's first (or only) cut in its volume.
    Base,
    /// A SAILS / MESO-SAILS repeat.
    Supplemental,
    /// Nothing to compare against (a single frame, a file).
    Unknown,
}

/// `(cut, sails_index)` for the bridge: the index is 1–3 for a
/// supplemental cut, 0 otherwise.
#[flutter_rust_bridge::frb(ignore)]
pub(crate) fn frame_cut(kind: CutKind) -> (FrameCut, u8) {
    match kind {
        CutKind::Base => (FrameCut::Base, 0),
        CutKind::Supplemental { index } => (FrameCut::Supplemental, index),
        CutKind::Unknown => (FrameCut::Unknown, 0),
    }
}

#[flutter_rust_bridge::frb(ignore)]
fn cut_kind(cut: FrameCut, sails_index: u8) -> CutKind {
    match cut {
        FrameCut::Base => CutKind::Base,
        FrameCut::Supplemental => CutKind::Supplemental { index: sails_index.max(1) },
        FrameCut::Unknown => CutKind::Unknown,
    }
}

/// A frame's [`RadarMetadata`], flattened for the bridge.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameInfo {
    /// Four-letter radar id, e.g. `KTBW`, derived from the AWIPS id (see
    /// `annotate_frame`'s `site_icao` for live sources).
    pub site_icao: String,
    /// Level III product code (e.g. 94 = digital reflectivity).
    pub product_code: i16,
    /// Volume coverage pattern.
    pub vcp: i16,
    /// PDB HW17: 0 maintenance, 1 clear air, 2 precipitation.
    pub operational_mode: i16,
    pub elevation_deg: Option<f32>,
    /// Volume scan start, Unix seconds (UTC).
    pub volume_scan_epoch: i64,
    /// Product generation time, Unix seconds (UTC).
    pub generation_epoch: Option<i64>,
    pub volume_scan_number: u16,
    /// Elevation number within the volume (PDB HW29).
    pub elevation_number: u16,
    pub radar_height_ft: i16,
    /// Maximum reflectivity (reflectivity products).
    pub max_dbz: Option<f32>,
    /// Maximum inbound velocity, knots (≤ 0; velocity products).
    pub max_inbound_kt: Option<f32>,
    /// Maximum outbound velocity, knots (≥ 0; velocity products).
    pub max_outbound_kt: Option<f32>,
    /// Maximum spectrum width, knots.
    pub max_width_kt: Option<f32>,
    /// Lowest and highest differential reflectivity, dB.
    pub min_zdr_db: Option<f32>,
    pub max_zdr_db: Option<f32>,
    /// Highest echo top, kft (echo tops).
    pub max_echo_top_kft: Option<f32>,
    /// Highest VIL, kg/m².
    pub max_vil_kg_per_m2: Option<f32>,
    /// Most precipitation, inches (accumulations).
    pub max_precip_in: Option<f32>,
    /// Fastest precipitation rate, inches per hour.
    pub max_rate_in_per_h: Option<f32>,
    /// An accumulation's period (`PrecipPeriod`): `period_hours` to
    /// `period_end_epoch`, or with `period_start_epoch` instead, the storm
    /// total from then to the end. Unix seconds (UTC).
    pub period_hours: Option<u16>,
    pub period_start_epoch: Option<i64>,
    pub period_end_epoch: Option<i64>,
    /// A layer reflectivity product's layer: bottom and top, kft.
    pub layer_bottom_kft: Option<u16>,
    pub layer_top_kft: Option<u16>,
    /// How levels map to values (`ValueScale`, flattened):
    /// * `Linear`: `scale_a` min, `scale_b` step, `scale_flag` level 1 is
    ///   range folded;
    /// * `ScaleOffset`: `scale_a` scale, `scale_b` offset, `scale_c` the
    ///   factor, data levels `scale_first_level..=scale_last_level`;
    /// * `Thresholds`: `scale_codes` the 16 threshold halfwords, `scale_a`
    ///   the factor;
    /// * `EchoTops`: `scale_a` scale, `scale_b` offset, `scale_first_level`
    ///   the data mask, `scale_last_level` the topped mask;
    /// * `LogLinear`: `scale_a` / `scale_b` the log scale and offset,
    ///   `scale_c` / `scale_d` the linear scale and offset,
    ///   `scale_first_level` the log start;
    /// * `Categorical`: nothing else.
    pub scale_kind: ScaleKind,
    pub scale_a: f32,
    pub scale_b: f32,
    pub scale_c: f32,
    pub scale_d: f32,
    pub scale_flag: bool,
    pub scale_first_level: u8,
    pub scale_last_level: u8,
    pub scale_codes: Vec<u16>,
}

/// Which kind of `ValueScale` a [`FrameInfo`] carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScaleKind {
    Linear,
    ScaleOffset,
    Thresholds,
    EchoTops,
    LogLinear,
    Categorical,
}

/// What the overlay shows; mirrors `darxen_core::annotation::AnnotationConfig`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotationConfig {
    pub time: TimeDisplay,
    pub velocity_units: VelocityUnits,
    pub show_site: bool,
    pub show_times: bool,
    pub show_product: bool,
    pub show_legend: bool,
    /// `· SAILS` at the end of a SAILS repeat's product line, and the
    /// timeline's dots under SAILS slots. Off by default.
    pub show_sails: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeDisplay {
    Utc,
    Local,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VelocityUnits {
    Knots,
    MetersPerSecond,
    Mph,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Lines of text for one corner, top to bottom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotationBlock {
    pub corner: Corner,
    pub lines: Vec<String>,
}

/// A frame's colour key, colours from its palette: a bar from
/// `first_level` (bottom) to `last_level` (top) with `ticks`, or, when
/// `categories` is not empty (HCA), a column of swatches instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Legend {
    pub units: String,
    pub first_level: u8,
    pub last_level: u8,
    /// Bottom to top. Labels that would overlap may be skipped.
    pub ticks: Vec<LegendTick>,
    /// Top to bottom.
    pub categories: Vec<LegendCategory>,
}

/// One class of a categorical legend: `RA`, `Light / moderate rain`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegendCategory {
    pub level: u8,
    pub short: String,
    pub long: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegendTick {
    pub level: u8,
    pub label: String,
}

/// Everything the overlay draws for one frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Annotations {
    pub blocks: Vec<AnnotationBlock>,
    pub legend: Option<Legend>,
}

/// The defaults: both UTC and local times, knots, everything shown but
/// SAILS cuts.
#[flutter_rust_bridge::frb(sync)]
pub fn default_annotation_config() -> AnnotationConfig {
    AnnotationConfig::from(shared::AnnotationConfig::default())
}

/// The corner text and legend for a frame.
///
/// * `palette_rgba`: the frame's palette, needed for the legend only (pass
///   `None` when the legend is hidden to skip the copy).
/// * `site_icao`: replaces the AWIPS-derived site id when the source is
///   known (live sources), which fixes non-CONUS sites.
/// * `local_offset_seconds` / `local_abbrev`: the viewer's zone at the
///   frame's scan time; without an offset, local times fall back to UTC.
/// * `cut` / `sails_index`: the frame's place in its loop (`LiveFrameInfo`);
///   a SAILS repeat adds `· SAILS` to the product line.
#[flutter_rust_bridge::frb(sync)]
#[allow(clippy::too_many_arguments)]
pub fn annotate_frame(
    info: FrameInfo,
    palette_rgba: Option<Vec<u8>>,
    config: AnnotationConfig,
    site_icao: Option<String>,
    local_offset_seconds: Option<i32>,
    local_abbrev: Option<String>,
    cut: FrameCut,
    sails_index: u8,
) -> Annotations {
    let mut meta = RadarMetadata::from(info);
    if let Some(site) = site_icao {
        meta.site_icao = site;
    }
    let config = shared::AnnotationConfig::from(config);
    let local = local_offset_seconds.map(|offset_seconds| shared::LocalZone {
        offset_seconds,
        abbrev: local_abbrev,
    });
    Annotations {
        blocks: shared::annotate(&meta, &config, local.as_ref(), Some(cut_kind(cut, sails_index)))
            .into_iter()
            .map(Into::into)
            .collect(),
        legend: palette_rgba
            .and_then(|p| shared::legend(&meta, &config, &p))
            .map(Into::into),
    }
}

impl From<&RadarMetadata> for FrameInfo {
    fn from(m: &RadarMetadata) -> Self {
        let mut info = FrameInfo {
            site_icao: m.site_icao.clone(),
            product_code: m.product_code,
            vcp: m.vcp,
            operational_mode: match m.mode {
                OperationalMode::Maintenance => 0,
                OperationalMode::CleanAir => 1,
                OperationalMode::Precipitation => 2,
                OperationalMode::Unknown(raw) => raw,
            },
            elevation_deg: m.elevation_deg,
            volume_scan_epoch: m.volume_scan_epoch,
            generation_epoch: m.generation_epoch,
            volume_scan_number: m.volume_scan_number,
            elevation_number: m.elevation_number,
            radar_height_ft: m.radar_height_ft,
            max_dbz: None,
            max_inbound_kt: None,
            max_outbound_kt: None,
            max_width_kt: None,
            min_zdr_db: None,
            max_zdr_db: None,
            max_echo_top_kft: None,
            max_vil_kg_per_m2: None,
            max_precip_in: None,
            max_rate_in_per_h: None,
            period_hours: None,
            period_start_epoch: None,
            period_end_epoch: None,
            layer_bottom_kft: m.layer.map(|l| l.bottom_kft),
            layer_top_kft: m.layer.map(|l| l.top_kft),
            scale_kind: ScaleKind::Categorical,
            scale_a: 0.0,
            scale_b: 0.0,
            scale_c: 0.0,
            scale_d: 0.0,
            scale_flag: false,
            scale_first_level: 0,
            scale_last_level: 0,
            scale_codes: Vec::new(),
        };
        match m.max_value {
            Some(MaxValue::Reflectivity { dbz }) => info.max_dbz = Some(dbz),
            Some(MaxValue::Velocity { inbound_kt, outbound_kt }) => {
                (info.max_inbound_kt, info.max_outbound_kt) = (Some(inbound_kt), Some(outbound_kt));
            }
            Some(MaxValue::SpectrumWidth { kt }) => info.max_width_kt = Some(kt),
            Some(MaxValue::DifferentialReflectivity { min_db, max_db }) => {
                (info.min_zdr_db, info.max_zdr_db) = (Some(min_db), Some(max_db));
            }
            Some(MaxValue::EchoTops { kft }) => info.max_echo_top_kft = Some(kft),
            Some(MaxValue::Vil { kg_per_m2 }) => info.max_vil_kg_per_m2 = Some(kg_per_m2),
            Some(MaxValue::Precipitation { inches }) => info.max_precip_in = Some(inches),
            Some(MaxValue::PrecipitationRate { inches_per_hour }) => info.max_rate_in_per_h = Some(inches_per_hour),
            None => {}
        }
        match m.period {
            Some(PrecipPeriod::Hours { hours, end_epoch }) => {
                (info.period_hours, info.period_end_epoch) = (Some(hours), Some(end_epoch));
            }
            Some(PrecipPeriod::StormTotal { start_epoch, end_epoch }) => {
                (info.period_start_epoch, info.period_end_epoch) = (Some(start_epoch), Some(end_epoch));
            }
            None => {}
        }
        match m.value_scale {
            ValueScale::Linear { min, step, level_one_folded } => {
                (info.scale_kind, info.scale_a, info.scale_b, info.scale_flag) =
                    (ScaleKind::Linear, min, step, level_one_folded);
            }
            ValueScale::ScaleOffset { scale, offset, first_data_level, last_data_level, factor } => {
                (info.scale_kind, info.scale_a, info.scale_b, info.scale_c) = (ScaleKind::ScaleOffset, scale, offset, factor);
                (info.scale_first_level, info.scale_last_level) = (first_data_level, last_data_level);
            }
            ValueScale::Thresholds { codes, factor } => {
                (info.scale_kind, info.scale_a, info.scale_codes) = (ScaleKind::Thresholds, factor, codes.to_vec());
            }
            ValueScale::EchoTops { mask, scale, offset, topped_mask } => {
                (info.scale_kind, info.scale_a, info.scale_b) = (ScaleKind::EchoTops, scale, offset);
                (info.scale_first_level, info.scale_last_level) = (mask, topped_mask);
            }
            ValueScale::LogLinear { lin_scale, lin_offset, log_start, log_scale, log_offset } => {
                (info.scale_kind, info.scale_a, info.scale_b) = (ScaleKind::LogLinear, log_scale, log_offset);
                (info.scale_c, info.scale_d, info.scale_first_level) = (lin_scale, lin_offset, log_start);
            }
            ValueScale::Categorical => {}
        }
        info
    }
}

impl From<FrameInfo> for RadarMetadata {
    fn from(i: FrameInfo) -> Self {
        let max_value = match (i.max_dbz, i.max_inbound_kt, i.max_outbound_kt, i.max_width_kt) {
            (Some(dbz), ..) => Some(MaxValue::Reflectivity { dbz }),
            (_, Some(inbound_kt), Some(outbound_kt), _) => Some(MaxValue::Velocity { inbound_kt, outbound_kt }),
            (.., Some(kt)) => Some(MaxValue::SpectrumWidth { kt }),
            _ => match (i.min_zdr_db, i.max_zdr_db, i.max_echo_top_kft, i.max_vil_kg_per_m2) {
                (Some(min_db), Some(max_db), ..) => Some(MaxValue::DifferentialReflectivity { min_db, max_db }),
                (_, _, Some(kft), _) => Some(MaxValue::EchoTops { kft }),
                (.., Some(kg_per_m2)) => Some(MaxValue::Vil { kg_per_m2 }),
                _ => match (i.max_precip_in, i.max_rate_in_per_h) {
                    (Some(inches), _) => Some(MaxValue::Precipitation { inches }),
                    (_, Some(inches_per_hour)) => Some(MaxValue::PrecipitationRate { inches_per_hour }),
                    _ => None,
                },
            },
        };
        let period = match (i.period_hours, i.period_start_epoch, i.period_end_epoch) {
            (Some(hours), _, Some(end_epoch)) => Some(PrecipPeriod::Hours { hours, end_epoch }),
            (None, Some(start_epoch), Some(end_epoch)) => Some(PrecipPeriod::StormTotal { start_epoch, end_epoch }),
            _ => None,
        };
        let value_scale = match i.scale_kind {
            ScaleKind::Linear => ValueScale::Linear { min: i.scale_a, step: i.scale_b, level_one_folded: i.scale_flag },
            ScaleKind::ScaleOffset => ValueScale::ScaleOffset {
                scale: i.scale_a,
                offset: i.scale_b,
                first_data_level: i.scale_first_level,
                last_data_level: i.scale_last_level,
                factor: i.scale_c,
            },
            ScaleKind::Thresholds => {
                let mut codes = [0x8000u16; 16];
                for (code, &raw) in codes.iter_mut().zip(&i.scale_codes) {
                    *code = raw;
                }
                ValueScale::Thresholds { codes, factor: i.scale_a }
            }
            ScaleKind::EchoTops => ValueScale::EchoTops {
                mask: i.scale_first_level,
                scale: i.scale_a,
                offset: i.scale_b,
                topped_mask: i.scale_last_level,
            },
            ScaleKind::LogLinear => ValueScale::LogLinear {
                lin_scale: i.scale_c,
                lin_offset: i.scale_d,
                log_start: i.scale_first_level,
                log_scale: i.scale_a,
                log_offset: i.scale_b,
            },
            ScaleKind::Categorical => ValueScale::Categorical,
        };
        RadarMetadata {
            site_icao: i.site_icao,
            product_code: i.product_code,
            vcp: i.vcp,
            mode: OperationalMode::from(i.operational_mode),
            elevation_deg: i.elevation_deg,
            layer: i
                .layer_bottom_kft
                .zip(i.layer_top_kft)
                .map(|(bottom_kft, top_kft)| LayerKft { bottom_kft, top_kft }),
            volume_scan_epoch: i.volume_scan_epoch,
            generation_epoch: i.generation_epoch,
            volume_scan_number: i.volume_scan_number,
            elevation_number: i.elevation_number,
            radar_height_ft: i.radar_height_ft,
            max_value,
            period,
            value_scale,
        }
    }
}

impl From<AnnotationConfig> for shared::AnnotationConfig {
    fn from(c: AnnotationConfig) -> Self {
        shared::AnnotationConfig {
            time: match c.time {
                TimeDisplay::Utc => shared::TimeDisplay::Utc,
                TimeDisplay::Local => shared::TimeDisplay::Local,
                TimeDisplay::Both => shared::TimeDisplay::Both,
            },
            velocity_units: match c.velocity_units {
                VelocityUnits::Knots => shared::VelocityUnits::Knots,
                VelocityUnits::MetersPerSecond => shared::VelocityUnits::MetersPerSecond,
                VelocityUnits::Mph => shared::VelocityUnits::Mph,
            },
            show_site: c.show_site,
            show_times: c.show_times,
            show_product: c.show_product,
            show_legend: c.show_legend,
            show_sails: c.show_sails,
        }
    }
}

impl From<shared::AnnotationConfig> for AnnotationConfig {
    fn from(c: shared::AnnotationConfig) -> Self {
        AnnotationConfig {
            time: match c.time {
                shared::TimeDisplay::Utc => TimeDisplay::Utc,
                shared::TimeDisplay::Local => TimeDisplay::Local,
                shared::TimeDisplay::Both => TimeDisplay::Both,
            },
            velocity_units: match c.velocity_units {
                shared::VelocityUnits::Knots => VelocityUnits::Knots,
                shared::VelocityUnits::MetersPerSecond => VelocityUnits::MetersPerSecond,
                shared::VelocityUnits::Mph => VelocityUnits::Mph,
            },
            show_site: c.show_site,
            show_times: c.show_times,
            show_product: c.show_product,
            show_legend: c.show_legend,
            show_sails: c.show_sails,
        }
    }
}

impl From<shared::AnnotationBlock> for AnnotationBlock {
    fn from(b: shared::AnnotationBlock) -> Self {
        AnnotationBlock {
            corner: match b.corner {
                shared::Corner::TopLeft => Corner::TopLeft,
                shared::Corner::TopRight => Corner::TopRight,
                shared::Corner::BottomLeft => Corner::BottomLeft,
                shared::Corner::BottomRight => Corner::BottomRight,
            },
            lines: b.lines,
        }
    }
}

impl From<shared::Legend> for Legend {
    fn from(l: shared::Legend) -> Self {
        match l {
            shared::Legend::Ticks(t) => Legend {
                units: t.units,
                first_level: t.first_level,
                last_level: t.last_level,
                ticks: t.ticks.into_iter().map(|t| LegendTick { level: t.level, label: t.label }).collect(),
                categories: Vec::new(),
            },
            shared::Legend::Categories(c) => Legend {
                units: c.units,
                first_level: 0,
                last_level: 0,
                ticks: Vec::new(),
                categories: c
                    .entries
                    .into_iter()
                    .map(|e| LegendCategory { level: e.level, short: e.short, long: e.long })
                    .collect(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use darxen_core::radar::RadarRaster;

    use super::*;

    fn mock() -> (FrameInfo, Vec<u8>) {
        let r = RadarRaster::mock();
        (FrameInfo::from(&r.metadata), r.palette_rgba)
    }

    #[test]
    fn frame_info_round_trips() {
        let r = RadarRaster::mock();
        assert_eq!(
            RadarMetadata::from(FrameInfo::from(&r.metadata)),
            r.metadata
        );
        let mut velocity = r.metadata.clone();
        velocity.max_value = Some(MaxValue::Velocity {
            inbound_kt: -40.0,
            outbound_kt: 0.0,
        });
        velocity.mode = OperationalMode::Unknown(7);
        velocity.value_scale = ValueScale::Linear { min: -63.5, step: 0.5, level_one_folded: true };
        assert_eq!(RadarMetadata::from(FrameInfo::from(&velocity)), velocity);
        let mut zdr = velocity.clone();
        zdr.max_value = Some(MaxValue::DifferentialReflectivity { min_db: -7.9, max_db: 7.9 });
        zdr.value_scale = ValueScale::ScaleOffset { scale: 16.0, offset: 128.0, first_data_level: 2, last_data_level: 255, factor: 1.0 };
        assert_eq!(RadarMetadata::from(FrameInfo::from(&zdr)), zdr);
        let mut sw = velocity.clone();
        sw.max_value = Some(MaxValue::SpectrumWidth { kt: 19.0 });
        sw.value_scale = ValueScale::Thresholds { codes: [0x8002, 0, 4, 8, 12, 16, 20, 0x8003, 0x8000, 0x8000, 0x8000, 0x8000, 0x8000, 0x8000, 0x8000, 0x8000], factor: 0.5 };
        assert_eq!(RadarMetadata::from(FrameInfo::from(&sw)), sw);
        let mut et = velocity.clone();
        et.max_value = Some(MaxValue::EchoTops { kft: 22.0 });
        et.elevation_deg = None;
        et.value_scale = ValueScale::EchoTops { mask: 0x7F, scale: 1.0, offset: 2.0, topped_mask: 0x80 };
        assert_eq!(RadarMetadata::from(FrameInfo::from(&et)), et);
        let mut vil = et.clone();
        vil.max_value = Some(MaxValue::Vil { kg_per_m2: 3.3 });
        vil.value_scale =
            ValueScale::LogLinear { lin_scale: 90.6875, lin_offset: 2.0, log_start: 20, log_scale: 38.875, log_offset: 83.875 };
        assert_eq!(RadarMetadata::from(FrameInfo::from(&vil)), vil);
        let mut du3 = et.clone();
        du3.max_value = Some(MaxValue::Precipitation { inches: 1.3 });
        du3.period = Some(PrecipPeriod::Hours { hours: 3, end_epoch: 1_797_660_000 });
        du3.value_scale =
            ValueScale::ScaleOffset { scale: 2.0, offset: 0.8, first_data_level: 1, last_data_level: 255, factor: 0.01 };
        assert_eq!(RadarMetadata::from(FrameInfo::from(&du3)), du3);
        let mut dta = du3.clone();
        dta.period = Some(PrecipPeriod::StormTotal { start_epoch: 1_797_400_000, end_epoch: 1_797_660_000 });
        assert_eq!(RadarMetadata::from(FrameInfo::from(&dta)), dta);
        let mut dpr = et.clone();
        dpr.max_value = Some(MaxValue::PrecipitationRate { inches_per_hour: 1.896 });
        assert_eq!(RadarMetadata::from(FrameInfo::from(&dpr)), dpr);
        let mut hca = velocity;
        hca.max_value = None;
        hca.value_scale = ValueScale::Categorical;
        assert_eq!(RadarMetadata::from(FrameInfo::from(&hca)), hca);
    }

    #[test]
    fn annotates_like_the_core() {
        let (info, palette) = mock();
        let mut config = default_annotation_config();
        config.time = TimeDisplay::Utc;
        let out = annotate_frame(
            info.clone(),
            Some(palette.clone()),
            config.clone(),
            None,
            None,
            None,
            FrameCut::Base,
            0,
        );
        let blocks: Vec<_> = out
            .blocks
            .iter()
            .map(|b| (b.corner, b.lines.clone()))
            .collect();
        assert_eq!(
            blocks[0],
            (
                Corner::TopLeft,
                vec!["MOCK".into(), "VCP 215 · Precip".into()]
            )
        );
        assert_eq!(
            blocks[1],
            (
                Corner::TopRight,
                vec![
                    "VT 00:00:00Z".into(),
                    "PT 00:00:30Z".into(),
                    "1970-01-01".into()
                ]
            )
        );
        assert_eq!(
            blocks[2],
            (Corner::BottomLeft, vec!["BR 0.5° · max 95 dBZ".into()])
        );
        assert_eq!(out.legend.as_ref().unwrap().units, "DBZ");

        let live = annotate_frame(info.clone(), None, config.clone(), Some("TJUA".into()), None, None, FrameCut::Unknown, 0);
        assert_eq!(live.blocks[0].lines[0], "TJUA");
        assert_eq!(live.legend, None, "no palette, no legend");

        let product = |show_sails, cut, index| {
            let config = AnnotationConfig { show_sails, ..config.clone() };
            annotate_frame(info.clone(), None, config, None, None, None, cut, index).blocks[2].lines[0].clone()
        };
        assert_eq!(product(true, FrameCut::Supplemental, 1), "BR 0.5° · max 95 dBZ · SAILS");
        assert_eq!(product(true, FrameCut::Supplemental, 3), "BR 0.5° · max 95 dBZ · SAILS 3");
        assert_eq!(product(true, FrameCut::Unknown, 0), "BR 0.5° · max 95 dBZ");
        assert_eq!(product(false, FrameCut::Supplemental, 1), "BR 0.5° · max 95 dBZ");

        let local = annotate_frame(
            info,
            None,
            default_annotation_config(),
            None,
            Some(-5 * 3600),
            Some("EST".into()),
            FrameCut::Base,
            0,
        );
        assert_eq!(local.blocks[1].lines[0], "VT 00:00:00Z  7:00:00 PM EST");
        assert_eq!(local.blocks[1].lines[2], "1970-01-01Z  1969-12-31 EST");
    }
}
