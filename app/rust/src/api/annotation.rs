//! FFI surface for the radar overlay text and legend.
//!
//! The content comes from `darxen_core::annotation`, the same code that
//! labels `darxen-render` PNGs; Flutter only lays it out and draws it. These
//! are small mirror types of the core ones, without bytes.

use darxen_core::{
    annotation as shared,
    radar::{MaxValue, RadarMetadata, Units, ValueScale, pdb::OperationalMode},
};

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
    pub radar_height_ft: i16,
    /// Maximum reflectivity (reflectivity products).
    pub max_dbz: Option<f32>,
    /// Maximum inbound velocity, knots (≤ 0; velocity products).
    pub max_inbound_kt: Option<f32>,
    /// Maximum outbound velocity, knots (≥ 0; velocity products).
    pub max_outbound_kt: Option<f32>,
    /// Level `n ≥ scale_first_level` is `scale_min + (n − scale_first_level) × scale_step`.
    pub scale_first_level: u8,
    pub scale_min: f32,
    pub scale_step: f32,
    pub scale_units: ValueUnits,
    /// The scale is an approximation (16-level products).
    pub scale_approximate: bool,
}

/// Units of a frame's level values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ValueUnits {
    Dbz,
    MetersPerSecond,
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

/// Colour scale from `first_level` (bottom) to `last_level` (top); colours
/// come from the frame's palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Legend {
    pub units: String,
    pub first_level: u8,
    pub last_level: u8,
    /// Bottom to top. Labels that would overlap may be skipped.
    pub ticks: Vec<LegendTick>,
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

/// The defaults: both UTC and local times, knots, everything shown.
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
#[flutter_rust_bridge::frb(sync)]
pub fn annotate_frame(
    info: FrameInfo,
    palette_rgba: Option<Vec<u8>>,
    config: AnnotationConfig,
    site_icao: Option<String>,
    local_offset_seconds: Option<i32>,
    local_abbrev: Option<String>,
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
        blocks: shared::annotate(&meta, &config, local.as_ref())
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
        let (max_dbz, max_inbound_kt, max_outbound_kt) = match m.max_value {
            Some(MaxValue::Reflectivity { dbz }) => (Some(dbz), None, None),
            Some(MaxValue::Velocity {
                inbound_kt,
                outbound_kt,
            }) => (None, Some(inbound_kt), Some(outbound_kt)),
            None => (None, None, None),
        };
        let s = m.value_scale;
        FrameInfo {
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
            radar_height_ft: m.radar_height_ft,
            max_dbz,
            max_inbound_kt,
            max_outbound_kt,
            scale_first_level: s.first_level,
            scale_min: s.min,
            scale_step: s.step,
            scale_units: match s.units {
                Units::Dbz => ValueUnits::Dbz,
                Units::MetersPerSecond => ValueUnits::MetersPerSecond,
            },
            scale_approximate: s.approximate,
        }
    }
}

impl From<FrameInfo> for RadarMetadata {
    fn from(i: FrameInfo) -> Self {
        let max_value = match (i.max_dbz, i.max_inbound_kt, i.max_outbound_kt) {
            (Some(dbz), _, _) => Some(MaxValue::Reflectivity { dbz }),
            (None, Some(inbound_kt), Some(outbound_kt)) => Some(MaxValue::Velocity {
                inbound_kt,
                outbound_kt,
            }),
            _ => None,
        };
        RadarMetadata {
            site_icao: i.site_icao,
            product_code: i.product_code,
            vcp: i.vcp,
            mode: OperationalMode::from(i.operational_mode),
            elevation_deg: i.elevation_deg,
            volume_scan_epoch: i.volume_scan_epoch,
            generation_epoch: i.generation_epoch,
            volume_scan_number: i.volume_scan_number,
            radar_height_ft: i.radar_height_ft,
            max_value,
            value_scale: ValueScale {
                first_level: i.scale_first_level,
                min: i.scale_min,
                step: i.scale_step,
                units: match i.scale_units {
                    ValueUnits::Dbz => Units::Dbz,
                    ValueUnits::MetersPerSecond => Units::MetersPerSecond,
                },
                approximate: i.scale_approximate,
            },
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
        Legend {
            units: l.units,
            first_level: l.first_level,
            last_level: l.last_level,
            ticks: l
                .ticks
                .into_iter()
                .map(|t| LegendTick {
                    level: t.level,
                    label: t.label,
                })
                .collect(),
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
        velocity.value_scale.units = Units::MetersPerSecond;
        assert_eq!(RadarMetadata::from(FrameInfo::from(&velocity)), velocity);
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

        let live = annotate_frame(info.clone(), None, config, Some("TJUA".into()), None, None);
        assert_eq!(live.blocks[0].lines[0], "TJUA");
        assert_eq!(live.legend, None, "no palette, no legend");

        let local = annotate_frame(
            info,
            None,
            default_annotation_config(),
            None,
            Some(-5 * 3600),
            Some("EST".into()),
        );
        assert_eq!(local.blocks[1].lines[0], "VT 00:00:00Z  7:00:00 PM EST");
        assert_eq!(local.blocks[1].lines[2], "1970-01-01Z  1969-12-31 EST");
    }
}
