//! `darxen_render`: headless `wgpu` rendering of NEXRAD Level III sweeps.
//!
//! The pipeline mirrors the Flutter app so both produce the same picture:
//!
//! * the sweep is a [`RadarRaster`] uploaded as an `R8Unorm` texture plus a
//!   256-entry palette, and a WGSL port of `app/shaders/radar.frag` does the
//!   polar lookup per pixel ([`radar.wgsl`](../src/radar.wgsl));
//! * map layers are [`ParsedLayer`]s projected around the site with
//!   [`RadarProjection`] and drawn as constant-width quads with 4× MSAA;
//! * the km ↔ pixel mapping is [`View::geometry`], the same as the app's
//!   `RadarGeometry`: at zoom 1 the range circle touches the shorter side.
//!
//! [`Renderer`] owns the device, pipelines and frame buffers. For many frames
//! (a radar loop, panning and zooming, several views of one sweep), upload
//! each sweep once with [`Renderer::prepare_sweep`], project the map once per
//! radar site with [`Renderer::prepare_site`], and draw with
//! [`Renderer::render_prepared_rgba`]:
//!
//! ```no_run
//! # use darxen_core::radar::RadarRaster;
//! # use darxen_core::storms::Point;
//! # use darxen_render::{FrameOptions, MapDetail, Overlay, Renderer, RenderError, View};
//! # fn demo(renderer: &Renderer, sweeps: &[RadarRaster], overlays: &[Overlay<'_>]) -> Result<(), RenderError> {
//! let first = &sweeps[0];
//! let detail = MapDetail::for_view(&View::default(), 800, 800, first.max_range_km);
//! let site = renderer.prepare_site(first.site_lat, first.site_lon, detail, overlays)?;
//! for raster in sweeps {
//!     let sweep = renderer.prepare_sweep(raster);
//!     for zoom in [1.0, 2.0, 4.0] {
//!         let options = FrameOptions::new(800, 800).with_view(View { zoom, center: Point::default() });
//!         let rgba = renderer.render_prepared_rgba(&sweep, Some(&site), &options)?;
//!     }
//! }
//! # Ok(()) }
//! ```
//!
//! [`Renderer::render_rgba`], [`render_frame_rgba`] and [`render_frame_png`]
//! do all of that for a single frame. [`annotate::draw_annotations`] then
//! draws the site, time and product text and the colour legend over the
//! readback on the CPU, matching the app's overlay, and
//! [`animation::encoder_for`] writes a sequence of frames as an animated GIF.
//!
//! [`ParsedLayer`]: darxen_core::overlay::ParsedLayer
//! [`RadarProjection`]: darxen_core::overlay::RadarProjection

pub mod animation;
pub mod annotate;
mod gpu;
mod map;
pub mod storms;

use darxen_core::{
    overlay::{MapExtent, OverlayError, DEFAULT_LOD_TOLERANCES_KM},
    radar::{Level3Product, RadarRaster, RasterError},
    storms::Point,
};
use thiserror::Error;

pub use gpu::{
    dash_octave, PreparedSite, PreparedSweep, Renderer, MAX_CACHED_DASH_OCTAVES, MAX_DASH_OCTAVE, MIN_DASH_OCTAVE,
    SITE_TOLERANCE_DEG,
};
pub use map::{Dash, FrameLines, LayerStyle, LineStyle, Overlay, StandardLayer, STANDARD_LAYERS};

/// Rendering failures.
#[derive(Debug, Error)]
pub enum RenderError {
    /// No GPU adapter (or software fallback) is available.
    #[error("no GPU adapter available: {0}")]
    NoAdapter(#[from] wgpu::RequestAdapterError),
    /// The adapter refused to create a device.
    #[error("creating GPU device: {0}")]
    Device(#[from] wgpu::RequestDeviceError),
    /// The product cannot be rasterised.
    #[error(transparent)]
    Raster(#[from] RasterError),
    /// A map layer could not be read or projected.
    #[error(transparent)]
    Overlay(#[from] OverlayError),
    /// Width or height is zero or above the device limit.
    #[error("invalid frame size {width}×{height} (device limit {max})")]
    InvalidSize { width: u32, height: u32, max: u32 },
    /// A line style cannot be drawn (e.g. a non-positive dash length).
    #[error("invalid line style: {0}")]
    InvalidStyle(String),
    /// A [`PreparedSweep`] or [`PreparedSite`] from another [`Renderer`].
    #[error("prepared resource belongs to a different Renderer")]
    ForeignResource,
    /// The [`PreparedSite`] was projected around a different radar site.
    #[error("map prepared for site {site:?} does not match sweep from {sweep:?}")]
    SiteMismatch { site: [f64; 2], sweep: [f64; 2] },
    /// Reading the frame back from the GPU failed.
    #[error("reading back the frame: {0}")]
    Readback(String),
    /// PNG encoding failed.
    #[error("encoding PNG: {0}")]
    Png(#[from] png::EncodingError),
    /// Writing an animation failed (unsupported format, I/O, encoder).
    #[error("encoding animation: {0}")]
    Encode(String),
}

/// Which part of the sweep is shown: a zoom factor and the radar-relative
/// point at the centre of the frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    /// 1 = the whole range circle fits the shorter side.
    pub zoom: f32,
    /// The radar-relative point shown at the frame centre.
    pub center: Point,
}

impl Default for View {
    fn default() -> Self {
        View { zoom: 1.0, center: Point::default() }
    }
}

impl View {
    /// The km → pixel mapping for a `width × height` frame of a sweep whose
    /// range is `max_range_km`.
    pub fn geometry(&self, width: u32, height: u32, max_range_km: f32) -> Geometry {
        let px_per_km = Geometry::base_px_per_km(width, height, max_range_km) * self.zoom;
        Geometry {
            origin: PxPoint {
                x_px: width as f32 / 2.0 - self.center.x_km * px_per_km,
                y_px: height as f32 / 2.0 + self.center.y_km * px_per_km,
            },
            px_per_km,
            max_range_km,
        }
    }
}

/// How far a prepared map reaches and how much it is simplified.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapDetail {
    pub extent: MapExtent,
    /// Douglas–Peucker tolerance; 0 keeps every vertex.
    pub tolerance_km: f64,
}

impl MapDetail {
    /// The map for one view: out to the frame's farthest corner (plus 5 %),
    /// so the whole frame is covered and nothing off-frame is projected, at
    /// the coarsest [`DEFAULT_LOD_TOLERANCES_KM`] level that stays under half
    /// a pixel (the 0.25 km level at zoom 1 on 1024 px; full detail from
    /// 2 px/km).
    pub fn for_view(view: &View, width: u32, height: u32, max_range_km: f32) -> Self {
        let geometry = view.geometry(width, height, max_range_km);
        let corners = [[0.0, 0.0], [width as f32, 0.0], [0.0, height as f32], [width as f32, height as f32]];
        let farthest = corners
            .iter()
            .map(|&[x_px, y_px]| {
                let at = geometry.px_to_km(PxPoint { x_px, y_px });
                f64::from(at.x_km).hypot(f64::from(at.y_km))
            })
            .fold(0.0, f64::max);
        let px_per_km = f64::from(geometry.px_per_km);
        let tolerance_km = DEFAULT_LOD_TOLERANCES_KM
            .iter()
            .copied()
            .filter(|t| t * px_per_km <= 0.5)
            .fold(0.0, f64::max);
        let radius = (farthest * 1.05).max(f64::from(max_range_km));
        let extent = if radius >= MapExtent::Hemisphere.radius_km() {
            MapExtent::Hemisphere
        } else {
            MapExtent::Range(radius)
        };
        MapDetail { extent, tolerance_km }
    }
}

/// A framebuffer position, in pixels (x right, y down).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PxPoint {
    pub x_px: f32,
    pub y_px: f32,
}

/// Radar-relative kilometres ↔ framebuffer pixels (y down).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    /// The radar site.
    pub origin: PxPoint,
    /// Pixels per kilometre.
    pub px_per_km: f32,
    /// Range circle radius, km.
    pub max_range_km: f32,
}

impl Geometry {
    /// Pixels per km at zoom 1: the range circle touches the shorter side.
    pub(crate) fn base_px_per_km(width: u32, height: u32, max_range_km: f32) -> f32 {
        width.min(height) as f32 / 2.0 / max_range_km
    }

    /// Where a radar-relative point is in the frame.
    pub fn km_to_px(&self, at: Point) -> PxPoint {
        PxPoint { x_px: self.origin.x_px + at.x_km * self.px_per_km, y_px: self.origin.y_px - at.y_km * self.px_per_km }
    }

    /// The radar-relative point at a frame position.
    pub fn px_to_km(&self, at: PxPoint) -> Point {
        Point {
            x_km: (at.x_px - self.origin.x_px) / self.px_per_km,
            y_km: (self.origin.y_px - at.y_px) / self.px_per_km,
        }
    }

    /// Range circle radius, px.
    pub fn range_radius_px(&self) -> f32 {
        self.max_range_km * self.px_per_km
    }
}

/// Frame size, view, background and smoothing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameOptions {
    pub width: u32,
    pub height: u32,
    pub view: View,
    /// Straight-alpha RGBA cleared behind everything.
    pub background: [u8; 4],
    /// Colours each pixel from the value interpolated between the four
    /// nearest bins (see `radar.wgsl`). Frames that can't be smoothed
    /// ([`RadarRaster::smoothable`](darxen_core::radar::RadarRaster)) draw
    /// as measured.
    pub smooth: bool,
}

/// The app's background colour, `#101418`.
pub const DEFAULT_BACKGROUND: [u8; 4] = [0x10, 0x14, 0x18, 0xFF];

impl FrameOptions {
    /// A `width × height` frame of the whole sweep on the app's background.
    pub fn new(width: u32, height: u32) -> Self {
        FrameOptions { width, height, view: View::default(), background: DEFAULT_BACKGROUND, smooth: false }
    }

    /// Smoothed, or not.
    pub fn with_smooth(self, smooth: bool) -> Self {
        FrameOptions { smooth, ..self }
    }

    /// With `view` instead of the full-range view.
    pub fn with_view(self, view: View) -> Self {
        FrameOptions { view, ..self }
    }
}

/// Renders `product` with `overlays` on a new [`Renderer`] and returns
/// tightly packed straight-alpha RGBA8, `width × height × 4` bytes, top row
/// first. Create a [`Renderer`] directly to render several frames.
pub fn render_frame_rgba(
    width: u32,
    height: u32,
    product: &Level3Product,
    overlays: &[Overlay<'_>],
    view: &View,
) -> Result<Vec<u8>, RenderError> {
    let raster = RadarRaster::from_product(product)?;
    Renderer::new()?.render_rgba(&raster, overlays, &FrameOptions::new(width, height).with_view(*view))
}

/// [`render_frame_rgba`], encoded as a PNG file.
pub fn render_frame_png(
    width: u32,
    height: u32,
    product: &Level3Product,
    overlays: &[Overlay<'_>],
    view: &View,
) -> Result<Vec<u8>, RenderError> {
    let rgba = render_frame_rgba(width, height, product, overlays, view)?;
    encode_png(width, height, &rgba)
}

/// Encodes tightly packed RGBA8 as PNG.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, RenderError> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(rgba)?;
        writer.finish()?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_range_view_touches_the_shorter_side() {
        let g = View::default().geometry(800, 600, 460.0);
        assert_eq!(g.origin, PxPoint { x_px: 400.0, y_px: 300.0 });
        assert_eq!(g.range_radius_px(), 300.0);
        assert_eq!(g.km_to_px(Point { x_km: 0.0, y_km: 460.0 }), PxPoint { x_px: 400.0, y_px: 0.0 }, "north is up");
    }

    #[test]
    fn view_centres_the_requested_point() {
        let center = Point { x_km: 170.0, y_km: -200.0 };
        let view = View { zoom: 4.0, center };
        let g = view.geometry(600, 600, 460.0);
        let c = g.km_to_px(center);
        assert!((c.x_px - 300.0).abs() < 1e-3 && (c.y_px - 300.0).abs() < 1e-3, "{c:?}");
        let back = g.px_to_km(c);
        assert!((back.x_km - 170.0).abs() < 1e-3 && (back.y_km + 200.0).abs() < 1e-3);
        assert!((g.px_per_km - 4.0 * 300.0 / 460.0).abs() < 1e-5);
    }
}
