//! FFI surface for vector map overlays.

use darxen_core::{project_shapefile_bytes, RadarProjection};

/// Map overlay lines projected around a radar site.
///
/// `segments` is `[x1, y1, x2, y2, …]` in kilometres from the radar, x east and
/// y **north** (flip y for screen space). It arrives in Dart as a `Float32List`
/// that can go straight to `Canvas.drawRawPoints(PointMode.lines, …)`.
pub struct OverlayLines {
    /// Independent segments, 4 floats each.
    pub segments: Vec<f32>,
    /// `segments.len() / 4`.
    pub segment_count: u32,
    /// Shapes skipped without projecting because they lie entirely out of range.
    pub shapes_culled: u32,
}

/// Projects the lines and polygon outlines of a `.shp` file around a radar site,
/// keeping only segments that pass within `max_range_km` of it.
///
/// Takes the file's bytes so Dart can feed it from bundled assets or disk alike.
pub fn project_overlay(
    shp_bytes: Vec<u8>,
    site_lat: f64,
    site_lon: f64,
    max_range_km: f64,
) -> Result<OverlayLines, String> {
    let projection =
        RadarProjection::new(site_lat, site_lon, max_range_km).map_err(|e| e.to_string())?;
    let lines = project_shapefile_bytes(&shp_bytes, &projection).map_err(|e| e.to_string())?;
    Ok(OverlayLines {
        segment_count: lines.segment_count() as u32,
        shapes_culled: lines.stats.shapes_culled as u32,
        segments: lines.coords,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_overlay_around_ktbw() {
        let shp = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../crates/darxen_core/tests/fixtures/states.shp"
        ))
        .unwrap();
        let lines = project_overlay(shp, 27.705, -82.402, 460.0).unwrap();
        assert!(lines.segment_count > 500);
        assert_eq!(lines.segments.len(), lines.segment_count as usize * 4);
        assert!(lines.shapes_culled > 0);
    }

    #[test]
    fn errors_are_strings() {
        assert!(project_overlay(vec![0; 200], 27.705, -82.402, 460.0)
            .err()
            .unwrap()
            .starts_with("shapefile"));
        assert!(project_overlay(vec![], 95.0, 0.0, 460.0).is_err());
    }
}
