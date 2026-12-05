//! A [`StormScene`] as line work over a frame, in the app's storm styles
//! (`app/lib/widgets/storm_painter.dart`): cells and their tracks, hail
//! markers, mesocyclone circles and TVS triangles, each with a dark casing.
//!
//! Lines are km from the radar; symbol sizes are pixels, so they take the
//! frame's `px_per_km`. Fills are drawn as nested outlines (the renderer
//! draws lines only), and storm IDs are left out.

use std::f32::consts::TAU;

use darxen_core::{
    radar::graphic::Point,
    storms::{HailLevel, StormScene},
    warnings::WARNING_CASING,
};

use crate::{FrameLines, LineStyle};

const WHITE: [u8; 4] = [0xFF, 0xFF, 0xFF, 0xFF];
const PAST_GREY: [u8; 4] = [0xB8, 0xB8, 0xB8, 0xE6];
const MESO_YELLOW: [u8; 4] = [0xFF, 0xE0, 0x3C, 0xFF];
const TVS_RED: [u8; 4] = [0xFF, 0x2D, 0x2D, 0xFF];

/// Hail marker colours: green, yellow, red.
pub fn hail_color(level: HailLevel) -> [u8; 4] {
    match level {
        HailLevel::Hail => [0x4C, 0xD9, 0x64, 0xFF],
        HailLevel::Severe => [0xFF, 0xD6, 0x0A, 0xFF],
        HailLevel::Large => [0xFF, 0x3B, 0x30, 0xFF],
    }
}

/// Which storm layers to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StormLayers {
    pub tracks: bool,
    pub hail: bool,
    pub mesos: bool,
    pub tvs: bool,
}

impl Default for StormLayers {
    fn default() -> Self {
        StormLayers { tracks: true, hail: true, mesos: true, tvs: true }
    }
}

fn style(color: [u8; 4], width_px: f32) -> LineStyle {
    LineStyle { color, width_px, dash_px: None, casing: Some(WARNING_CASING) }
}

/// A polyline through `points`, as segments.
fn polyline(points: &[Point], style: LineStyle) -> FrameLines {
    let segments_km = points.windows(2).flat_map(|w| [w[0].x_km, w[0].y_km, w[1].x_km, w[1].y_km]).collect();
    FrameLines { segments_km, style }
}

/// A regular polygon of `n` corners, `r_km` from `c`, the first at `start`
/// radians clockwise from north.
fn polygon(c: Point, r_km: f32, n: usize, start: f32) -> Vec<Point> {
    (0..n)
        .map(|i| {
            let a = start + TAU * i as f32 / n as f32;
            Point::new(c.x_km + r_km * a.sin(), c.y_km + r_km * a.cos())
        })
        .collect()
}

/// A triangle filled with nested outlines, cased outside only.
fn filled(c: Point, r_km: f32, start: f32, step_km: f32, style: LineStyle, out: &mut Vec<FrameLines>) {
    out.push(FrameLines::ring(&polygon(c, r_km, 3, start), style));
    let inner = LineStyle { casing: None, ..style };
    let mut r = r_km - step_km;
    while r > 0.0 {
        out.push(FrameLines::ring(&polygon(c, r, 3, start), inner));
        r -= step_km;
    }
}

/// The scene as lines, for a frame of `px_per_km`.
pub fn storm_lines(scene: &StormScene, px_per_km: f32, layers: StormLayers) -> Vec<FrameLines> {
    let px = |n: f32| n / px_per_km;
    let mut out = Vec::new();
    if layers.mesos {
        for m in scene.mesos() {
            let r = (m.radius_km).max(px(6.0));
            out.push(FrameLines::ring(&polygon(m.at, r, 24, 0.0), style(MESO_YELLOW, if m.strong() { 3.0 } else { 1.5 })));
        }
    }
    for cell in scene.cells() {
        if layers.tracks {
            if !cell.past.is_empty() {
                let mut line = vec![cell.at];
                line.extend(&cell.past);
                out.push(polyline(&line, style(PAST_GREY, 1.0)));
                for &p in &cell.past {
                    out.push(FrameLines::ring(&polygon(p, px(1.5), 6, 0.0), style(PAST_GREY, 1.0)));
                }
            }
            if !cell.forecast.is_empty() {
                let mut line = vec![cell.at];
                line.extend(&cell.forecast);
                out.push(polyline(&line, style(WHITE, 1.5)));
                let mut segments = Vec::new();
                for w in line.windows(2) {
                    let (from, to) = (w[0], w[1]);
                    let (dx, dy) = (to.x_km - from.x_km, to.y_km - from.y_km);
                    let len = dx.hypot(dy).max(1e-6);
                    let (ux, uy) = (dx / len, dy / len);
                    // A tick across each 15-minute point.
                    let t = px(4.0);
                    let Point { x_km: tx, y_km: ty } = to;
                    segments.extend([tx - uy * t, ty + ux * t, tx + uy * t, ty - ux * t]);
                    if Some(&to) == line.last() {
                        // The arrowhead.
                        let (back, side) = (px(8.0), px(4.5));
                        let (bx, by) = (tx - ux * back, ty - uy * back);
                        segments.extend([tx, ty, bx - uy * side, by + ux * side]);
                        segments.extend([tx, ty, bx + uy * side, by - ux * side]);
                    }
                }
                out.push(FrameLines { segments_km: segments, style: style(WHITE, 1.5) });
            }
        }
        out.push(FrameLines::ring(&polygon(cell.at, px(3.5), 12, 0.0), style(WHITE, 1.5)));
        if layers.hail
            && let Some(level) = cell.hail.and_then(|h| h.level())
        {
            let at = Point::new(cell.at.x_km, cell.at.y_km + px(11.0));
            filled(at, px(5.0), 0.0, px(1.5), style(hail_color(level), 1.5), &mut out);
        }
    }
    if layers.tvs {
        for t in scene.tvs() {
            // Point down: the first corner due south.
            let (r, start) = (px(7.0), std::f32::consts::PI);
            if t.elevated {
                out.push(FrameLines::ring(&polygon(t.at, r, 3, start), style(TVS_RED, 2.0)));
            } else {
                filled(t.at, r, start, px(1.5), style(TVS_RED, 1.5), &mut out);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use darxen_core::storms::{HailInfo, Movement, StormCell, StormId, StormScene, TvsInfo};

    use super::*;

    fn cell(forecast: usize) -> StormCell {
        StormCell {
            id: StormId(*b"C0"),
            at: Point::new(10.0, 10.0),
            past: vec![Point::new(9.0, 9.0), Point::new(8.0, 8.0)],
            forecast: (1..=forecast).map(|i| Point::new(10.0 + i as f32, 10.0 + i as f32)).collect(),
            movement: Some(Movement { from_deg: 225.0, speed_kt: 20.0 }),
            hail: Some(HailInfo { poh: Some(100), posh: Some(80), max_size_in: Some(2) }),
            mesos: Vec::new(),
            tvs: vec![TvsInfo { at: Point::new(10.5, 10.0), elevated: false, storm_id: Some(StormId(*b"C0")) }],
        }
    }

    #[test]
    fn layers_can_be_left_out() {
        let scene = StormScene::from_cells(vec![cell(4)]);
        let all = storm_lines(&scene, 2.0, StormLayers::default());
        let none = storm_lines(&scene, 2.0, StormLayers { tracks: false, hail: false, mesos: false, tvs: false });
        // Only the cell marker is left.
        assert_eq!(none.len(), 1);
        assert!(all.len() > 6);
        assert!(all.iter().any(|l| l.style.color == hail_color(HailLevel::Large)));
        assert!(all.iter().any(|l| l.style.color == TVS_RED));
    }

    #[test]
    fn a_new_cell_has_no_track_lines() {
        let mut c = cell(0);
        c.past.clear();
        let scene = StormScene::from_cells(vec![c]);
        let lines = storm_lines(&scene, 2.0, StormLayers { hail: false, tvs: false, ..StormLayers::default() });
        assert_eq!(lines.len(), 1);
    }
}
