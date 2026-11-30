// Map overlay segments → screen-space quads of constant pixel width.
//
// Each instance is one km-space segment (x1, y1, x2, y2), x east, y north.
// The vertex shader applies the same km → px mapping as the radar shader and
// extrudes six vertices (two triangles) around it, so widths stay constant at
// any zoom. Anti-aliasing comes from the MSAA target.

struct View {
    origin: vec2<f32>,
    viewport: vec2<f32>,
    px_per_km: f32,
    max_range_km: f32,
    num_radials: f32,
    num_bins: f32,
    grid: f32,
    cols: f32,
    rows: f32,
    cell_km: f32,
};

struct LineStyle {
    color: vec4<f32>,      // straight alpha
    half_width_px: f32,
    cap_px: f32,           // extension past each end (square caps), px
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> view: View;
@group(1) @binding(0) var<uniform> style: LineStyle;

@vertex
fn vs_line(@builtin(vertex_index) vi: u32, @location(0) seg: vec4<f32>) -> @builtin(position) vec4<f32> {
    let a = view.origin + vec2<f32>(seg.x, -seg.y) * view.px_per_km;
    let b = view.origin + vec2<f32>(seg.z, -seg.w) * view.px_per_km;
    let len = length(b - a);
    var dir = vec2<f32>(1.0, 0.0);
    if len > 1e-6 {
        dir = (b - a) / len;
    }
    let normal = vec2<f32>(-dir.y, dir.x);

    // Quad corners: (end, side) for two triangles.
    var ends = array<f32, 6>(0.0, 1.0, 0.0, 0.0, 1.0, 1.0);
    var sides = array<f32, 6>(-1.0, -1.0, 1.0, 1.0, -1.0, 1.0);
    let t = ends[vi];
    let along = select(-style.cap_px, style.cap_px, t > 0.5);
    let p = mix(a, b, t) + dir * along + normal * sides[vi] * style.half_width_px;

    let ndc = vec2<f32>(p.x / view.viewport.x * 2.0 - 1.0, 1.0 - p.y / view.viewport.y * 2.0);
    return vec4<f32>(ndc, 0.0, 1.0);
}

@fragment
fn fs_line() -> @location(0) vec4<f32> {
    // The map is not clipped to the range circle: it fills the frame, as in
    // the app (the CLI culls it to the frame when preparing the site).
    return style.color;
}
