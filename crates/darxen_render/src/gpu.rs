//! The `wgpu` device, pipelines, prepared sweeps and sites, and per-frame
//! encoding.
//!
//! Work is split by how often it changes:
//!
//! * [`Renderer`]: device, pipelines, the view uniform, and the framebuffer
//!   and readback buffer (rebuilt only when the frame size changes);
//! * [`PreparedSweep`]: one sweep's radial and palette textures;
//! * [`PreparedSite`]: map layers projected around one radar site, solid
//!   layers uploaded once and dashed layers cached per zoom octave;
//! * per frame: one uniform write, one render pass and the readback.

use std::{
    collections::VecDeque,
    sync::{
        atomic::{AtomicU64, AtomicUsize, Ordering},
        Mutex, MutexGuard, PoisonError,
    },
};

use bytemuck::{Pod, Zeroable};
use darxen_core::{
    overlay::RadarProjection,
    radar::{RadarRaster, SweepGeometry},
};
use wgpu::util::DeviceExt;

use crate::{map::dash_segments, Dash, PxPoint, FrameLines, FrameOptions, Geometry, MapDetail, Overlay, RenderError};

/// Framebuffer format: plain (non-sRGB) RGBA8, so palette bytes come out
/// unchanged, matching the Flutter renderer.
const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const SAMPLES: u32 = 4;

/// How far apart two sites may be and still share a [`PreparedSite`]: the
/// same tolerance as the app's `SiteMapResource`.
pub const SITE_TOLERANCE_DEG: f64 = 1e-4;

/// Coarsest and finest zoom octaves that get their own dash lengths, as in the
/// app's `ProjectedOverlay`. Within an octave dashes are 1–2× nominal length.
pub const MIN_DASH_OCTAVE: i32 = -1;
/// See [`MIN_DASH_OCTAVE`].
pub const MAX_DASH_OCTAVE: i32 = 6;
/// Dashed geometry kept per [`PreparedSite`]: zooming back and forth across
/// one octave boundary does not re-dash.
pub const MAX_CACHED_DASH_OCTAVES: usize = 2;


/// The dash octave for `zoom`: `floor(log2(zoom))`, clamped to
/// [`MIN_DASH_OCTAVE`]..=[`MAX_DASH_OCTAVE`].
pub fn dash_octave(zoom: f32) -> i32 {
    let octave = zoom.log2().floor();
    if octave.is_nan() { 0 } else { octave.clamp(MIN_DASH_OCTAVE as f32, MAX_DASH_OCTAVE as f32) as i32 }
}

static NEXT_RENDERER_ID: AtomicU64 = AtomicU64::new(1);

/// `View` in the WGSL shaders.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct ViewUniform {
    origin: [f32; 2],
    viewport: [f32; 2],
    px_per_km: f32,
    max_range_km: f32,
    num_radials: f32,
    num_bins: f32,
    /// 1 for a grid, 0 for a polar sweep.
    grid: f32,
    cols: f32,
    rows: f32,
    cell_km: f32,
    /// 1 to draw smoothed (the frame can be and the options ask).
    smooth: f32,
    _pad: [f32; 3],
}

impl ViewUniform {
    /// The uniform for `sweep` drawn with `geometry`.
    fn new(geometry: &Geometry, width: u32, height: u32, sweep: &PreparedSweep, smooth: bool) -> Self {
        let mut view = ViewUniform {
            origin: [geometry.origin.x_px, geometry.origin.y_px],
            viewport: [width as f32, height as f32],
            px_per_km: geometry.px_per_km,
            max_range_km: sweep.max_range_km,
            smooth: if smooth && sweep.smoothable { 1.0 } else { 0.0 },
            ..Zeroable::zeroed()
        };
        match sweep.geometry {
            SweepGeometry::Polar { num_radials, num_bins, .. } => {
                view.num_radials = num_radials as f32;
                view.num_bins = num_bins as f32;
            }
            SweepGeometry::Grid { cols, rows, cell_km } => {
                view.grid = 1.0;
                view.cols = cols as f32;
                view.rows = rows as f32;
                view.cell_km = cell_km;
            }
        }
        view
    }
}

/// Rejects dash lengths and casing widths the shader can't draw.
fn check_style(style: &crate::LineStyle) -> Result<(), RenderError> {
    if let Some(Dash { on_px: on, off_px: off }) = style.dash
        && !(on.is_finite() && off.is_finite() && on > 0.0 && off > 0.0)
    {
        return Err(RenderError::InvalidStyle(format!("dash lengths must be positive, got {on}/{off}")));
    }
    if let Some(width) = style.casing.map(|c| c.width_px)
        && !(width.is_finite() && width >= 0.0)
    {
        return Err(RenderError::InvalidStyle(format!("casing width must be non-negative, got {width}")));
    }
    Ok(())
}

/// `LineStyle` in `lines.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct LineUniform {
    color: [f32; 4],
    half_width_px: f32,
    cap_px: f32,
    _pad: [f32; 2],
}

/// A GPU device with the radar and line pipelines, reusable across frames.
///
/// Methods take `&self`; the cached framebuffer sits behind a mutex, so
/// concurrent renders on one `Renderer` run one after another.
pub struct Renderer {
    id: u64,
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter_info: wgpu::AdapterInfo,
    radar_layout: wgpu::BindGroupLayout,
    line_style_layout: wgpu::BindGroupLayout,
    radar_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    /// The `View` uniform, rewritten each frame. Lives as long as the
    /// renderer because every [`PreparedSweep`]'s bind group refers to it.
    view_buffer: wgpu::Buffer,
    view_group: wgpu::BindGroup,
    /// Framebuffer and readback for the last frame size.
    targets: Mutex<Option<FrameTargets>>,
}

/// Render targets and readback buffer for one frame size.
struct FrameTargets {
    width: u32,
    height: u32,
    /// Bytes per readback row, padded to `COPY_BYTES_PER_ROW_ALIGNMENT`.
    padded_row: u32,
    msaa_view: wgpu::TextureView,
    resolved: wgpu::Texture,
    resolved_view: wgpu::TextureView,
    readback: wgpu::Buffer,
}

impl Renderer {
    /// Opens the default GPU without a window. Honours the usual `WGPU_*`
    /// environment variables (e.g. `WGPU_BACKEND`, `WGPU_ADAPTER_NAME`).
    pub fn new() -> Result<Self, RenderError> {
        pollster::block_on(Self::new_async())
    }

    async fn new_async() -> Result<Self, RenderError> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                ..Default::default()
            })
            .await?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("darxen_render"),
                required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await?;

        let blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let targets = [Some(wgpu::ColorTargetState {
            format: TARGET_FORMAT,
            blend: Some(blend),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let multisample = wgpu::MultisampleState { count: SAMPLES, ..Default::default() };

        let uniform_entry = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;

        // Radar: view + radial texture + palette.
        let radar_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("radar"),
            entries: &[uniform_entry(0, both), texture_entry(1), texture_entry(2)],
        });
        let radar_shader = device.create_shader_module(wgpu::include_wgsl!("radar.wgsl"));
        let radar_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("radar"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("radar"),
                bind_group_layouts: &[Some(&radar_layout)],
                immediate_size: 0,
            })),
            vertex: wgpu::VertexState {
                module: &radar_shader,
                entry_point: Some("vs_fullscreen"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample,
            fragment: Some(wgpu::FragmentState {
                module: &radar_shader,
                entry_point: Some("fs_radar"),
                compilation_options: Default::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        });

        // Lines: view (group 0) + per-layer style (group 1); one instance per segment.
        let view_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("view"),
            entries: &[uniform_entry(0, both)],
        });
        let line_style_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("line style"),
            entries: &[uniform_entry(0, both)],
        });
        let line_shader = device.create_shader_module(wgpu::include_wgsl!("lines.wgsl"));
        let line_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("lines"),
            layout: Some(&device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("lines"),
                bind_group_layouts: &[Some(&view_layout), Some(&line_style_layout)],
                immediate_size: 0,
            })),
            vertex: wgpu::VertexState {
                module: &line_shader,
                entry_point: Some("vs_line"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 16,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x4],
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample,
            fragment: Some(wgpu::FragmentState {
                module: &line_shader,
                entry_point: Some("fs_line"),
                compilation_options: Default::default(),
                targets: &targets,
            }),
            multiview_mask: None,
            cache: None,
        });

        let view_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("view"),
            size: std::mem::size_of::<ViewUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("view"),
            layout: &view_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: view_buffer.as_entire_binding() }],
        });

        Ok(Renderer {
            id: NEXT_RENDERER_ID.fetch_add(1, Ordering::Relaxed),
            adapter_info: adapter.get_info(),
            device,
            queue,
            radar_layout,
            line_style_layout,
            radar_pipeline,
            line_pipeline,
            view_buffer,
            view_group,
            targets: Mutex::new(None),
        })
    }

    /// The GPU in use.
    pub fn adapter_info(&self) -> &wgpu::AdapterInfo {
        &self.adapter_info
    }

    /// Uploads `raster`'s level and palette textures for rendering any
    /// number of frames with [`Renderer::render_prepared_rgba`].
    pub fn prepare_sweep(&self, raster: &RadarRaster) -> PreparedSweep {
        let (width, height) = raster.geometry.texture_size();
        let radials = self
            .texture("radials", width, height, wgpu::TextureFormat::Rgba8Unorm, &raster.level_texels())
            .create_view(&Default::default());
        // Row 0 by level, row 1 by smoothing code.
        let palettes = [raster.palette_rgba.as_slice(), &raster.code_palette_rgba].concat();
        let palette = self
            .texture("palette", 256, 2, wgpu::TextureFormat::Rgba8Unorm, &palettes)
            .create_view(&Default::default());
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("radar"),
            layout: &self.radar_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.view_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&radials) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&palette) },
            ],
        });
        PreparedSweep {
            renderer_id: self.id,
            site_lat: raster.site_lat,
            site_lon: raster.site_lon,
            max_range_km: raster.max_range_km,
            geometry: raster.geometry,
            smoothable: raster.smoothable,
            radials,
            palette,
            bind_group,
        }
    }

    /// Projects `overlays` around a radar site once, for every sweep from
    /// that site (see [`PreparedSite::matches`]).
    ///
    /// Solid layers are uploaded now. Dashed layers keep their km geometry
    /// and are dashed and uploaded on first use at each zoom octave.
    ///
    /// `detail` sets how far the map reaches and how much it is simplified;
    /// [`MapDetail::for_view`] fits both to one view.
    pub fn prepare_site(
        &self,
        site_lat: f64,
        site_lon: f64,
        detail: MapDetail,
        overlays: &[Overlay<'_>],
    ) -> Result<PreparedSite, RenderError> {
        let projection = RadarProjection::new(site_lat, site_lon, detail.extent)?;
        let mut layers = Vec::with_capacity(overlays.len());
        for overlay in overlays {
            let style = overlay.style;
            check_style(&style)?;
            let coords = match detail.tolerance_km {
                0.0 => overlay.layer.project(&projection).coords,
                tolerance => overlay.layer.project_lod(&projection, &[tolerance]).remove(0).coords,
            };
            if coords.is_empty() {
                continue; // nothing of this layer within range
            }
            let geometry = match style.dash {
                Some(dash) => LayerGeometry::Dashed { km: coords, dash },
                None => LayerGeometry::Solid(self.segments(&coords).expect("checked non-empty")),
            };
            layers.push(SiteLayer {
                casing: style.casing.map(|c| self.casing_style(style, c.color, c.width_px)),
                style: self.line_style(style),
                geometry,
            });
        }
        Ok(PreparedSite {
            renderer_id: self.id,
            site_lat,
            site_lon,
            detail,
            layers,
            dashed: Mutex::new(VecDeque::new()),
            dash_builds: AtomicUsize::new(0),
        })
    }

    /// Renders one frame and returns tightly packed straight-alpha RGBA8,
    /// `width × height × 4` bytes, top row first.
    ///
    /// Uploads `raster` and projects `overlays` for this frame only; to
    /// render several frames, prepare them once with
    /// [`Renderer::prepare_sweep`] and [`Renderer::prepare_site`] and call
    /// [`Renderer::render_prepared_rgba`].
    pub fn render_rgba(
        &self,
        raster: &RadarRaster,
        overlays: &[Overlay<'_>],
        options: &FrameOptions,
    ) -> Result<Vec<u8>, RenderError> {
        self.check_size(options.width, options.height)?;
        let sweep = self.prepare_sweep(raster);
        let site = match overlays {
            [] => None,
            _ => {
                let detail = MapDetail::for_view(&options.view, options.width, options.height, raster.max_range_km);
                Some(self.prepare_site(raster.site_lat, raster.site_lon, detail, overlays)?)
            }
        };
        self.render_prepared_rgba(&sweep, site.as_ref(), options)
    }

    /// Renders `sweep` under `site`'s map layers. Returns tightly packed
    /// straight-alpha RGBA8, `width × height × 4` bytes, top row first.
    ///
    /// Per frame this writes one uniform and encodes one pass; the frame
    /// buffers are reallocated only when the size changes, and dashed layers
    /// are re-dashed only on a new zoom octave or base scale.
    pub fn render_prepared_rgba(
        &self,
        sweep: &PreparedSweep,
        site: Option<&PreparedSite>,
        options: &FrameOptions,
    ) -> Result<Vec<u8>, RenderError> {
        self.render_prepared_with_lines_rgba(sweep, site, &[], options)
    }

    /// [`render_prepared_rgba`](Self::render_prepared_rgba), with `lines`
    /// for this frame alone (warning polygons) drawn over the map layers,
    /// in order. They are uploaded for this call only.
    pub fn render_prepared_with_lines_rgba(
        &self,
        sweep: &PreparedSweep,
        site: Option<&PreparedSite>,
        lines: &[FrameLines],
        options: &FrameOptions,
    ) -> Result<Vec<u8>, RenderError> {
        if sweep.renderer_id != self.id || site.is_some_and(|s| s.renderer_id != self.id) {
            return Err(RenderError::ForeignResource);
        }
        if let Some(site) = site
            && !site.matches(sweep)
        {
            return Err(RenderError::SiteMismatch {
                site: [site.site_lat, site.site_lon],
                sweep: [sweep.site_lat, sweep.site_lon],
            });
        }
        let (width, height) = (options.width, options.height);
        self.check_size(width, height)?;
        let geometry = options.view.geometry(width, height, sweep.max_range_km);
        self.queue.write_buffer(
            &self.view_buffer,
            0,
            bytemuck::bytes_of(&ViewUniform::new(&geometry, width, height, sweep, options.smooth)),
        );
        // Held for the frame: the pass draws from the cached dashed buffers.
        let mut dash_cache = site.filter(|s| s.has_dashed()).map(|s| s.lock_dashed());
        let dashed = match (site, dash_cache.as_deref_mut()) {
            (Some(site), Some(cache)) => Some(self.dashed_set(
                site,
                cache,
                DashKey {
                    octave: dash_octave(options.view.zoom),
                    base_px_per_km_bits: Geometry::base_px_per_km(width, height, sweep.max_range_km).to_bits(),
                },
            )),
            _ => None,
        };

        // This frame's own lines: each casing (if any), then its line.
        let mut frame_lines = Vec::with_capacity(lines.len());
        for l in lines {
            check_style(&l.style)?;
            let Some(segments) = self.segments(&l.segments_km) else { continue };
            let casing = l.style.casing.map(|c| self.casing_style(l.style, c.color, c.width_px));
            frame_lines.push((casing, self.line_style(l.style), segments));
        }

        let mut targets = self.lock_targets();
        let targets = match &mut *targets {
            Some(t) if t.width == width && t.height == height => t,
            slot => slot.insert(self.frame_targets(width, height)),
        };

        // -- Encode -------------------------------------------------------------
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let [r, g, b, a] = options.background.map(|c| f64::from(c) / 255.0);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("frame"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.msaa_view,
                    depth_slice: None,
                    resolve_target: Some(&targets.resolved_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                ..Default::default()
            });

            // Radar: only the visible part of the range circle is rasterised.
            if let Some([x, y, w, h]) = geometry.range_scissor(width, height) {
                pass.set_scissor_rect(x, y, w, h);
                pass.set_pipeline(&self.radar_pipeline);
                pass.set_bind_group(0, &sweep.bind_group, &[]);
                pass.draw(0..3, 0..1);
                pass.set_scissor_rect(0, 0, width, height);
            }

            if let Some(site) = site {
                pass.set_pipeline(&self.line_pipeline);
                pass.set_bind_group(0, &self.view_group, &[]);
                for (i, layer) in site.layers.iter().enumerate() {
                    let segments = match &layer.geometry {
                        LayerGeometry::Solid(segments) => Some(segments),
                        LayerGeometry::Dashed { .. } => dashed.and_then(|d| d.layers[i].as_ref()),
                    };
                    if let Some(segments) = segments {
                        pass.set_vertex_buffer(0, segments.buffer.slice(..));
                        // The casing first, wider, then the line over it.
                        for style in layer.casing.iter().chain([&layer.style]) {
                            pass.set_bind_group(1, style, &[]);
                            pass.draw(0..6, 0..segments.count);
                        }
                    }
                }
            }

            if !frame_lines.is_empty() {
                pass.set_pipeline(&self.line_pipeline);
                pass.set_bind_group(0, &self.view_group, &[]);
                for (casing, style, segments) in &frame_lines {
                    pass.set_vertex_buffer(0, segments.buffer.slice(..));
                    for style in casing.iter().chain([style]) {
                        pass.set_bind_group(1, style, &[]);
                        pass.draw(0..6, 0..segments.count);
                    }
                }
            }
        }

        // -- Read back ----------------------------------------------------------
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &targets.resolved,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &targets.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(targets.padded_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        self.queue.submit([encoder.finish()]);

        let (tx, rx) = std::sync::mpsc::channel();
        targets.readback.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ = tx.send(result);
        });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| RenderError::Readback(e.to_string()))?;
        rx.recv()
            .map_err(|e| RenderError::Readback(e.to_string()))?
            .map_err(|e| RenderError::Readback(e.to_string()))?;

        let unpadded = (width * 4) as usize;
        let mut rgba = Vec::with_capacity(unpadded * height as usize);
        let copied = targets.readback.get_mapped_range(..).map(|mapped| {
            for row in mapped.chunks_exact(targets.padded_row as usize) {
                rgba.extend_from_slice(&row[..unpadded]);
            }
        });
        targets.readback.unmap();
        copied.map_err(|e| RenderError::Readback(e.to_string()))?;
        Ok(rgba)
    }

    fn check_size(&self, width: u32, height: u32) -> Result<(), RenderError> {
        let max = self.device.limits().max_texture_dimension_2d;
        if width == 0 || height == 0 || width > max || height > max {
            return Err(RenderError::InvalidSize { width, height, max });
        }
        Ok(())
    }

    /// The cached frame targets. A panic mid-frame poisons the lock and may
    /// leave the readback buffer mapped, so the targets are dropped then.
    fn lock_targets(&self) -> MutexGuard<'_, Option<FrameTargets>> {
        self.targets.lock().unwrap_or_else(|poisoned| {
            let mut targets = poisoned.into_inner();
            *targets = None;
            targets
        })
    }

    fn frame_targets(&self, width: u32, height: u32) -> FrameTargets {
        let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let target = |label, samples, usage| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format: TARGET_FORMAT,
                usage,
                view_formats: &[],
            })
        };
        let msaa = target("msaa", SAMPLES, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let resolved = target(
            "resolved",
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let padded_row =
            (width * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        FrameTargets {
            width,
            height,
            padded_row,
            msaa_view: msaa.create_view(&Default::default()),
            resolved_view: resolved.create_view(&Default::default()),
            resolved,
            readback: self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("readback"),
                size: u64::from(padded_row) * u64::from(height),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
        }
    }

    fn texture(
        &self,
        label: &str,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        data: &[u8],
    ) -> wgpu::Texture {
        self.device.create_texture_with_data(
            &self.queue,
            &wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            data,
        )
    }

    /// km-space segments as an instance buffer; `None` when there are none.
    fn segments(&self, coords: &[f32]) -> Option<Segments> {
        let count = (coords.len() / 4) as u32;
        (count > 0).then(|| Segments {
            buffer: self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("segments"),
                contents: bytemuck::cast_slice(&coords[..count as usize * 4]),
                usage: wgpu::BufferUsages::VERTEX,
            }),
            count,
        })
    }

    fn line_style(&self, style: crate::LineStyle) -> wgpu::BindGroup {
        self.line_bind_group(style.color, style.width_px / 2.0, style.dash.is_some())
    }

    /// `style`'s casing: `width_px` wider on each side, in `color`.
    fn casing_style(&self, style: crate::LineStyle, color: [u8; 4], width_px: f32) -> wgpu::BindGroup {
        self.line_bind_group(color, style.width_px / 2.0 + width_px, style.dash.is_some())
    }

    fn line_bind_group(&self, color: [u8; 4], half_width_px: f32, dashed: bool) -> wgpu::BindGroup {
        let [r, g, b, a] = color.map(|c| f32::from(c) / 255.0);
        let uniform = LineUniform {
            color: [r, g, b, a],
            half_width_px,
            // Square caps fill joints on solid polylines; dashes stay crisp.
            cap_px: if dashed { 0.0 } else { half_width_px },
            _pad: [0.0; 2],
        };
        let buffer = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("line style"),
            contents: bytemuck::bytes_of(&uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("line style"),
            layout: &self.line_style_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }],
        })
    }

    /// `site`'s dashed layers at `key`'s scale: cached, or dashed and
    /// uploaded now, evicting the least recently used scale.
    fn dashed_set<'c>(
        &self,
        site: &PreparedSite,
        cache: &'c mut VecDeque<DashedSet>,
        key: DashKey,
    ) -> &'c DashedSet {
        if let Some(i) = cache.iter().position(|set| set.key == key) {
            let set = cache.remove(i).expect("index from position");
            cache.push_back(set);
            return cache.back().expect("just pushed");
        }
        let px_per_km = f32::from_bits(key.base_px_per_km_bits) * 2f32.powi(key.octave);
        let layers = site
            .layers
            .iter()
            .map(|layer| match &layer.geometry {
                LayerGeometry::Dashed { km, dash: Dash { on_px: on, off_px: off } } => {
                    self.segments(&dash_segments(km, on / px_per_km, off / px_per_km))
                }
                LayerGeometry::Solid(_) => None,
            })
            .collect();
        site.dash_builds.fetch_add(1, Ordering::Relaxed);
        cache.push_back(DashedSet { key, layers });
        while cache.len() > MAX_CACHED_DASH_OCTAVES {
            cache.pop_front();
        }
        cache.back().expect("just pushed")
    }
}

/// A frame's level texture ([`RadarRaster::level_texels`] as `Rgba8Unorm`,
/// [`SweepGeometry::texture_size`]) and palette (`256 × 2` `Rgba8Unorm`: by
/// level, then by smoothing code), uploaded by [`Renderer::prepare_sweep`].
/// Only usable with that renderer.
pub struct PreparedSweep {
    renderer_id: u64,
    site_lat: f64,
    site_lon: f64,
    max_range_km: f32,
    geometry: SweepGeometry,
    smoothable: bool,
    radials: wgpu::TextureView,
    palette: wgpu::TextureView,
    /// View uniform + both textures, for the radar pipeline.
    bind_group: wgpu::BindGroup,
}

impl PreparedSweep {
    /// Radar site latitude, degrees.
    pub fn site_lat(&self) -> f64 {
        self.site_lat
    }

    /// Radar site longitude, degrees.
    pub fn site_lon(&self) -> f64 {
        self.site_lon
    }

    /// Outer edge of the last range bin (half a grid's width), km.
    pub fn max_range_km(&self) -> f32 {
        self.max_range_km
    }

    /// How the level texture lies on the ground.
    pub fn geometry(&self) -> SweepGeometry {
        self.geometry
    }

    /// The `Rgba8Unorm` level texture: level, smoothing code, kind.
    pub fn radial_texture(&self) -> &wgpu::TextureView {
        &self.radials
    }

    /// The `256 × 2` palette texture: by level, then by smoothing code.
    pub fn palette_texture(&self) -> &wgpu::TextureView {
        &self.palette
    }
}

/// Map layers projected around one radar site by [`Renderer::prepare_site`],
/// shared by every sweep from that site. Only usable with that renderer.
pub struct PreparedSite {
    renderer_id: u64,
    site_lat: f64,
    site_lon: f64,
    detail: MapDetail,
    /// Non-empty layers, bottom to top.
    layers: Vec<SiteLayer>,
    /// Dashed layers at recently used scales, least recently used first.
    dashed: Mutex<VecDeque<DashedSet>>,
    dash_builds: AtomicUsize,
}

impl PreparedSite {
    /// Whether `sweep` is from this site (within [`SITE_TOLERANCE_DEG`]), so
    /// this site's layers line up with it. The map does not depend on the
    /// sweep's range, so products of any range share it.
    pub fn matches(&self, sweep: &PreparedSweep) -> bool {
        (self.site_lat - sweep.site_lat).abs() <= SITE_TOLERANCE_DEG
            && (self.site_lon - sweep.site_lon).abs() <= SITE_TOLERANCE_DEG
    }

    /// Radar site latitude, degrees.
    pub fn site_lat(&self) -> f64 {
        self.site_lat
    }

    /// Radar site longitude, degrees.
    pub fn site_lon(&self) -> f64 {
        self.site_lon
    }

    /// How far the map reaches and how much it was simplified.
    pub fn detail(&self) -> MapDetail {
        self.detail
    }

    /// Layers with at least one segment in range.
    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }

    /// Dash octaves with uploaded geometry, least recently used first.
    pub fn cached_dash_octaves(&self) -> Vec<i32> {
        self.lock_dashed().iter().map(|set| set.key.octave).collect()
    }

    /// How many times dashed layers have been dashed and uploaded.
    pub fn dash_builds(&self) -> usize {
        self.dash_builds.load(Ordering::Relaxed)
    }

    /// A panic while dashing leaves the cache consistent (entries are only
    /// pushed whole), so a poisoned lock is safe to reuse.
    fn lock_dashed(&self) -> MutexGuard<'_, VecDeque<DashedSet>> {
        self.dashed.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn has_dashed(&self) -> bool {
        self.layers.iter().any(|l| matches!(l.geometry, LayerGeometry::Dashed { .. }))
    }
}

struct SiteLayer {
    style: wgpu::BindGroup,
    /// Drawn under `style`, from the same segments.
    casing: Option<wgpu::BindGroup>,
    geometry: LayerGeometry,
}

enum LayerGeometry {
    /// Uploaded once; drawn as is at every zoom.
    Solid(Segments),
    /// Projected km segments, dashed per [`DashKey`].
    Dashed { km: Vec<f32>, dash: Dash },
}

struct Segments {
    buffer: wgpu::Buffer,
    count: u32,
}

/// Dash lengths depend on px/km = base × 2^octave. The base scale (frame
/// size over range) is compared bit for bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DashKey {
    octave: i32,
    base_px_per_km_bits: u32,
}

/// A site's dashed layers at one scale; `layers[i]` is `Some` for
/// `PreparedSite::layers[i]` when that layer is dashed and non-empty.
struct DashedSet {
    key: DashKey,
    layers: Vec<Option<Segments>>,
}

impl Geometry {
    /// The frame's intersection with the range circle's bounding box, as a
    /// scissor rect `[x, y, w, h]`; `None` when the circle is off screen.
    fn range_scissor(&self, width: u32, height: u32) -> Option<[u32; 4]> {
        let r = self.range_radius_px();
        let PxPoint { x_px: cx, y_px: cy } = self.origin;
        let x0 = (cx - r).floor().clamp(0.0, width as f32) as u32;
        let y0 = (cy - r).floor().clamp(0.0, height as f32) as u32;
        let x1 = (cx + r).ceil().clamp(0.0, width as f32) as u32;
        let y1 = (cy + r).ceil().clamp(0.0, height as f32) as u32;
        (x1 > x0 && y1 > y0).then_some([x0, y0, x1 - x0, y1 - y0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::View;
    use darxen_core::storms::Point;

    #[test]
    fn scissor_covers_the_visible_range_circle_only() {
        let full = View::default().geometry(800, 600, 460.0);
        assert_eq!(full.range_scissor(800, 600), Some([100, 0, 600, 600]));
        let off = View { zoom: 1.0, center: Point { x_km: 5000.0, y_km: 0.0 } }.geometry(800, 600, 460.0);
        assert_eq!(off.range_scissor(800, 600), None);
        let zoomed = View { zoom: 10.0, center: Point::default() }.geometry(800, 600, 460.0);
        assert_eq!(zoomed.range_scissor(800, 600), Some([0, 0, 800, 600]));
    }

    #[test]
    fn dash_octaves_follow_the_app() {
        let octaves: Vec<_> = [0.1, 0.5, 0.99, 1.0, 1.5, 2.0, 3.9, 64.0, 1000.0, 0.0, f32::NAN]
            .into_iter()
            .map(dash_octave)
            .collect();
        assert_eq!(octaves, [-1, -1, -1, 0, 0, 1, 1, 6, 6, -1, 0]);
    }
}
