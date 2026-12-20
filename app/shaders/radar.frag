#version 460 core

#include <flutter/runtime_effect.glsl>

precision highp float;

// View (set every paint from RadarGeometry; shared with OverlayPainter).
uniform vec2 u_origin;         // radar site in canvas px, after pan/zoom
uniform float u_px_per_km;     // canvas px per km, after zoom
uniform float u_max_range_km;  // outer edge of the last bin (half a grid's width)

// Data (set once per frame).
uniform float u_num_radials;   // polar: azimuth rows in u_radial_texture (360 or 720)
uniform float u_num_bins;      // polar: range bins in u_radial_texture
uniform float u_grid;          // 1 for a whole-volume grid, 0 for a polar sweep
uniform float u_cols;          // grid: columns, west to east
uniform float u_rows;          // grid: rows, north to south
uniform float u_cell_km;       // grid: the side of one cell
uniform float u_smooth;        // 1: colour from the value interpolated between
                               // the four nearest texels (frames that can be)

uniform sampler2D u_radial_texture;  // R level, G smoothing code (0 = not a value),
                                     // B kind (0 empty, 128 flag, 255 value),
                                     // A = 255. Polar: num_bins × num_radials,
                                     // row i = azimuth [i, i+1) × 360°/num_radials.
                                     // Grid: cols × rows square cells centred on the radar,
                                     // drawn without reprojection (the RPG's grid is the
                                     // radar's azimuthal-equidistant plane to well within a cell).
uniform sampler2D u_palette_texture; // 256 × 2; row 0 = RGB (A = 255),
                                     // row 1 = straight alpha in R.
uniform sampler2D u_code_palette_texture; // The same, indexed by smoothing code.

out vec4 fragColor;

const float TWO_PI = 6.283185307179586;

// The texel at integer (column, row), sampled at its centre so the result
// is exact under nearest or linear filtering: (level, code, kind) as 0–255.
vec3 texelAt(vec2 texel, vec2 size) {
  vec2 uv = (texel + 0.5) / max(size, vec2(1.0));
  return floor(texture(u_radial_texture, uv).rgb * 255.0 + 0.5);
}

// Straight RGBA from a split palette (SkSL takes no sampler parameters).
vec4 levelColor(float level) {
  float u = (level + 0.5) / 256.0;
  return vec4(texture(u_palette_texture, vec2(u, 0.25)).rgb, texture(u_palette_texture, vec2(u, 0.75)).r);
}

vec4 codeColor(float code) {
  float u = (code + 0.5) / 256.0;
  return vec4(texture(u_code_palette_texture, vec2(u, 0.25)).rgb, texture(u_code_palette_texture, vec2(u, 0.75)).r);
}

// Adds one of the four texels: its weight to the coverage (values and
// flags) and, for a value, to the code's weighted sum.
void accumulate(vec3 t, float w, inout float coverage, inout float wsum, inout float csum) {
  float value = t.b > 191.0 ? 1.0 : 0.0;
  coverage += t.b > 64.0 ? w : 0.0;
  wsum += w * value;
  csum += w * value * t.g;
}

// Single exit point: Flutter warns that early `return`s combined with samplers
// can fail shader compilation on Windows (flutter/flutter#190809).
void main() {
  vec2 d = FlutterFragCoord().xy - u_origin;
  float range_km = length(d) / u_px_per_km;
  float in_range = range_km < u_max_range_km ? 1.0 : 0.0;

  // Meteorological azimuth: 0 = north (screen up), increasing clockwise.
  float theta = atan(d.x, -d.y);
  theta += theta < 0.0 ? TWO_PI : 0.0;

  // Integer texel indices, clamped against float rounding at the edges.
  float row = min(floor(theta / TWO_PI * u_num_radials), u_num_radials - 1.0);
  float bin = min(floor(range_km / u_max_range_km * u_num_bins), u_num_bins - 1.0);

  // Grid: the cell under the pixel, east and north of the radar.
  float cell_km = max(u_cell_km, 1e-6);
  float col = floor(d.x / u_px_per_km / cell_km + u_cols * 0.5);
  float grid_row = floor(d.y / u_px_per_km / cell_km + u_rows * 0.5);
  float in_grid = col >= 0.0 && grid_row >= 0.0 && col < u_cols && grid_row < u_rows ? 1.0 : 0.0;

  bool grid = u_grid > 0.5;
  vec2 texel = grid ? vec2(col, grid_row) : vec2(bin, row);
  vec2 size = grid ? vec2(u_cols, u_rows) : vec2(u_num_bins, u_num_radials);
  float inside = grid ? in_grid : in_range;

  vec2 last = max(size - 1.0, vec2(0.0));
  vec3 nearest = texelAt(clamp(texel, vec2(0.0), last), size);
  vec4 color = levelColor(nearest.r);

  if (u_smooth > 0.5) {
    // Fractional texel position, integers at texel centres. Polar rows wrap
    // around north; bins and grid cells clamp at the edges.
    vec2 f = grid
        ? vec2(d.x / u_px_per_km / cell_km + u_cols * 0.5,
               d.y / u_px_per_km / cell_km + u_rows * 0.5) - 0.5
        : vec2(range_km / u_max_range_km * u_num_bins, theta / TWO_PI * u_num_radials) - 0.5;
    f.x = clamp(f.x, 0.0, last.x);
    f.y = grid ? clamp(f.y, 0.0, last.y) : f.y;
    vec2 i0 = floor(f);
    vec2 w = f - i0;
    vec2 i1 = vec2(min(i0.x + 1.0, last.x), grid ? min(i0.y + 1.0, last.y) : i0.y + 1.0);
    // Polar rows: -1 is the last row, num_radials is row 0.
    float n = max(size.y, 1.0);
    i0.y = grid ? i0.y : mod(i0.y + n, n);
    i1.y = grid ? i1.y : mod(i1.y, n);

    vec3 t00 = texelAt(i0, size);
    vec3 t10 = texelAt(vec2(i1.x, i0.y), size);
    vec3 t01 = texelAt(vec2(i0.x, i1.y), size);
    vec3 t11 = texelAt(i1, size);
    float coverage = 0.0;
    float wsum = 0.0;
    float csum = 0.0;
    accumulate(t00, (1.0 - w.x) * (1.0 - w.y), coverage, wsum, csum);
    accumulate(t10, w.x * (1.0 - w.y), coverage, wsum, csum);
    accumulate(t01, (1.0 - w.x) * w.y, coverage, wsum, csum);
    accumulate(t11, w.x * w.y, coverage, wsum, csum);

    // The nearest of the four: a flag (range folding) draws whole from the
    // level palette; else the blended code, out to halfway to empty.
    vec3 near = w.y < 0.5 ? (w.x < 0.5 ? t00 : t10) : (w.x < 0.5 ? t01 : t11);
    bool flag = near.b > 64.0 && near.b < 191.0;
    float code = floor(csum / max(wsum, 1e-6) + 0.5);
    color = flag ? levelColor(near.r)
        : coverage >= 0.5 && wsum > 0.0 ? codeColor(code)
        : vec4(0.0);
  }

  vec3 rgb = color.rgb;
  float alpha = color.a * inside;

  // Flutter expects premultiplied output.
  fragColor = vec4(rgb * alpha, alpha);
}
