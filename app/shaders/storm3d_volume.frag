#version 460 core

#include <flutter/runtime_effect.glsl>

precision highp float;

// The 3D storm view's reflectivity volume: a Level II volume resampled into
// a grid (see VolumeGridDto), ray-marched front to back over the ground
// image. Weak echo is nearly clear and strong echo dense, so cores show
// inside the rain around them. km throughout: x east, y north, z up, the
// radar at the origin; drawn heights are true heights × u_exaggeration.

// Camera (as storm3d.frag).
uniform vec2 u_size;
uniform vec3 u_eye;
uniform vec3 u_forward;
uniform vec3 u_right;
uniform vec3 u_up;
uniform float u_focal;

// The grid.
uniform float u_has_volume;   // 0: the ground alone
uniform float u_side;         // cells along each side
uniform float u_levels;       // cells up
uniform float u_cell_km;
uniform float u_level_km;
uniform float u_atlas_cols;   // tiles across the atlas
uniform vec2 u_atlas_size;    // the atlas, px
uniform float u_exaggeration;
uniform float u_top_km;       // drawn height of the highest echo, plus a margin

// Ground (as storm3d.frag).
uniform float u_has_ground;
uniform vec2 u_ground_origin;
uniform float u_ground_px_per_km;
uniform vec2 u_ground_size;
uniform vec3 u_background;

// Bound by index, in this order (the web has no named samplers).
uniform sampler2D u_volume_tex;   // the atlas: 3 levels a pixel, in R, G, B
uniform sampler2D u_palette_tex;  // 256 × 2: row 0 RGB, row 1 alpha in R
uniform sampler2D u_ground_tex;   // the captured 2D view, premultiplied

out vec4 fragColor;

const int STEPS = 224;

// One level's code at a cell (column, row); 0 outside the grid.
float levelCode(vec2 cell, float level) {
  bool inside = level >= 0.0 && level < u_levels && cell.x >= 0.0 && cell.y >= 0.0 &&
      cell.x < u_side && cell.y < u_side;
  float slice = floor(level / 3.0);
  float channel = level - slice * 3.0;
  vec2 tile = vec2(mod(slice, u_atlas_cols), floor(slice / u_atlas_cols));
  vec2 px = tile * u_side + clamp(cell, vec2(0.0), vec2(u_side - 1.0)) + 0.5;
  vec4 t = texture(u_volume_tex, px / u_atlas_size);
  float v = channel < 0.5 ? t.r : (channel < 1.5 ? t.g : t.b);
  return inside ? floor(v * 255.0 + 0.5) : 0.0;
}

// The code at a point (true km), blended between the levels above and
// below it where both echo; else the nearer's.
float codeAt(vec3 p) {
  float half_km = u_side * u_cell_km * 0.5;
  vec2 cell = floor(vec2(p.x + half_km, half_km - p.y) / u_cell_km);
  float lz = p.z / u_level_km - 0.5;
  float l0 = floor(lz);
  float f = lz - l0;
  float a = levelCode(cell, l0);
  float b = levelCode(cell, l0 + 1.0);
  bool both = a >= 2.0 && b >= 2.0;
  return both ? mix(a, b, f) : (f < 0.5 ? a : b);
}

vec3 groundColor(vec2 p) {
  vec2 px = u_ground_origin + vec2(p.x, -p.y) * u_ground_px_per_km;
  vec2 uv = px / max(u_ground_size, vec2(1.0));
  bool inside = u_has_ground > 0.5 && uv.x >= 0.0 && uv.y >= 0.0 && uv.x <= 1.0 && uv.y <= 1.0;
  vec4 g = texture(u_ground_tex, clamp(uv, vec2(0.0), vec2(1.0)));
  return inside ? g.rgb + u_background * (1.0 - g.a) : u_background;
}

// A little per-pixel jitter of the first step, so the steps don't band.
float jitter(vec2 frag) {
  return fract(sin(dot(frag, vec2(12.9898, 78.233))) * 43758.5453);
}

// Single exit point (see storm3d.frag).
void main() {
  vec2 frag = FlutterFragCoord().xy;
  vec2 s = frag - u_size * 0.5;
  vec3 dir = normalize(u_forward * u_focal + u_right * s.x - u_up * s.y);

  vec3 behind = mix(u_background, u_background * 0.55, clamp(dir.z * 4.0, 0.0, 1.0));
  bool down = dir.z < -1e-5;
  float t_ground = down ? -u_eye.z / dir.z : 1e9;
  if (down) {
    behind = groundColor(u_eye.xy + dir.xy * t_ground);
  }

  // Where the ray is inside the grid's box, and above the ground.
  float half_km = u_side * u_cell_km * 0.5;
  vec3 box_lo = vec3(-half_km, -half_km, 0.0);
  vec3 box_hi = vec3(half_km, half_km, u_top_km);
  vec3 inv = 1.0 / (abs(dir) + 1e-7) * sign(dir + 1e-9);
  vec3 ta = (box_lo - u_eye) * inv;
  vec3 tb = (box_hi - u_eye) * inv;
  vec3 tmin = min(ta, tb);
  vec3 tmax = max(ta, tb);
  float t0 = max(max(max(tmin.x, tmin.y), tmin.z), 0.0);
  float t1 = min(min(min(tmax.x, tmax.y), tmax.z), t_ground);
  bool march = u_has_volume > 0.5 && u_top_km > 0.0 && t1 > t0;
  float dt = max(t1 - t0, 0.0) / float(STEPS);

  vec3 glow = vec3(0.0);
  float opacity = 0.0;
  float first = t1;
  float t = t0 + dt * jitter(frag);
  for (int i = 0; i < STEPS; i++) {
    vec3 p = u_eye + dir * t;
    bool live = march && opacity < 0.985 && t < t1;
    float code = live ? codeAt(vec3(p.xy, p.z / u_exaggeration)) : 0.0;
    float dbz = (code - 66.0) * 0.5;
    vec2 uv = vec2((floor(code + 0.5) + 0.5) / 256.0, 0.25);
    float coloured = texture(u_palette_tex, uv + vec2(0.0, 0.5)).r;
    // Extinction per drawn km: none below 20 dBZ, faint at 30 (a deep
    // layer of rain stays see-through), dense from 40, nearly opaque
    // within a couple of km at 60.
    float e = pow(clamp((dbz - 20.0) / 40.0, 0.0, 1.0), 3.0) * 0.6;
    float a = code >= 2.0 && coloured > 0.0 ? 1.0 - exp(-e * dt) : 0.0;
    // A little brighter with height, for depth.
    vec3 rgb = texture(u_palette_tex, uv).rgb * (0.72 + 0.28 * clamp(p.z / max(u_top_km, 1.0), 0.0, 1.0));
    glow += (1.0 - opacity) * a * rgb;
    first = a > 0.02 && first >= t1 ? t : first;
    opacity += (1.0 - opacity) * a;
    t += dt;
  }

  vec3 color = glow + (1.0 - opacity) * behind;
  // Haze with distance to the first echo, as the columns have.
  float haze = (1.0 - exp(-first / 900.0)) * 0.6 * opacity;
  color = mix(color, u_background, haze);
  fragColor = vec4(color, 1.0);
}
