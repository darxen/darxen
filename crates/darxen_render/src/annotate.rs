//! Draws [`annotate`](darxen_core::annotation::annotate) text blocks and a
//! [`Legend`] onto a rendered RGBA frame, on the CPU.
//!
//! The layout matches the Flutter `RadarInfoOverlay`
//! (`app/lib/widgets/radar_info_overlay.dart`) at `scale = 1.0` = one logical
//! pixel: the same font file, sizes, padding and colours (the constants
//! below, mirrored there). Text is drawn after the GPU readback, so the radar
//! pipeline stays text-free and `--no-annotations` output is unchanged.

use std::sync::LazyLock;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
use darxen_core::annotation::{AnnotationBlock, CategoryLegend, Corner, Legend, TickLegend};

/// Gap between the view edge and a block, and between stacked blocks.
pub const MARGIN: f32 = 8.0;
/// Inside a block's box, around the text.
pub const PADDING: f32 = 6.0;
/// Font size (em), logical pixels.
pub const FONT_SIZE: f32 = 12.5;
/// Line advance as a multiple of [`FONT_SIZE`].
pub const LINE_HEIGHT: f32 = 1.3;
/// Block background, straight-alpha RGBA (`0xB0000000`).
pub const BOX_COLOR: [u8; 4] = [0, 0, 0, 0xB0];
/// Text and tick colour.
pub const TEXT_COLOR: [u8; 4] = [0xFF, 0xFF, 0xFF, 0xFF];
/// Width of the legend's colour bar.
pub const LEGEND_BAR_WIDTH: f32 = 14.0;
/// Tallest legend bar.
pub const LEGEND_BAR_MAX_HEIGHT: f32 = 200.0;
/// Legend bar height as a fraction of the view height, below the maximum.
pub const LEGEND_BAR_HEIGHT_FRACTION: f32 = 0.4;
/// Tick mark length, right of the bar.
pub const LEGEND_TICK_LENGTH: f32 = 3.0;
/// Gap between the bar and the tick labels (the tick mark sits in it).
pub const LEGEND_LABEL_GAP: f32 = 5.0;

/// The same file the app bundles, so both draw identical glyphs.
static FONT_BYTES: &[u8] = include_bytes!("../../../app/assets/fonts/NotoSansMono-Regular.ttf");

static FONT: LazyLock<FontRef<'static>> = LazyLock::new(|| {
    FontRef::try_from_slice(FONT_BYTES).expect("bundled NotoSansMono-Regular.ttf parses")
});

/// An axis-aligned rectangle in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.left + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.top + self.height
    }

    /// Whether pixel `(x, y)` (its top-left corner) lies inside.
    pub fn contains_pixel(&self, x: u32, y: u32) -> bool {
        let (x, y) = (x as f32, y as f32);
        x + 1.0 > self.left.floor()
            && x < self.right().ceil()
            && y + 1.0 > self.top.floor()
            && y < self.bottom().ceil()
    }
}

/// `scale` applied to the font: an em of `FONT_SIZE × scale` pixels.
fn px_scale(scale: f32) -> PxScale {
    let font = &*FONT;
    let em = FONT_SIZE * scale;
    PxScale::from(em * font.height_unscaled() / font.units_per_em().unwrap_or(1000.0))
}

/// Advance width of `text` in pixels at `scale`.
pub fn text_width(text: &str, scale: f32) -> f32 {
    let font = FONT.as_scaled(px_scale(scale));
    text.chars().map(|c| font.h_advance(font.glyph_id(c))).sum()
}

fn line_height(scale: f32) -> f32 {
    FONT_SIZE * LINE_HEIGHT * scale
}

/// The box a block occupies in a `width × height` view.
pub fn block_rect(block: &AnnotationBlock, width: u32, height: u32, scale: f32) -> Rect {
    let text_w = block
        .lines
        .iter()
        .map(|l| text_width(l, scale))
        .fold(0.0, f32::max);
    let w = text_w + 2.0 * PADDING * scale;
    let h = block.lines.len() as f32 * line_height(scale) + 2.0 * PADDING * scale;
    let m = MARGIN * scale;
    let (width, height) = (width as f32, height as f32);
    let (left, top) = match block.corner {
        Corner::TopLeft => (m, m),
        Corner::TopRight => (width - m - w, m),
        Corner::BottomLeft => (m, height - m - h),
        Corner::BottomRight => (width - m - w, height - m - h),
    };
    Rect {
        left,
        top,
        width: w,
        height: h,
    }
}

/// Where a legend goes: on the left, below the top-left block (if any).
pub fn legend_rect(
    legend: &Legend,
    blocks: &[AnnotationBlock],
    width: u32,
    height: u32,
    scale: f32,
) -> Rect {
    let m = MARGIN * scale;
    let top = blocks
        .iter()
        .find(|b| b.corner == Corner::TopLeft)
        .map_or(m, |b| block_rect(b, width, height, scale).bottom() + m);
    let line = line_height(scale);
    let labels: Vec<&str> = match legend {
        Legend::Ticks(t) => t.ticks.iter().map(|t| t.label.as_str()).collect(),
        Legend::Categories(c) => c.entries.iter().map(|e| e.short.as_str()).collect(),
    };
    let labels_w = labels.iter().map(|l| text_width(l, scale)).fold(0.0, f32::max);
    let bar_w = (LEGEND_BAR_WIDTH + LEGEND_LABEL_GAP) * scale + labels_w;
    let content_w = bar_w.max(text_width(legend.units(), scale));
    let body = match legend {
        // The bar, and half a line for the lowest label to overhang.
        Legend::Ticks(_) => legend_bar_height(height, scale) + line / 2.0,
        // A line per class.
        Legend::Categories(c) => c.entries.len() as f32 * line,
    };
    Rect {
        left: m,
        top,
        width: content_w + 2.0 * PADDING * scale,
        height: 2.0 * PADDING * scale + line + body,
    }
}

/// Bar height for a view `height` pixels tall.
pub fn legend_bar_height(height: u32, scale: f32) -> f32 {
    (LEGEND_BAR_MAX_HEIGHT * scale).min(height as f32 * LEGEND_BAR_HEIGHT_FRACTION)
}

/// Draws `blocks` in their corners and, if given, `legend` with colours from
/// its frame's 256-entry straight-alpha `palette`, over `rgba` (straight
/// alpha, `width × height`). Anything outside the image is clipped.
pub fn draw_annotations(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    blocks: &[AnnotationBlock],
    legend: Option<(&Legend, &[u8])>,
    scale: f32,
) {
    let mut canvas = Canvas {
        rgba,
        width,
        height,
    };
    for block in blocks {
        let rect = block_rect(block, width, height, scale);
        canvas.fill(rect, BOX_COLOR);
        let x = rect.left + PADDING * scale;
        for (i, line) in block.lines.iter().enumerate() {
            let top = rect.top + PADDING * scale + i as f32 * line_height(scale);
            canvas.text(line, x, top, scale);
        }
    }
    if let Some((legend, palette)) = legend {
        draw_legend(&mut canvas, legend, palette, blocks, scale);
    }
}

fn draw_legend(
    canvas: &mut Canvas<'_>,
    legend: &Legend,
    palette: &[u8],
    blocks: &[AnnotationBlock],
    scale: f32,
) {
    let rect = legend_rect(legend, blocks, canvas.width, canvas.height, scale);
    canvas.fill(rect, BOX_COLOR);
    let line = line_height(scale);
    let left = rect.left + PADDING * scale;
    canvas.text(legend.units(), left, rect.top + PADDING * scale, scale);
    let body_top = rect.top + PADDING * scale + line;
    match legend {
        Legend::Ticks(t) => draw_bar(canvas, t, palette, left, body_top, scale),
        Legend::Categories(c) => draw_swatches(canvas, c, palette, left, body_top, scale),
    }
}

/// One swatch and short code per class, top to bottom (mirrored by
/// `RadarLegend` in the app).
fn draw_swatches(
    canvas: &mut Canvas<'_>,
    legend: &CategoryLegend,
    palette: &[u8],
    left: f32,
    top: f32,
    scale: f32,
) {
    let line = line_height(scale);
    for (i, entry) in legend.entries.iter().enumerate() {
        let y = top + i as f32 * line;
        let at = usize::from(entry.level) * 4;
        if let Some(color) = palette.get(at..at + 4) {
            canvas.fill(
                Rect {
                    left,
                    top: y + 2.0 * scale,
                    width: LEGEND_BAR_WIDTH * scale,
                    height: line - 4.0 * scale,
                },
                color.try_into().unwrap(),
            );
        }
        canvas.text(&entry.short, left + (LEGEND_BAR_WIDTH + LEGEND_LABEL_GAP) * scale, y, scale);
    }
}

fn draw_bar(
    canvas: &mut Canvas<'_>,
    legend: &TickLegend,
    palette: &[u8],
    left: f32,
    bar_top: f32,
    scale: f32,
) {
    let line = line_height(scale);
    let bar_h = legend_bar_height(canvas.height, scale);
    let bar_w = LEGEND_BAR_WIDTH * scale;
    let (first, last) = (f32::from(legend.first_level), f32::from(legend.last_level));
    let rows = bar_h.ceil() as i64;
    for row in 0..rows {
        let level = level_at(first, last, (row as f32 + 0.5) / bar_h);
        let i = usize::from(level) * 4;
        let Some(color) = palette.get(i..i + 4) else {
            continue;
        };
        let y = bar_top + row as f32;
        canvas.fill(
            Rect {
                left,
                top: y,
                width: bar_w,
                height: (bar_top + bar_h - y).min(1.0),
            },
            color.try_into().unwrap(),
        );
    }

    let stride = label_stride(
        legend,
        |level| tick_y(first, last, f32::from(level), bar_top, bar_h),
        line,
    );
    for (i, tick) in legend.ticks.iter().enumerate() {
        let y = tick_y(first, last, f32::from(tick.level), bar_top, bar_h);
        let tick_rect = Rect {
            left: left + bar_w,
            top: y - 0.5 * scale,
            width: LEGEND_TICK_LENGTH * scale,
            height: scale,
        };
        canvas.fill(tick_rect, TEXT_COLOR);
        if stride.labels(i) {
            canvas.text(
                &tick.label,
                left + bar_w + LEGEND_LABEL_GAP * scale,
                y - line / 2.0,
                scale,
            );
        }
    }
}

/// Which ticks get labels: every `every`-th, counted from `anchor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LabelStride {
    every: usize,
    anchor: usize,
}

impl LabelStride {
    fn labels(self, i: usize) -> bool {
        (i as isize - self.anchor as isize).rem_euclid(self.every as isize) == 0
    }
}

/// Labels as many ticks as fit a line apart, evenly: every tick, every
/// second, every third… counted from the `0` tick (velocity) or the lowest.
/// Mirrored by `_LegendPainter` in the app.
fn label_stride(legend: &TickLegend, y_of: impl Fn(u8) -> f32, line: f32) -> LabelStride {
    let anchor = legend
        .ticks
        .iter()
        .position(|t| t.label == "0")
        .unwrap_or(0);
    let every = match legend.ticks.as_slice() {
        [a, b, ..] => {
            let spacing = (y_of(a.level) - y_of(b.level)).abs();
            if spacing > 0.0 {
                (line / spacing).ceil().max(1.0) as usize
            } else {
                1
            }
        }
        _ => 1,
    };
    LabelStride { every, anchor }
}

/// Level shown at fraction `t` (0 = top) of the bar.
fn level_at(first: f32, last: f32, t: f32) -> u8 {
    (last - t * (last - first + 1.0)).floor().clamp(first, last) as u8
}

/// Centre of `level`'s band on the bar.
fn tick_y(first: f32, last: f32, level: f32, bar_top: f32, bar_h: f32) -> f32 {
    bar_top + (last - level + 0.5) / (last - first + 1.0) * bar_h
}

struct Canvas<'a> {
    rgba: &'a mut [u8],
    width: u32,
    height: u32,
}

impl Canvas<'_> {
    /// Pixels whose centres fall in `rect`.
    fn fill(&mut self, rect: Rect, color: [u8; 4]) {
        let x0 = (rect.left.round().max(0.0) as u32).min(self.width);
        let x1 = (rect.right().round().max(0.0) as u32).min(self.width);
        let y0 = (rect.top.round().max(0.0) as u32).min(self.height);
        let y1 = (rect.bottom().round().max(0.0) as u32).min(self.height);
        for y in y0..y1 {
            for x in x0..x1 {
                self.blend(x, y, color, 1.0);
            }
        }
    }

    /// One line of text whose line box starts at `top`.
    fn text(&mut self, text: &str, left: f32, top: f32, scale: f32) {
        let font = FONT.as_scaled(px_scale(scale));
        let line = line_height(scale);
        let glyph_h = font.ascent() - font.descent();
        let baseline = top + (line - glyph_h) / 2.0 + font.ascent();
        let mut x = left;
        for c in text.chars() {
            let id = font.glyph_id(c);
            let glyph = id.with_scale_and_position(font.scale(), point(x, baseline));
            x += font.h_advance(id);
            let Some(outline) = FONT.outline_glyph(glyph) else {
                continue;
            };
            let bounds = outline.px_bounds();
            outline.draw(|gx, gy, coverage| {
                let (px, py) = (
                    bounds.min.x as i64 + i64::from(gx),
                    bounds.min.y as i64 + i64::from(gy),
                );
                if px >= 0 && py >= 0 {
                    self.blend(px as u32, py as u32, TEXT_COLOR, coverage);
                }
            });
        }
    }

    /// Straight-alpha source-over of `color` at `coverage`.
    fn blend(&mut self, x: u32, y: u32, color: [u8; 4], coverage: f32) {
        if x >= self.width || y >= self.height {
            return;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        let Some(dst) = self.rgba.get_mut(i..i + 4) else {
            return;
        };
        let sa = f32::from(color[3]) / 255.0 * coverage.clamp(0.0, 1.0);
        if sa <= 0.0 {
            return;
        }
        let da = f32::from(dst[3]) / 255.0;
        let oa = sa + da * (1.0 - sa);
        for c in 0..3 {
            let v = (f32::from(color[c]) * sa + f32::from(dst[c]) * da * (1.0 - sa)) / oa;
            dst[c] = v.round().clamp(0.0, 255.0) as u8;
        }
        dst[3] = (oa * 255.0).round() as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_metrics_match_flutter_em() {
        // Noto Sans Mono advances 0.6 em; at 12.5 px that is 7.5 px a character.
        assert!(
            (text_width("KTBW", 1.0) - 30.0).abs() < 0.05,
            "{}",
            text_width("KTBW", 1.0)
        );
        assert!((text_width("KTBW", 2.0) - 60.0).abs() < 0.1);
    }

    #[test]
    fn labels_are_evenly_spaced_from_zero() {
        let tick = |level, label: &str| darxen_core::annotation::LegendTick {
            level,
            label: label.into(),
        };
        // Ticks 8 px apart, labels need 16.25 px: every third, through 0.
        let ticks = (0..7)
            .map(|i| tick(10 + 10 * i, &((i as i32 - 4) * 10).to_string()))
            .collect();
        let legend = TickLegend {
            units: "KT".into(),
            first_level: 2,
            last_level: 255,
            ticks,
        };
        let stride = label_stride(&legend, |level| -0.8 * f32::from(level), 16.25);
        assert_eq!(
            stride,
            LabelStride {
                every: 3,
                anchor: 4
            }
        );
        let labelled: Vec<_> = (0..7).filter(|&i| stride.labels(i)).collect();
        assert_eq!(labelled, [1, 4]);
        // Room for every label.
        assert_eq!(
            label_stride(&legend, |level| -2.0 * f32::from(level), 16.25).every,
            1
        );
    }

    #[test]
    fn bar_levels_cover_the_range_top_down() {
        assert_eq!(level_at(2.0, 255.0, 0.0), 255);
        assert_eq!(level_at(2.0, 255.0, 0.9999), 2);
        assert_eq!(level_at(2.0, 255.0, 1.5), 2);
        let y = tick_y(2.0, 255.0, 255.0, 100.0, 254.0);
        assert!((y - 100.5).abs() < 1e-3);
    }
}
