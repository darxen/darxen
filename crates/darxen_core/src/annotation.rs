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
//! BR 0.5° · max 63 dBZ · SAILS              (a SAILS repeat, when shown)
//! LRM mid 24–33 kft · max 50 dBZ            (a whole-volume grid)
//! PRECIP 3 h to 10:00 PM PST · max 1.3 in   (an accumulation)
//! ```

use chrono::{DateTime, FixedOffset, Utc};

use crate::radar::{
    CutKind, MaxValue, PrecipPeriod, RadarMetadata, ValueScale,
    palette::{HCA_CLASSES, PRECIPITATION_RATE_STEPS, PRECIPITATION_STEPS},
    pdb::OperationalMode,
    product_info::{ProductFamily, product_info},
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
    /// `· SAILS` after the product line of a SAILS repeat. Off by default:
    /// the repeats look like any other frame, and the label distracts.
    pub show_sails: bool,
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
            show_sails: false,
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
///
/// `cut` is what the frame is within its loop ([`crate::radar::classify_cuts`]):
/// with [`AnnotationConfig::show_sails`], a SAILS repeat ends its product
/// line with `· SAILS` (`· SAILS 2`, `· SAILS 3`), so the label comes and
/// goes without moving the rest of the line.
pub fn annotate(
    meta: &RadarMetadata,
    config: &AnnotationConfig,
    local: Option<&LocalZone>,
    cut: Option<CutKind>,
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
            lines: vec![product_line(meta, config, local, cut)],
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

/// `BR 0.5° · max 63 dBZ`, `BV 0.5° · −64/+58 kt`, `SW 0.5° · max 19 kt`
/// or `ZDR 0.5° · −7.9/+7.9 dB`: the maximum only where the PDB carries one
/// (see [`crate::radar::product_info::MaxField`]). The whole-volume grids
/// have no elevation, and name their range or layer instead:
/// `CR 124 nmi · max 54 dBZ`, `LRM low 0–24 kft (AP removed) · max 54 dBZ`,
/// `ET · max 33 kft`, `VIL · max 26 kg/m²`. The digital echo tops and VIL
/// cover the whole volume too: `HR ET · max 22 kft`,
/// `HR VIL · max 3.3 kg/m²` (one decimal below 10).
///
/// The precipitation estimates name their period, its times in the scan
/// time's zone and clock style, with the date when it isn't the scan's:
/// `PRECIP 1 h · max 0.6 in`, `PRECIP 3 h to 10:00 PM PST · max 1.3 in`,
/// `PRECIP 24 h to 4:00 AM PST Dec 18 · max 4.1 in`,
/// `PRECIP storm total since 5:19 AM PST Dec 16 · max 8.2 in`,
/// `RATE · max 2.04 in/h`.
fn product_line(
    meta: &RadarMetadata,
    config: &AnnotationConfig,
    local: Option<&LocalZone>,
    cut: Option<CutKind>,
) -> String {
    let mut line = product_info(meta.product_code)
        .map_or_else(|| format!("P{}", meta.product_code), |p| p.label.to_owned());
    if let Some(variant) = grid_variant(meta) {
        line += &format!(" {variant}");
    }
    let at = |epoch: i64| period_time(epoch, meta.volume_scan_epoch, config.time, local);
    match meta.period {
        // The hour to this volume: no time to give.
        Some(PrecipPeriod::Hours { hours: 1, .. }) if meta.product_code == 170 => line += " 1 h",
        Some(PrecipPeriod::Hours { hours, end_epoch }) => line += &format!(" {hours} h to {}", at(end_epoch)),
        Some(PrecipPeriod::StormTotal { start_epoch, .. }) => {
            line += &format!(" storm total since {}", at(start_epoch));
        }
        None => {}
    }
    if let Some(elevation) = meta.elevation_deg {
        // A real minus sign below the horizon: `−0.2°` (KMAX's lowest tilt).
        line += &format!(" {}°", decimal(elevation, 1, false));
    }
    let units = config.velocity_units;
    let convert = |kt: f32| kt * KT_IN_MPS * units.per_mps();
    match meta.max_value {
        Some(MaxValue::Reflectivity { dbz }) => line += &format!(" · max {} dBZ", plain(dbz)),
        Some(MaxValue::Velocity {
            inbound_kt,
            outbound_kt,
        }) => {
            line += &format!(
                " · {}/{} {}",
                signed(convert(inbound_kt)),
                signed(convert(outbound_kt)),
                units.label()
            );
        }
        Some(MaxValue::SpectrumWidth { kt }) => {
            line += &format!(" · max {} {}", plain(convert(kt)), units.label());
        }
        Some(MaxValue::DifferentialReflectivity { min_db, max_db }) => {
            line += &format!(" · {}/{} dB", decimal(min_db, 1, true), decimal(max_db, 1, true));
        }
        Some(MaxValue::EchoTops { kft }) => line += &format!(" · max {} kft", plain(kft)),
        Some(MaxValue::Vil { kg_per_m2 }) => {
            // The digital product reports light rain's fractions of 1 kg/m².
            let value = if kg_per_m2 < 9.95 { decimal(kg_per_m2, 1, false) } else { plain(kg_per_m2) };
            line += &format!(" · max {value} kg/m²");
        }
        Some(MaxValue::Precipitation { inches }) => line += &format!(" · max {} in", decimal(inches, 1, false)),
        Some(MaxValue::PrecipitationRate { inches_per_hour }) => {
            line += &format!(" · max {} in/h", decimal(inches_per_hour, 2, false));
        }
        None => {}
    }
    if let Some(label) = cut.filter(|_| config.show_sails).and_then(sails_label) {
        line += &format!(" · {label}");
    }
    line
}

/// A precipitation period's end or start: `06:00Z`, or in the viewer's
/// zone as the scan time shows it (`10:00 PM PST`), followed by the date
/// (`Dec 18`) when it isn't the scan's own in that zone.
fn period_time(epoch: i64, scan_epoch: i64, time: TimeDisplay, local: Option<&LocalZone>) -> String {
    let utc = |e: i64| DateTime::<Utc>::from_timestamp(e, 0).unwrap_or_default();
    let (text, date, scan_date) = match local.filter(|_| time != TimeDisplay::Utc) {
        Some(zone) => {
            let offset = FixedOffset::east_opt(zone.offset_seconds).unwrap_or(FixedOffset::east_opt(0).unwrap());
            let (t, scan) = (utc(epoch).with_timezone(&offset), utc(scan_epoch).with_timezone(&offset));
            (format!("{} {}", t.format("%-I:%M %p"), zone.name()), t.date_naive(), scan.date_naive())
        }
        None => (utc(epoch).format("%H:%MZ").to_string(), utc(epoch).date_naive(), utc(scan_epoch).date_naive()),
    };
    if date == scan_date { text } else { format!("{text} {}", date.format("%b %-d")) }
}

/// What sets a whole-volume grid apart from its family's other products:
/// the composite's range (`124 nmi`) or the layer (`mid 24–33 kft`, the
/// heights from the PDB); `None` for the rest.
fn grid_variant(meta: &RadarMetadata) -> Option<String> {
    let layer = |name: &str| meta.layer.map(|l| format!("{name} {}–{} kft", l.bottom_kft, l.top_kft));
    match meta.product_code {
        37 => Some("124 nmi".to_owned()),
        38 => Some("248 nmi".to_owned()),
        67 => layer("low").map(|l| l + " (AP removed)"),
        66 => layer("mid"),
        90 => layer("high"),
        _ => None,
    }
}

/// `SAILS`, `SAILS 2`, `SAILS 3` for a supplemental cut; `None` otherwise.
pub fn sails_label(cut: CutKind) -> Option<String> {
    match cut {
        CutKind::Supplemental { index: 1 } => Some("SAILS".to_owned()),
        CutKind::Supplemental { index } => Some(format!("SAILS {index}")),
        CutKind::Base | CutKind::Unknown => None,
    }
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

/// `places` decimals, a real minus sign, and `+` when `sign` and positive:
/// `−7.9`, `0.0`, `+7.9`, `0.95`.
fn decimal(value: f32, places: usize, sign: bool) -> String {
    let text = format!("{:.*}", places, value.abs());
    let zero = text.bytes().all(|b| b == b'0' || b == b'.');
    match value {
        _ if zero => text,
        v if v < 0.0 => format!("\u{2212}{text}"),
        _ if sign => format!("+{text}"),
        _ => text,
    }
}

/// A frame's colour key: a bar with ticks for products with values, or a
/// list of swatches for classes (HCA). Drawers take the colours from the
/// frame's own palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Legend {
    Ticks(TickLegend),
    Categories(CategoryLegend),
}

impl Legend {
    /// The heading: `DBZ`, `KT`, `DB`, `CC`, `HCA`…
    pub fn units(&self) -> &str {
        match self {
            Legend::Ticks(t) => &t.units,
            Legend::Categories(c) => &c.units,
        }
    }
}

/// A colour bar: palette levels `first_level` (bottom) to `last_level`
/// (top), with labelled ticks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TickLegend {
    /// Heading above the bar: `DBZ`, `KT`, `M/S`, `MPH`, `DB`, `CC`, `°/KM`,
    /// `KFT`, `KG/M²`.
    pub units: String,
    pub first_level: u8,
    pub last_level: u8,
    /// Bottom to top. Drawers may skip labels that would overlap.
    pub ticks: Vec<LegendTick>,
}

/// A labelled level on a [`TickLegend`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegendTick {
    pub level: u8,
    pub label: String,
}

/// A column of colour swatches, one per class, top to bottom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategoryLegend {
    pub units: String,
    pub entries: Vec<LegendCategory>,
}

/// One class: its palette level, code (`RA`) and name (`Light / moderate rain`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegendCategory {
    pub level: u8,
    pub short: String,
    pub long: String,
}

/// How a family's values read on its legend.
struct TickStyle {
    units: String,
    /// Display units per native unit.
    per_native: f32,
    spacing: f32,
    label: fn(f32) -> String,
    /// Ticks at these values instead, each on the first level at or above
    /// it: the colour steps of palettes whose steps aren't evenly spaced.
    steps: Option<&'static [f32]>,
}

fn tick_style(family: ProductFamily, config: &AnnotationConfig) -> TickStyle {
    let v = config.velocity_units;
    let style =
        |units: &str, per_native, spacing, label| TickStyle { units: units.to_owned(), per_native, spacing, label, steps: None };
    let stepped = |units: &str, steps| TickStyle { steps: Some(steps), ..style(units, 1.0, 1.0, inches) };
    match family {
        ProductFamily::Reflectivity
        | ProductFamily::HydrometeorClass
        | ProductFamily::CompositeReflectivity
        | ProductFamily::LayerReflectivity => style("DBZ", 1.0, 10.0, plain),
        ProductFamily::EchoTops => style("KFT", 1.0, 10.0, plain),
        ProductFamily::Vil => style("KG/M²", 1.0, 10.0, plain),
        ProductFamily::Velocity | ProductFamily::StormRelativeVelocity => {
            style(&v.label().to_uppercase(), v.per_mps(), v.tick_spacing(), signed)
        }
        ProductFamily::SpectrumWidth => style(&v.label().to_uppercase(), v.per_mps(), v.tick_spacing(), plain),
        ProductFamily::DifferentialReflectivity => style("DB", 1.0, 2.0, signed),
        ProductFamily::CorrelationCoefficient => style("CC", 1.0, 0.1, |v| decimal(v, 1, false)),
        ProductFamily::SpecificDifferentialPhase => style("°/KM", 1.0, 2.0, signed),
        ProductFamily::Precipitation => stepped("IN", &PRECIPITATION_STEPS),
        ProductFamily::PrecipitationRate => stepped("IN/H", &PRECIPITATION_RATE_STEPS),
    }
}

/// Inches with up to two decimals, trailing zeros dropped: `0.01`, `0.1`,
/// `0.25`, `1`, `1.5`.
fn inches(value: f32) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The legend for a sweep drawn with `palette_rgba` (256 straight-alpha
/// RGBA entries):
/// * HCA: a swatch for every class the palette draws;
/// * linear scales: a bar over the data levels the palette draws, with
///   ticks on round values (every 10 dBZ, 10 kt / 5 m/s / 10 mph, 2 dB,
///   0.1 CC, 2 °/km, 10 kft). Topped echo tops repeat the untopped
///   levels' colours, so the bar leaves them out;
/// * digital VIL's log scale: ticks at 1, 2, 5, 10, 20, 50 kg/m²;
/// * 16-level products: a bar with every data level labelled with its
///   threshold value.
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
    let visible = |level: u8| {
        palette_rgba
            .get(usize::from(level) * 4 + 3)
            .is_some_and(|&a| a > 0)
    };
    if *scale == ValueScale::Categorical {
        let entries: Vec<_> = HCA_CLASSES
            .iter()
            .filter(|c| visible(c.code))
            .map(|c| LegendCategory {
                level: c.code,
                short: c.short.to_owned(),
                long: c.long.to_owned(),
            })
            .collect();
        return (!entries.is_empty()).then(|| {
            Legend::Categories(CategoryLegend {
                units: "HCA".to_owned(),
                entries,
            })
        });
    }

    let data = |level: &u8| visible(*level) && scale.value(*level).is_some() && !scale.is_topped(*level);
    let first_level = (0..=u8::MAX).find(data)?;
    let last_level = (0..=u8::MAX).rev().find(data)?;
    let family = product_info(meta.product_code).map_or(ProductFamily::Reflectivity, |p| p.family);
    let style = tick_style(family, config);
    let display = |level: u8| scale.value(level).map(|v| v * style.per_native);

    let mut ticks: Vec<LegendTick> = Vec::new();
    if let Some(steps) = style.steps {
        for &step in steps {
            let at = (first_level..=last_level).find(|&l| data(&l) && display(l).is_some_and(|v| v >= step - 1e-5));
            if let Some(level) = at.filter(|&l| ticks.last().is_none_or(|t| t.level != l)) {
                ticks.push(LegendTick { level, label: (style.label)(step) });
            }
        }
    } else if let ValueScale::Thresholds { .. } = scale {
        for level in first_level..=last_level {
            if let Some(value) = display(level).filter(|_| data(&level)) {
                ticks.push(LegendTick { level, label: (style.label)(value) });
            }
        }
    } else {
        let (lo, hi) = (display(first_level)?, display(last_level)?);
        let (lo, hi) = (lo.min(hi), lo.max(hi));
        let spacing = style.spacing;
        let values: Vec<f32> = if let ValueScale::LogLinear { .. } = scale {
            // Evenly spaced on the bar, which is logarithmic. The level
            // check below drops those off the bar.
            (-1..=2).flat_map(|decade| [1.0, 2.0, 5.0].map(|m| m * 10f32.powi(decade))).collect()
        } else {
            ((lo / spacing - 1e-4).ceil() as i32..=(hi / spacing + 1e-4).floor() as i32)
                .map(|k| k as f32 * spacing)
                .collect()
        };
        for value in values {
            let Some(level) = scale.level_of(value / style.per_native) else { continue };
            let level = level.round();
            if level < f32::from(first_level) || level > f32::from(last_level) {
                continue;
            }
            let level = level as u8;
            if ticks.last().is_some_and(|t| t.level == level) {
                continue;
            }
            ticks.push(LegendTick { level, label: (style.label)(value) });
        }
    }
    Some(Legend::Ticks(TickLegend {
        units: style.units,
        first_level,
        last_level,
        ticks,
    }))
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
    fn decimals() {
        assert_eq!(decimal(-7.94, 1, true), "\u{2212}7.9");
        assert_eq!(decimal(7.9, 1, true), "+7.9");
        assert_eq!(decimal(-0.01, 1, true), "0.0");
        assert_eq!(decimal(0.95, 2, false), "0.95");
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
