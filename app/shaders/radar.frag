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

uniform sampler2D u_radial_texture;  // Levels in R, A = 255. Polar: num_bins × num_radials,
                                     // row i = azimuth [i, i+1) × 360°/num_radials.
                                     // Grid: cols × rows square cells centred on the radar,
                                     // drawn without reprojection (the RPG's grid is the
                                     // radar's azimuthal-equidistant plane to well within a cell).
uniform sampler2D u_palette_texture; // 256 × 2; row 0 = RGB (A = 255),
                                     // row 1 = straight alpha in R.

out vec4 fragColor;

const float TWO_PI = 6.283185307179586;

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

  // Sample at texel centres so the result is exact under nearest OR linear filtering.
  vec2 uv = (clamp(texel, vec2(0.0), max(size - 1.0, vec2(0.0))) + 0.5) / max(size, vec2(1.0));
  float level = floor(texture(u_radial_texture, uv).r * 255.0 + 0.5);

  float u = (level + 0.5) / 256.0;
  vec3 rgb = texture(u_palette_texture, vec2(u, 0.25)).rgb;
  float alpha = texture(u_palette_texture, vec2(u, 0.75)).r * inside;

  // Flutter expects premultiplied output.
  fragColor = vec4(rgb * alpha, alpha);
}
