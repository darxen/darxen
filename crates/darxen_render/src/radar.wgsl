// Radar levels → screen. A port of app/shaders/radar.frag.
//
// The level texture is RadarRaster::level_texels, Rgba8Unorm: R the level,
// G its smoothing code (0 = not a value), B its kind (0 empty, 128 flag,
// 255 value).
// * polar (grid = 0): num_bins wide and num_radials tall, row i = azimuth
//   [i, i + 1) × 360° / num_radials clockwise from north;
// * grid (grid = 1): cols × rows square cells of cell_km, centred on the
//   radar, row 0 the northernmost. The cells are squares in the radar's
//   azimuthal-equidistant plane, which the RPG's grid matches to well within
//   a cell, so they are drawn without reprojection.
// The palette is 256 × 2 Rgba8Unorm, straight alpha: row 0 by level, row 1
// by smoothing code. wgpu loads texels exactly, so no premultiplication
// workaround is needed (unlike dart:ui, which premultiplies image uploads).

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
    smoothing: f32,        // 1: colour from the value interpolated between
                           // the four nearest texels
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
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

// The texel at (column, row): (level, code, kind) as 0–255.
fn texel_at(t: vec2<u32>) -> vec3<f32> {
    return round(textureLoad(radial_texture, t, 0).rgb * 255.0);
}

fn level_color(level: f32) -> vec4<f32> {
    return textureLoad(palette_texture, vec2<u32>(u32(level), 0u), 0);
}

fn code_color(code: f32) -> vec4<f32> {
    return textureLoad(palette_texture, vec2<u32>(u32(code), 1u), 0);
}

// The four texels around fractional texel position `f` (integers at texel
// centres; already clamped or wrapped by the caller through i0 / i1),
// blended by smoothing code. A flag nearest the pixel draws whole; a value
// reaches halfway to an empty neighbour.
fn smoothed(i0: vec2<u32>, i1: vec2<u32>, w: vec2<f32>) -> vec4<f32> {
    var t = array<vec3<f32>, 4>(
        texel_at(i0),
        texel_at(vec2<u32>(i1.x, i0.y)),
        texel_at(vec2<u32>(i0.x, i1.y)),
        texel_at(i1),
    );
    var weights = array<f32, 4>((1.0 - w.x) * (1.0 - w.y), w.x * (1.0 - w.y), (1.0 - w.x) * w.y, w.x * w.y);
    var coverage = 0.0;
    var wsum = 0.0;
    var csum = 0.0;
    for (var k = 0; k < 4; k++) {
        let value = select(0.0, 1.0, t[k].b > 191.0);
        coverage += select(0.0, weights[k], t[k].b > 64.0);
        wsum += weights[k] * value;
        csum += weights[k] * value * t[k].g;
    }
    let near = t[select(0u, 1u, w.x >= 0.5) + select(0u, 2u, w.y >= 0.5)];
    if near.b > 64.0 && near.b < 191.0 {
        return level_color(near.r);
    }
    if coverage >= 0.5 && wsum > 0.0 {
        return code_color(round(csum / wsum));
    }
    return vec4<f32>(0.0);
}

@fragment
fn fs_radar(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    // frag.xy is the pixel centre, origin top-left: same as FlutterFragCoord().
    let d = frag.xy - view.origin;
    let smoothing = view.smoothing > 0.5;
    if view.grid > 0.5 {
        let east_km = d.x / view.px_per_km;
        let north_km = -d.y / view.px_per_km;
        let fc = east_km / view.cell_km + view.cols / 2.0;
        let fr = -north_km / view.cell_km + view.rows / 2.0;
        let col = floor(fc);
        let row = floor(fr);
        if col < 0.0 || row < 0.0 || col >= view.cols || row >= view.rows {
            discard;
        }
        if smoothing {
            let last = vec2<f32>(view.cols - 1.0, view.rows - 1.0);
            let f = clamp(vec2<f32>(fc, fr) - 0.5, vec2<f32>(0.0), last);
            let i0 = floor(f);
            let i1 = min(i0 + 1.0, last);
            return smoothed(vec2<u32>(i0), vec2<u32>(i1), f - i0);
        }
        return level_color(texel_at(vec2<u32>(u32(col), u32(row))).r);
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

    if smoothing {
        // Bins clamp at the ends; rows wrap around north.
        let fb = clamp(range_km / view.max_range_km * view.num_bins - 0.5, 0.0, view.num_bins - 1.0);
        let fr = theta / TWO_PI * view.num_radials - 0.5;
        let b0 = floor(fb);
        let r0 = floor(fr);
        let n = view.num_radials;
        let i0 = vec2<u32>(u32(b0), u32((r0 + n) % n));
        let i1 = vec2<u32>(u32(min(b0 + 1.0, view.num_bins - 1.0)), u32((r0 + 1.0) % n));
        return smoothed(i0, i1, vec2<f32>(fb - b0, fr - r0));
    }

    // Integer texel indices, clamped against float rounding at the edges.
    let rows = u32(view.num_radials);
    let bins = u32(view.num_bins);
    let row = min(u32(floor(theta / TWO_PI * view.num_radials)), rows - 1u);
    let bin = min(u32(floor(range_km / view.max_range_km * view.num_bins)), bins - 1u);

    return level_color(texel_at(vec2<u32>(bin, row)).r);
}
