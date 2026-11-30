// Radar levels → screen. A port of app/shaders/radar.frag.
//
// The level texture is the RadarRaster's levels, R8Unorm:
// * polar (grid = 0): num_bins wide and num_radials tall, row i = azimuth
//   [i, i + 1) × 360° / num_radials clockwise from north;
// * grid (grid = 1): cols × rows square cells of cell_km, centred on the
//   radar, row 0 the northernmost. The cells are squares in the radar's
//   azimuthal-equidistant plane, which the RPG's grid matches to well within
//   a cell, so they are drawn without reprojection.
// The palette is 256 × 1 Rgba8Unorm, straight alpha, indexed by level. wgpu
// loads texels exactly, so no premultiplication workaround is needed (unlike
// dart:ui, which premultiplies image uploads).

struct View {
    origin: vec2<f32>,     // radar site, framebuffer px (y down)
    viewport: vec2<f32>,   // framebuffer size, px
    px_per_km: f32,        // after zoom
    max_range_km: f32,     // outer edge of the last bin (half the grid's width)
    num_radials: f32,
    num_bins: f32,
    grid: f32,             // 1 for a grid, 0 for a polar sweep
    cols: f32,
    rows: f32,
    cell_km: f32,
};

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var radial_texture: texture_2d<f32>;
@group(0) @binding(2) var palette_texture: texture_2d<f32>;

const TWO_PI: f32 = 6.283185307179586;

// One triangle covering the framebuffer; a scissor rect limits it to the
// visible part of the range circle.
@vertex
fn vs_fullscreen(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_radar(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    // frag.xy is the pixel centre, origin top-left: same as FlutterFragCoord().
    let d = frag.xy - view.origin;
    if view.grid > 0.5 {
        let east_km = d.x / view.px_per_km;
        let north_km = -d.y / view.px_per_km;
        let col = floor(east_km / view.cell_km + view.cols / 2.0);
        let row = floor(-north_km / view.cell_km + view.rows / 2.0);
        if col < 0.0 || row < 0.0 || col >= view.cols || row >= view.rows {
            discard;
        }
        let level = u32(round(textureLoad(radial_texture, vec2<u32>(u32(col), u32(row)), 0).r * 255.0));
        return textureLoad(palette_texture, vec2<u32>(level, 0u), 0);
    }
    let range_km = length(d) / view.px_per_km;
    if range_km >= view.max_range_km {
        discard;
    }

    // Meteorological azimuth: 0 = north (screen up), increasing clockwise.
    var theta = atan2(d.x, -d.y);
    if theta < 0.0 {
        theta += TWO_PI;
    }

    // Integer texel indices, clamped against float rounding at the edges.
    let rows = u32(view.num_radials);
    let bins = u32(view.num_bins);
    let row = min(u32(floor(theta / TWO_PI * view.num_radials)), rows - 1u);
    let bin = min(u32(floor(range_km / view.max_range_km * view.num_bins)), bins - 1u);

    let level = u32(round(textureLoad(radial_texture, vec2<u32>(bin, row), 0).r * 255.0));
    return textureLoad(palette_texture, vec2<u32>(level, 0u), 0);
}
