//! Writing rendered frames as an animation file.
//!
//! [`encoder_for`] picks an [`AnimationEncoder`] from the output's extension.
//! Only GIF exists today ([`GifEncoder`]); APNG, WebP or video can be added
//! behind the same trait.

use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{BufWriter, Write},
    path::Path,
    time::Duration,
};

use color_quant::NeuQuant;
use gif::{DisposalMethod, Frame, Repeat};

use darxen_core::radar::RadarRaster;

use crate::{FrameLines, FrameOptions, MapDetail, Overlay, PreparedSite, RenderError, Renderer};

/// Receives straight-alpha RGBA frames in display order.
pub trait AnimationEncoder {
    /// Appends a frame shown for `delay`.
    fn add_frame(&mut self, rgba: &[u8], delay: Duration) -> Result<(), RenderError>;
    /// Writes the end of the file.
    fn finish(self: Box<Self>) -> Result<(), RenderError>;
    /// Colours in the global palette, for formats that have one.
    fn palette_len(&self) -> Option<usize> {
        None
    }
}

/// Extensions [`encoder_for`] accepts.
pub const SUPPORTED_EXTENSIONS: &[&str] = &["gif"];

/// An encoder writing a `width × height` animation to `path`, chosen by its
/// extension. `palette_sample` holds a few representative frames (RGBA) for
/// formats with a global palette.
pub fn encoder_for(
    path: &Path,
    width: u32,
    height: u32,
    palette_sample: &[Vec<u8>],
) -> Result<Box<dyn AnimationEncoder>, RenderError> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("gif") => {
            let file = File::create(path)
                .map_err(|e| RenderError::Encode(format!("{}: {e}", path.display())))?;
            Ok(Box::new(GifEncoder::new(
                BufWriter::new(file),
                width,
                height,
                palette_sample,
            )?))
        }
        _ => Err(RenderError::Encode(format!(
            "{}: unsupported animation format (supported: {})",
            path.display(),
            SUPPORTED_EXTENSIONS
                .iter()
                .map(|e| format!(".{e}"))
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

/// Palette entry reserved for "unchanged since the previous frame".
const TRANSPARENT: u8 = 0;

/// NeuQuant sampling factor: 1 is slowest and best, 30 fastest.
const NEUQUANT_SAMPLE_FACTOR: i32 = 10;

/// Animated GIF with one global palette, no dithering, and frame
/// differencing, looping forever.
///
/// * **Palette**: index 0 is transparent; the other 255 entries are the
///   sample's exact colours when it has at most 255 of them (radar frames
///   usually do), otherwise a NeuQuant quantisation of the sample.
/// * **Mapping**: every pixel takes its nearest palette colour, cached per
///   RGB value. No dithering, so flat radar colours stay flat.
/// * **Differencing**: after the first frame, each frame covers only the
///   bounding box of pixels whose palette index changed, and pixels that kept
///   their index are transparent (disposal `Keep`), so the static map and
///   annotations are stored once.
pub struct GifEncoder<W: Write> {
    encoder: gif::Encoder<W>,
    width: u16,
    height: u16,
    palette: Vec<[u8; 3]>,
    lookup: HashMap<[u8; 3], u8>,
    previous: Option<Vec<u8>>,
}

impl<W: Write> GifEncoder<W> {
    pub fn new(
        writer: W,
        width: u32,
        height: u32,
        palette_sample: &[Vec<u8>],
    ) -> Result<Self, RenderError> {
        let size = |v: u32| u16::try_from(v).ok().filter(|&v| v > 0);
        let (Some(w), Some(h)) = (size(width), size(height)) else {
            return Err(RenderError::Encode(format!(
                "GIF frames must be 1–65535 px a side, got {width}×{height}"
            )));
        };
        let palette = build_palette(palette_sample);
        let mut flat = vec![0u8; 3]; // index 0: transparent
        flat.extend(palette.iter().flatten());
        let mut encoder = gif::Encoder::new(writer, w, h, &flat).map_err(encode_error)?;
        encoder.set_repeat(Repeat::Infinite).map_err(encode_error)?;
        Ok(Self {
            encoder,
            width: w,
            height: h,
            palette,
            lookup: HashMap::new(),
            previous: None,
        })
    }

    /// Palette entries in use, the transparent one included.
    pub fn palette_len(&self) -> usize {
        self.palette.len() + 1
    }

    /// Finishes the file and returns the writer.
    pub fn into_inner(self) -> Result<W, RenderError> {
        self.encoder.into_inner().map_err(encode_error)
    }

    fn index_of(&mut self, rgb: [u8; 3]) -> u8 {
        if let Some(&i) = self.lookup.get(&rgb) {
            return i;
        }
        let distance = |c: &[u8; 3]| -> i32 {
            (0..3)
                .map(|k| (i32::from(c[k]) - i32::from(rgb[k])).pow(2))
                .sum()
        };
        let nearest = (0..self.palette.len())
            .min_by_key(|&i| distance(&self.palette[i]))
            .unwrap_or(0);
        let index = nearest as u8 + 1;
        self.lookup.insert(rgb, index);
        index
    }
}

impl<W: Write> AnimationEncoder for GifEncoder<W> {
    fn add_frame(&mut self, rgba: &[u8], delay: Duration) -> Result<(), RenderError> {
        let (w, h) = (usize::from(self.width), usize::from(self.height));
        if rgba.len() != w * h * 4 {
            return Err(RenderError::Encode(format!(
                "frame has {} bytes, expected {}",
                rgba.len(),
                w * h * 4
            )));
        }
        let indices: Vec<u8> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|px| self.index_of([px[0], px[1], px[2]]))
            .collect();

        let mut frame = Frame {
            delay: gif_delay(delay),
            dispose: DisposalMethod::Keep,
            transparent: Some(TRANSPARENT),
            ..Frame::default()
        };
        match &self.previous {
            None => {
                (frame.width, frame.height) = (self.width, self.height);
                frame.buffer = indices.as_slice().into();
            }
            Some(previous) => {
                let changed = |i: usize| indices[i] != previous[i];
                let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
                for y in 0..h {
                    for x in 0..w {
                        if changed(y * w + x) {
                            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
                        }
                    }
                }
                if x0 >= x1 {
                    // Nothing changed: a 1 × 1 transparent frame keeps the delay.
                    (x0, y0, x1, y1) = (0, 0, 1, 1);
                }
                let mut buffer = Vec::with_capacity((x1 - x0) * (y1 - y0));
                for y in y0..y1 {
                    for x in x0..x1 {
                        let i = y * w + x;
                        buffer.push(if changed(i) { indices[i] } else { TRANSPARENT });
                    }
                }
                (frame.left, frame.top) = (x0 as u16, y0 as u16);
                (frame.width, frame.height) = ((x1 - x0) as u16, (y1 - y0) as u16);
                frame.buffer = buffer.into();
            }
        }
        self.encoder.write_frame(&frame).map_err(encode_error)?;
        self.previous = Some(indices);
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<(), RenderError> {
        let mut writer = self.into_inner()?;
        writer
            .flush()
            .map_err(|e| RenderError::Encode(e.to_string()))
    }

    fn palette_len(&self) -> Option<usize> {
        Some(GifEncoder::palette_len(self))
    }
}

/// Frames rendered for the palette before encoding starts.
pub const PALETTE_SAMPLE_FRAMES: usize = 8;

/// What [`render_animation`] wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimationReport {
    pub frames: usize,
    pub palette_len: Option<usize>,
}

/// Renders `count` frames to an animation at `output` (format by extension),
/// frame `i` shown for `delays[i]`.
///
/// Two passes keep memory bounded however long the loop is: first up to
/// [`PALETTE_SAMPLE_FRAMES`] frames spread over the loop (first and newest
/// included) are rendered for the palette, then every frame is rendered and
/// encoded in turn. `load(i)` decodes frame `i` (it is called again for
/// sampled frames), `frame_lines(i, raster)` gives lines for that frame
/// alone (its warning polygons), and `decorate(i, raster, rgba)` draws over
/// a rendered frame (annotations). The map is projected once for the view
/// ([`MapDetail::for_view`]), and again only when a frame's site, or the
/// detail its range calls for, differs.
#[allow(clippy::too_many_arguments)]
pub fn render_animation(
    renderer: &Renderer,
    output: &Path,
    count: usize,
    mut load: impl FnMut(usize) -> Result<RadarRaster, RenderError>,
    overlays: &[Overlay<'_>],
    options: &FrameOptions,
    delays: &[Duration],
    mut frame_lines: impl FnMut(usize, &RadarRaster) -> Vec<FrameLines>,
    mut decorate: impl FnMut(usize, &RadarRaster, &mut [u8]),
) -> Result<AnimationReport, RenderError> {
    if delays.len() != count {
        return Err(RenderError::Encode(format!(
            "{count} frames but {} delays",
            delays.len()
        )));
    }
    let mut site: Option<PreparedSite> = None;
    let mut render = |i: usize| -> Result<Vec<u8>, RenderError> {
        let _span = darxen_perf::span("render", "frame").with("index", i);
        let raster = load(i)?;
        let sweep = {
            let _span = darxen_perf::span("render", "prepare_sweep");
            renderer.prepare_sweep(&raster)
        };
        let detail = MapDetail::for_view(&options.view, options.width, options.height, raster.max_range_km);
        let reusable = site.as_ref().is_some_and(|s| s.matches(&sweep) && s.detail() == detail);
        if !overlays.is_empty() && !reusable {
            let _span = darxen_perf::span("render", "prepare_site");
            site = Some(renderer.prepare_site(raster.site_lat, raster.site_lon, detail, overlays)?);
        }
        let lines = frame_lines(i, &raster);
        let mut rgba = {
            let _span = darxen_perf::span("render", "gpu_render_readback");
            renderer.render_prepared_with_lines_rgba(&sweep, site.as_ref(), &lines, options)?
        };
        let _decorate = darxen_perf::span("render", "annotate");
        decorate(i, &raster, &mut rgba);
        Ok(rgba)
    };

    let sample = palette_sample_indices(count, PALETTE_SAMPLE_FRAMES)
        .into_iter()
        .map(&mut render)
        .collect::<Result<Vec<_>, _>>()?;
    let mut encoder = encoder_for(output, options.width, options.height, &sample)?;
    drop(sample);
    for (i, delay) in delays.iter().enumerate() {
        let rgba = render(i)?;
        let _span = darxen_perf::span("render", "encode_frame");
        encoder.add_frame(&rgba, *delay)?;
    }
    let palette_len = encoder.palette_len();
    encoder.finish()?;
    Ok(AnimationReport {
        frames: count,
        palette_len,
    })
}

/// Centiseconds, rounded, at least 2 (browsers stretch shorter delays).
fn gif_delay(delay: Duration) -> u16 {
    ((delay.as_millis() + 5) / 10).clamp(2, u128::from(u16::MAX)) as u16
}

/// Up to 255 colours for the sample frames (RGBA; alpha ignored).
fn build_palette(sample: &[Vec<u8>]) -> Vec<[u8; 3]> {
    let mut unique: HashSet<[u8; 3]> = HashSet::new();
    for frame in sample {
        for px in frame.as_chunks::<4>().0 {
            unique.insert([px[0], px[1], px[2]]);
            if unique.len() > 255 {
                return quantize(sample);
            }
        }
    }
    let mut colors: Vec<_> = unique.into_iter().collect();
    colors.sort_unstable();
    if colors.is_empty() {
        colors.push([0, 0, 0]);
    }
    colors
}

fn quantize(sample: &[Vec<u8>]) -> Vec<[u8; 3]> {
    let pixels: Vec<u8> = sample
        .iter()
        .flat_map(|frame| {
            frame
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|px| [px[0], px[1], px[2], 0xFF])
        })
        .collect();
    let quant = NeuQuant::new(NEUQUANT_SAMPLE_FACTOR, 255, &pixels);
    let mut colors: Vec<[u8; 3]> = quant.color_map_rgb().as_chunks::<3>().0.to_vec();
    colors.sort_unstable();
    colors.dedup();
    colors
}

/// Indices of up to `max` frames spread evenly over `count`, always
/// including the first and the last (newest).
pub fn palette_sample_indices(count: usize, max: usize) -> Vec<usize> {
    match (count, max) {
        (0, _) | (_, 0) => Vec::new(),
        (n, m) if n <= m => (0..n).collect(),
        (_, 1) => vec![count - 1],
        (n, m) => {
            let mut picks: Vec<usize> = (0..m)
                .map(|k| (k * (n - 1) + (m - 1) / 2) / (m - 1))
                .collect();
            picks.dedup();
            picks
        }
    }
}

fn encode_error(e: gif::EncodingError) -> RenderError {
    RenderError::Encode(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_round_to_centiseconds() {
        let ms = Duration::from_millis;
        assert_eq!(gif_delay(ms(250)), 25);
        assert_eq!(gif_delay(ms(1500)), 150);
        assert_eq!(gif_delay(ms(125)), 13);
        assert_eq!(gif_delay(ms(5)), 2, "browsers clamp tiny delays");
    }

    #[test]
    fn sample_spreads_and_keeps_ends() {
        assert_eq!(palette_sample_indices(3, 8), [0, 1, 2]);
        assert_eq!(
            palette_sample_indices(60, 8),
            [0, 8, 17, 25, 34, 42, 51, 59]
        );
        assert_eq!(palette_sample_indices(12, 1), [11]);
        assert!(palette_sample_indices(0, 8).is_empty());
    }

    #[test]
    fn many_colours_are_quantised_to_255() {
        let frame: Vec<u8> = (0..64 * 64)
            .flat_map(|i| {
                [
                    (i % 256) as u8,
                    (i / 16 % 256) as u8,
                    (i * 7 % 256) as u8,
                    255,
                ]
            })
            .collect();
        let palette = build_palette(&[frame]);
        assert!(
            palette.len() <= 255 && palette.len() > 100,
            "{}",
            palette.len()
        );
    }
}
