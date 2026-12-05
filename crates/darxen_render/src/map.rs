//! Map overlay styles, dashing, and the app's standard layer stack.

use std::{fs::File, io::BufReader, path::Path};

use darxen_core::{
    overlay::{OverlayError, ParsedLayer},
    radar::graphic::Point,
    warnings::{Casing, WARNING_CASING},
};

/// How a line layer is stroked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineStyle {
    /// Straight-alpha RGBA.
    pub color: [u8; 4],
    /// Stroke width in pixels, independent of zoom.
    pub width_px: f32,
    /// `None` draws solid lines.
    pub dash: Option<Dash>,
    /// A dark outline stroked under the line. `None` draws none.
    pub casing: Option<Casing>,
}

/// A dash pattern, in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dash {
    pub on_px: f32,
    pub off_px: f32,
}

/// Solid segments drawn over a single frame, above the map layers: a
/// frame's warning polygons.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameLines {
    /// `[x1, y1, x2, y2, …]` km from the radar, x east, y north.
    pub segments_km: Vec<f32>,
    pub style: LineStyle,
}

impl FrameLines {
    /// A closed ring of (x, y) km as segments.
    pub fn ring(ring: &[Point], style: LineStyle) -> Self {
        let segments_km = ring
            .iter()
            .zip(ring.iter().cycle().skip(1))
            .take(if ring.first() == ring.last() { ring.len().saturating_sub(1) } else { ring.len() })
            .flat_map(|(a, b)| [a.x_km, a.y_km, b.x_km, b.y_km])
            .collect();
        FrameLines { segments_km, style }
    }
}

/// A parsed line layer and its style, projected around a radar site by
/// [`crate::Renderer::prepare_site`].
#[derive(Debug, Clone, Copy)]
pub struct Overlay<'a> {
    pub layer: &'a ParsedLayer,
    pub style: LineStyle,
}

/// The app's standard stack (`app/lib/widgets/radar_viewport.dart`), bottom to
/// top, keyed by file name in an `app/assets/shapefiles`-style directory.
pub const STANDARD_LAYERS: [LayerStyle; 4] = [
    LayerStyle {
        name: "rivers.shp",
        style: LineStyle { color: [0x4A, 0x90, 0xE2, 0xB3], width_px: 1.0, dash: None, casing: None },
    },
    LayerStyle {
        name: "counties.shp",
        style: LineStyle {
            color: [0xB3, 0xB3, 0xB3, 0x99],
            width_px: 0.75,
            dash: Some(Dash { on_px: 4.0, off_px: 3.0 }),
            casing: None,
        },
    },
    // Interstates: muted yellow, cased in dark so they stay visible over
    // radar colours close to theirs.
    LayerStyle {
        name: "highways.shp",
        style: LineStyle { color: [0xD0, 0xB1, 0x28, 0xE6], width_px: 1.25, dash: None, casing: Some(WARNING_CASING) },
    },
    LayerStyle {
        name: "states.shp",
        style: LineStyle { color: [0xFF, 0xFF, 0xFF, 0xE6], width_px: 1.5, dash: None, casing: None },
    },
];

/// A layer file of the standard stack and its style.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayerStyle {
    /// File name: `rivers.shp`.
    pub name: &'static str,
    pub style: LineStyle,
}

/// A standard layer as loaded from disk.
#[derive(Debug, Clone, PartialEq)]
pub struct StandardLayer {
    /// File name: `rivers.shp`.
    pub name: &'static str,
    pub layer: ParsedLayer,
    pub style: LineStyle,
}

impl StandardLayer {
    /// Parses whichever [`STANDARD_LAYERS`] exist in `dir`, bottom to top.
    pub fn load_all(dir: &Path) -> Result<Vec<StandardLayer>, OverlayError> {
        let mut layers = Vec::new();
        for LayerStyle { name, style } in STANDARD_LAYERS {
            let path = dir.join(name);
            if !path.is_file() {
                continue;
            }
            let file = File::open(&path).map_err(shapefile::Error::from)?;
            layers.push(StandardLayer { name, layer: ParsedLayer::parse(BufReader::new(file))?, style });
        }
        Ok(layers)
    }
}

/// Splits independent `[x1, y1, x2, y2, …]` segments into dashes of `on`
/// length separated by `off` gaps (same units as the coordinates).
///
/// When a segment starts where the previous one ended, the dash phase carries
/// over, so polylines dash continuously through their vertices. Same
/// algorithm as the app's `dashSegments`.
pub(crate) fn dash_segments(segments: &[f32], on: f32, off: f32) -> Vec<f32> {
    assert!(on > 0.0 && off > 0.0, "dash lengths must be positive");
    let period = on + off;
    let mut out = Vec::with_capacity(segments.len());
    let mut phase = 0.0f32;
    let mut last: Option<[f32; 2]> = None;

    for s in segments.as_chunks::<4>().0 {
        let &[x1, y1, x2, y2] = s;
        if last != Some([x1, y1]) {
            phase = 0.0; // a new polyline starts
        }
        last = Some([x2, y2]);

        let (dx, dy) = (x2 - x1, y2 - y1);
        let length = dx.hypot(dy);
        if length == 0.0 {
            continue;
        }
        let (ux, uy) = (dx / length, dy / length);
        let mut t = 0.0f32;
        while t < length {
            let drawing = phase < on;
            let step = (length - t).min(if drawing { on - phase } else { period - phase });
            if drawing {
                out.extend_from_slice(&[x1 + ux * t, y1 + uy * t, x1 + ux * (t + step), y1 + uy * (t + step)]);
            }
            t += step;
            phase += step;
            if phase >= period {
                phase -= period;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dashes_match_the_app() {
        // Same cases as app/test/map_layers_test.dart.
        assert_eq!(
            dash_segments(&[0., 0., 10., 0.], 2., 1.),
            [0., 0., 2., 0., 3., 0., 5., 0., 6., 0., 8., 0., 9., 0., 10., 0.]
        );
        assert_eq!(dash_segments(&[0., 0., 3., 0., 3., 0., 3., 3.], 2., 2.), [0., 0., 2., 0., 3., 1., 3., 3.]);
        assert_eq!(dash_segments(&[0., 0., 3., 0., 10., 0., 13., 0.], 2., 2.), [0., 0., 2., 0., 10., 0., 12., 0.]);
    }

    #[test]
    fn standard_layers_load_from_the_app_assets() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/assets/shapefiles");
        let names: Vec<_> = StandardLayer::load_all(&dir).unwrap().into_iter().map(|l| l.name).collect();
        assert_eq!(names, ["rivers.shp", "counties.shp", "highways.shp", "states.shp"]);
        assert!(StandardLayer::load_all(Path::new("/nonexistent")).unwrap().is_empty());
    }
}
