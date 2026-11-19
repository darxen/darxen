//! The text and legend drawn over a radar view: what they say, not how they
//! are drawn.
//!
//! [`annotate`] turns a sweep's [`RadarMetadata`] into a few lines of text per
//! view corner, and [`legend`] lays out its colour scale. Both are pure (no
//! clock, no I/O), so the Flutter overlay and the `darxen-render` PNGs show
//! the same content and each draws it with its own text engine.
//!
//! ```text
//! KTBW                        VT 19:17:42Z  2:17:42 PM EST
//! VCP 215 · Precip            PT 19:18:16Z  2:18:16 PM EST
//!                             2026-11-17
//! DBZ
//! ▉ 70
//! ▉ 60  (legend)
//! …
//! BR 0.5° · max 63 dBZ                      (next update: app only)
//! ```

use chrono::{DateTime, FixedOffset, Utc};

use crate::radar::{
    MaxValue, RadarMetadata, Units,
    pdb::OperationalMode,
    product_info::{ProductKind, product_info},
};

/// What [`annotate`] and [`legend`] include, and how they format it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotationConfig {
    pub time: TimeDisplay,
    pub velocity_units: VelocityUnits,
    /// Site and VCP / mode (top left).
    pub show_site: bool,
    /// Scan and product times (top right).
    pub show_times: bool,
    /// Product, elevation and maximum value (bottom left).
    pub show_product: bool,
    pub show_legend: bool,
}

impl Default for AnnotationConfig {
    fn default() -> Self {
        Self {
            time: TimeDisplay::default(),
            velocity_units: VelocityUnits::default(),
            show_site: true,
            show_times: true,
            show_product: true,
            show_legend: true,
        }
    }
}

/// Which clock times are shown in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TimeDisplay {
    Utc,
    /// The caller's [`LocalZone`]; UTC when none is given.
    Local,
    #[default]
    Both,
}

/// Units for velocity values and the velocity legend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum VelocityUnits {
    #[default]
    Knots,
    MetersPerSecond,
    Mph,
}

impl VelocityUnits {
    /// Legend heading and value suffix.
    fn label(self) -> &'static str {
        match self {
            Self::Knots => "kt",
            Self::MetersPerSecond => "m/s",
            Self::Mph => "mph",
        }
    }

    /// Display units per m/s.
    fn per_mps(self) -> f32 {
        match self {
            Self::Knots => 1.0 / KT_IN_MPS,
            Self::MetersPerSecond => 1.0,
            Self::Mph => 1.0 / MPH_IN_MPS,
        }
    }

    /// Legend tick spacing, in display units.
    fn tick_spacing(self) -> f32 {
        match self {
            Self::Knots | Self::Mph => 10.0,
            Self::MetersPerSecond => 5.0,
        }
    }
}

/// One knot in m/s.
const KT_IN_MPS: f32 = 1852.0 / 3600.0;
/// One mile per hour in m/s.
const MPH_IN_MPS: f32 = 0.44704;

/// The viewer's time zone at one instant.
///
/// Passed per call, not stored in [`AnnotationConfig`]: the caller computes
/// the offset at the scan's own instant, so a loop that crosses a DST change
/// labels every frame correctly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalZone {
    /// Local time minus UTC.
    pub offset_seconds: i32,
    /// `EST`; without one the zone shows as `UTC−5`.
    pub abbrev: Option<String>,
}

impl LocalZone {
    fn name(&self) -> String {
        if let Some(abbrev) = &self.abbrev {
            return abbrev.clone();
        }
        let minutes = self.offset_seconds / 60;
        let sign = if minutes < 0 { '\u{2212}' } else { '+' };
        match (minutes.abs() / 60, minutes.abs() % 60) {
            (0, 0) => "UTC".to_owned(),
            (h, 0) => format!("UTC{sign}{h}"),
            (h, m) => format!("UTC{sign}{h}:{m:02}"),
        }
    }
}

/// A corner of the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    /// The live next-update line, drawn by the app only (it changes every
    /// second); [`annotate`] never fills it.
    BottomRight,
}

/// Lines of text for one corner, top to bottom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotationBlock {
    pub corner: Corner,
    pub lines: Vec<String>,
}

/// The corner text blocks for one sweep: top left (site), top right (times)
/// and bottom left (product), each left out when its `show_*` flag is off.
pub fn annotate(
    meta: &RadarMetadata,
    config: &AnnotationConfig,
    local: Option<&LocalZone>,
) -> Vec<AnnotationBlock> {
    let mut blocks = Vec::new();
    if config.show_site {
        blocks.push(AnnotationBlock {
            corner: Corner::TopLeft,
            lines: vec![
                meta.site_icao.clone(),
                format!("VCP {} · {}", meta.vcp, mode_label(meta.mode)),
            ],
        });
    }
    if config.show_times {
        blocks.push(AnnotationBlock {
            corner: Corner::TopRight,
            lines: time_lines(meta, config.time, local),
        });
    }
    if config.show_product {
        blocks.push(AnnotationBlock {
            corner: Corner::BottomLeft,
            lines: vec![product_line(meta, config)],
        });
    }
    blocks
}

fn mode_label(mode: OperationalMode) -> String {
    match mode {
        OperationalMode::Precipitation => "Precip".to_owned(),
        OperationalMode::CleanAir => "Clear air".to_owned(),
        OperationalMode::Maintenance => "Maint".to_owned(),
        OperationalMode::Unknown(raw) => format!("Mode {raw}"),
    }
}

/// `VT …`, `PT …` (when the generation time is known), then the date.
fn time_lines(meta: &RadarMetadata, time: TimeDisplay, local: Option<&LocalZone>) -> Vec<String> {
    let utc = |epoch: i64| DateTime::<Utc>::from_timestamp(epoch, 0).unwrap_or_default();
    let zoned = |epoch: i64, zone: &LocalZone| {
        let offset =
            FixedOffset::east_opt(zone.offset_seconds).unwrap_or(FixedOffset::east_opt(0).unwrap());
        utc(epoch).with_timezone(&offset)
    };
    let local = local.filter(|_| time != TimeDisplay::Utc);
    let stamp = |epoch: i64| {
        let z = utc(epoch).format("%H:%M:%SZ").to_string();
        match (time, local) {
            (TimeDisplay::Both, Some(zone)) => {
                format!(
                    "{z}  {} {}",
                    zoned(epoch, zone).format("%-I:%M:%S %p"),
                    zone.name()
                )
            }
            (_, Some(zone)) => format!(
                "{} {}",
                zoned(epoch, zone).format("%-I:%M:%S %p"),
                zone.name()
            ),
            (_, None) => z,
        }
    };

    let mut lines = vec![format!("VT {}", stamp(meta.volume_scan_epoch))];
    if let Some(generated) = meta.generation_epoch {
        lines.push(format!("PT {}", stamp(generated)));
    }
    let utc_date = utc(meta.volume_scan_epoch).format("%Y-%m-%d").to_string();
    lines.push(match (time, local) {
        (_, None) => utc_date,
        (TimeDisplay::Local, Some(zone)) => zoned(meta.volume_scan_epoch, zone)
            .format("%Y-%m-%d")
            .to_string(),
        (_, Some(zone)) => {
            let local_date = zoned(meta.volume_scan_epoch, zone)
                .format("%Y-%m-%d")
                .to_string();
            if local_date == utc_date {
                utc_date
            } else {
                format!("{utc_date}Z  {local_date} {}", zone.name())
            }
        }
    });
    lines
}

/// `BR 0.5° · max 63 dBZ` or `BV 0.5° · −64/+58 kt`.
fn product_line(meta: &RadarMetadata, config: &AnnotationConfig) -> String {
    let mut line = product_info(meta.product_code)
        .map_or_else(|| format!("P{}", meta.product_code), |p| p.label.to_owned());
    if let Some(elevation) = meta.elevation_deg {
        line += &format!(" {elevation:.1}°");
    }
    match meta.max_value {
        Some(MaxValue::Reflectivity { dbz }) => line += &format!(" · max {} dBZ", plain(dbz)),
        Some(MaxValue::Velocity {
            inbound_kt,
            outbound_kt,
        }) => {
            let units = config.velocity_units;
            let convert = |kt: f32| kt * KT_IN_MPS * units.per_mps();
            line += &format!(
                " · {}/{} {}",
                signed(convert(inbound_kt)),
                signed(convert(outbound_kt)),
                units.label()
            );
        }
        None => {}
    }
    line
}

/// Rounded, with a real minus sign: `−5`, `0`, `12`.
fn plain(value: f32) -> String {
    match value.round() as i32 {
        n if n < 0 => format!("\u{2212}{}", -n),
        n => n.to_string(),
    }
}

/// Rounded, signed unless zero: `−64`, `0`, `+58`.
fn signed(value: f32) -> String {
    match value.round() as i32 {
        n if n > 0 => format!("+{n}"),
        _ => plain(value),
    }
}

/// A colour scale: palette levels `first_level` (bottom) to `last_level`
/// (top), with labelled ticks on round values. Drawers take the colours from
/// the frame's own palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Legend {
    /// Heading above the bar: `DBZ`, `KT`, `M/S` or `MPH`.
    pub units: String,
    pub first_level: u8,
    pub last_level: u8,
    /// Bottom to top. Drawers may skip labels that would overlap.
    pub ticks: Vec<LegendTick>,
}

/// A labelled level on a [`Legend`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegendTick {
    pub level: u8,
    pub label: String,
}

/// The legend for a sweep drawn with `palette_rgba` (256 straight-alpha
/// RGBA entries): it spans the levels the palette draws (alpha > 0) and
/// puts ticks every 10 dBZ, or every 10 kt / 5 m/s / 10 mph.
///
/// `None` when `config.show_legend` is off or the palette draws nothing.
pub fn legend(
    meta: &RadarMetadata,
    config: &AnnotationConfig,
    palette_rgba: &[u8],
) -> Option<Legend> {
    if !config.show_legend {
        return None;
    }
    let scale = &meta.value_scale;
    let visible = |level: &u8| {
        palette_rgba
            .get(usize::from(*level) * 4 + 3)
            .is_some_and(|&a| a > 0)
    };
    let first_level = (scale.first_level..=u8::MAX).find(visible)?;
    let last_level = (scale.first_level..=u8::MAX).rev().find(visible)?;

    let kind = product_info(meta.product_code).map(|p| p.kind);
    let (units, per_native, spacing) = match (scale.units, kind) {
        (Units::MetersPerSecond, _) | (_, Some(ProductKind::Velocity)) => {
            let v = config.velocity_units;
            (v.label().to_uppercase(), v.per_mps(), v.tick_spacing())
        }
        (Units::Dbz, _) => ("DBZ".to_owned(), 1.0, 10.0),
    };
    let label = |v: f32| if units == "DBZ" { plain(v) } else { signed(v) };

    let display = |level: u8| scale.value(level).map(|v| v * per_native);
    let (lo, hi) = (display(first_level)?, display(last_level)?);
    let (lo, hi) = (lo.min(hi), lo.max(hi));
    let mut ticks: Vec<LegendTick> = Vec::new();
    for k in (lo / spacing).ceil() as i32..=(hi / spacing).floor() as i32 {
        let value = k as f32 * spacing;
        let level = f32::from(scale.first_level) + (value / per_native - scale.min) / scale.step;
        let level = level.round();
        if level < f32::from(first_level) || level > f32::from(last_level) {
            continue;
        }
        let level = level as u8;
        if ticks.last().is_some_and(|t| t.level == level) {
            continue;
        }
        ticks.push(LegendTick {
            level,
            label: label(value),
        });
    }
    Some(Legend {
        units,
        first_level,
        last_level,
        ticks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zone_names() {
        let zone = |s, abbrev: Option<&str>| LocalZone {
            offset_seconds: s,
            abbrev: abbrev.map(str::to_owned),
        };
        assert_eq!(zone(-4 * 3600, None).name(), "UTC\u{2212}4");
        assert_eq!(zone(5 * 3600 + 1800, None).name(), "UTC+5:30");
        assert_eq!(zone(0, None).name(), "UTC");
        assert_eq!(zone(-5 * 3600, Some("EST")).name(), "EST");
    }

    #[test]
    fn signs() {
        assert_eq!(
            (plain(-4.6), plain(0.2), plain(63.0)),
            ("\u{2212}5".into(), "0".into(), "63".into())
        );
        assert_eq!(
            (signed(-64.0), signed(-0.2), signed(58.0)),
            ("\u{2212}64".into(), "0".into(), "+58".into())
        );
    }
}
