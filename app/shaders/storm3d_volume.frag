#version 460 core

#include <flutter/runtime_effect.glsl>

precision highp float;

// The 3D storm view's reflectivity volume: a Level II volume resampled into
// a grid (see VolumeGridDto), ray-marched front to back over the ground
// image, drawn one of two ways (u_render):
//
// * 0, a cloud: weak echo nearly clear and strong echo dense, so cores show
//   inside the rain around them;
// * 1, surfaces: where the reflectivity crosses each of u_iso's levels, a
//   lit surface, the outer ones see-through.
//
// A cross-section's cut (u_section) is a line on the ground and a faint
// curtain above it. km throughout: x east, y north, z up, the radar at the
// origin; drawn heights are true heights × u_exaggeration.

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
uniform float u_render;       // 0 cloud, 1 surfaces
uniform vec3 u_iso;           // surface levels' codes, lowest first; 0 off
uniform vec3 u_iso_alpha;     // their opacities

// The cross-section's cut, when u_section is 1: from a to b, km.
uniform float u_section;
uniform vec2 u_section_a;
uniform vec2 u_section_b;

// Ground (as storm3d.frag).
uniform float u_has_ground;
uniform vec2 u_ground_origin;
uniform float u_ground_px_per_km;
uniform vec2 u_ground_size;
uniform vec3 u_background;

// Bound by index, in this order (the web has no named samplers).
uniform sampler2D u_volume_tex;   // the atlas: 3 levels a pixel, in R, G, B; bilinear
uniform sampler2D u_palette_tex;  // 256 × 2: row 0 RGB, row 1 alpha in R
uniform sampler2D u_ground_tex;   // the captured 2D view, premultiplied

out vec4 fragColor;

const int STEPS = 224;
const vec3 LIGHT = vec3(-0.45, 0.55, 0.70);
const vec3 SECTION = vec3(1.0, 0.72, 0.25);

// One level's code at a point in cells (column, row, from the north-west
// corner), filtered between the four nearest cells; 0 outside the grid.
float levelCode(vec2 cells, float level) {
  bool inside = level >= 0.0 && level < u_levels && cells.x >= 0.0 && cells.y >= 0.0 &&
      cells.x < u_side && cells.y < u_side;
  float slice = floor(level / 3.0);
  float channel = level - slice * 3.0;
  vec2 tile = vec2(mod(slice, u_atlas_cols), floor(slice / u_atlas_cols));
  // Clamped half a cell in from the tile's edge, so the filter never
  // reaches the next tile.
  vec2 px = tile * u_side + clamp(cells, vec2(0.5), vec2(u_side - 0.5));
  vec4 t = texture(u_volume_tex, px / u_atlas_size);
  float v = channel < 0.5 ? t.r : (channel < 1.5 ? t.g : t.b);
  return inside ? v * 255.0 : 0.0;
}

// The code at a point (true km), blended between the levels above and
// below it where both echo; else the nearer's.
float codeAt(vec3 p) {
  float half_km = u_side * u_cell_km * 0.5;
  vec2 cells = vec2(p.x + half_km, half_km - p.y) / u_cell_km;
  float lz = p.z / u_level_km - 0.5;
  float l0 = floor(lz);
  float f = lz - l0;
  float a = levelCode(cells, l0);
  float b = levelCode(cells, l0 + 1.0);
  bool both = a >= 2.0 && b >= 2.0;
  return both ? mix(a, b, f) : (f < 0.5 ? a : b);
}

// codeAt at a drawn point.
float drawnCode(vec3 p) {
  return codeAt(vec3(p.xy, p.z / u_exaggeration));
}

// The outward normal of the surface through drawn point p: against the
// reflectivity's rise, over 1.5 cells either way (smoother than the
// filter's own slope, which jumps at each cell's edge).
vec3 surfaceNormal(vec3 p) {
  float h = u_cell_km * 1.5;
  float v = u_level_km * u_exaggeration * 1.5;
  vec3 g = vec3(
      (drawnCode(p + vec3(h, 0.0, 0.0)) - drawnCode(p - vec3(h, 0.0, 0.0))) / h,
      (drawnCode(p + vec3(0.0, h, 0.0)) - drawnCode(p - vec3(0.0, h, 0.0))) / h,
      (drawnCode(p + vec3(0.0, 0.0, v)) - drawnCode(p - vec3(0.0, 0.0, v))) / v);
  return normalize(-g + vec3(0.0, 0.0, 1e-4));
}

// How a surface at level `iso` (a code) of opacity `a`, between steps where
// the code went from c0 to c1, looks: rgb (premultiplied) and alpha, else
// zero.
vec4 surfaceHit(float iso, float a, float c0, float c1, vec3 p0, vec3 p1, vec3 dir) {
  bool crossed = iso >= 2.0 && (c0 < iso) != (c1 < iso);
  float f = clamp((iso - c0) / (c1 - c0 + 1e-6), 0.0, 1.0);
  vec3 p = mix(p0, p1, f);
  vec3 n = crossed ? surfaceNormal(p) : vec3(0.0, 0.0, 1.0);
  n = dot(n, dir) > 0.0 ? -n : n;
  // Bright enough to stand out from the ground, drawn in the same colours:
  // the shaded side at 75%, the lit side past the palette, and mixed a
  // fifth of the way to white, which reads as a lit solid, not a texture.
  float light = 0.75 + 0.5 * max(dot(n, normalize(LIGHT)), 0.0) + 0.15 * abs(dot(n, dir));
  vec3 base = texture(u_palette_tex, vec2((floor(iso + 0.5) + 0.5) / 256.0, 0.25)).rgb;
  vec3 rgb = min(mix(base, vec3(1.0), 0.2) * light, vec3(1.0));
  return crossed ? vec4(rgb * a, a) : vec4(0.0);
}

// Distance from p to the segment from a to b, km.
float segmentDistance(vec2 p, vec2 a, vec2 b) {
  vec2 ab = b - a;
  float f = clamp(dot(p - a, ab) / max(dot(ab, ab), 1e-6), 0.0, 1.0);
  return length(p - a - ab * f);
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
  bool section = u_section > 0.5;
  if (down) {
    vec2 g = u_eye.xy + dir.xy * t_ground;
    behind = groundColor(g);
    // The cut, about 2.5 px wide wherever it is; its ends, wider.
    float px_km = t_ground / max(u_focal, 1.0);
    float d = segmentDistance(g, u_section_a, u_section_b);
    float ends = min(length(g - u_section_a), length(g - u_section_b));
    bool line = section && (d < 1.6 * px_km || ends < 4.0 * px_km);
    behind = line ? SECTION : behind;
    // The grid's edge (230 km): the volume shows nothing past it, though the
    // ground's reflectivity may go on.
    float edge_km = u_side * u_cell_km * 0.5;
    bool edge = u_has_volume > 0.5 && abs(length(g) - edge_km) < 1.2 * px_km;
    behind = edge ? mix(behind, vec3(0.8), 0.45) : behind;
  }

  // The curtain above the cut: where the ray meets its vertical plane.
  // Only once both ends are picked (with one, the plane has no direction),
  // and not where the plane is seen edge-on: there the distance to it is
  // unbounded, and it would draw as a line out to the horizon.
  vec2 ab = u_section_b - u_section_a;
  float ab2 = dot(ab, ab);
  bool cut = section && ab2 > 1e-4;
  vec2 across = cut ? vec2(-ab.y, ab.x) / sqrt(max(ab2, 1e-8)) : vec2(1.0, 0.0);
  float facing = dot(dir.xy, across);
  bool meets = cut && abs(facing) > 1e-4;
  float t_curtain = meets ? clamp(dot(u_section_a - u_eye.xy, across) / facing, -1.0, 1e6) : -1.0;
  vec3 on_curtain = u_eye + dir * t_curtain;
  float along = meets ? dot(on_curtain.xy - u_section_a, ab) / max(ab2, 1e-8) : -1.0;
  bool curtain = meets && t_curtain > 0.0 && t_curtain < t_ground && along >= 0.0 && along <= 1.0 &&
      on_curtain.z <= max(u_top_km, 1.0);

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
  bool surfaces = u_render > 0.5;
  bool curtain_done = !curtain;
  // Crossings so far of each level; the outer levels show only their first
  // two (in and out of the nearest storm), so rain all along a ray doesn't
  // add up to a wall. The innermost (opacity above 0.9) shows all.
  vec3 crossings = vec3(0.0);
  vec3 limits = vec3(
      u_iso_alpha.x > 0.9 ? 1e6 : 2.0,
      u_iso_alpha.y > 0.9 ? 1e6 : 2.0,
      u_iso_alpha.z > 0.9 ? 1e6 : 2.0);
  float t = t0 + dt * jitter(frag);
  vec3 p_prev = u_eye + dir * t0;
  float c_prev = march ? drawnCode(p_prev) : 0.0;
  for (int i = 0; i < STEPS; i++) {
    vec3 p = u_eye + dir * t;
    bool live = march && opacity < 0.985 && t < t1;
    float code = live ? drawnCode(p) : 0.0;

    // The curtain, in its place among the echoes.
    bool at_curtain = !curtain_done && t >= t_curtain;
    glow += at_curtain ? (1.0 - opacity) * 0.12 * SECTION : vec3(0.0);
    opacity += at_curtain ? (1.0 - opacity) * 0.12 : 0.0;
    curtain_done = curtain_done || at_curtain;

    // Cloud: extinction per drawn km, none below 20 dBZ, faint at 30 (a
    // deep layer of rain stays see-through), dense from 40, nearly
    // opaque within a couple of km at 60.
    float dbz = (code - 66.0) * 0.5;
    vec2 uv = vec2((floor(code + 0.5) + 0.5) / 256.0, 0.25);
    float coloured = texture(u_palette_tex, uv + vec2(0.0, 0.5)).r;
    float e = pow(clamp((dbz - 20.0) / 40.0, 0.0, 1.0), 3.0) * 0.6;
    float a = !surfaces && code >= 2.0 && coloured > 0.0 ? 1.0 - exp(-e * dt) : 0.0;
    // A little brighter with height, for depth.
    vec3 rgb = texture(u_palette_tex, uv).rgb * (0.72 + 0.28 * clamp(p.z / max(u_top_km, 1.0), 0.0, 1.0));
    glow += (1.0 - opacity) * a * rgb;
    first = a > 0.02 && first >= t1 ? t : first;
    opacity += (1.0 - opacity) * a;

    // Surfaces: each level crossed since the last step, nearest first
    // (the lower levels first going in, the higher coming out).
    bool rising = code >= c_prev;
    bool cross = surfaces && live;
    vec4 ha = cross && crossings.x < limits.x ? surfaceHit(u_iso.x, u_iso_alpha.x, c_prev, code, p_prev, p, dir) : vec4(0.0);
    vec4 hb = cross && crossings.y < limits.y ? surfaceHit(u_iso.y, u_iso_alpha.y, c_prev, code, p_prev, p, dir) : vec4(0.0);
    vec4 hc = cross && crossings.z < limits.z ? surfaceHit(u_iso.z, u_iso_alpha.z, c_prev, code, p_prev, p, dir) : vec4(0.0);
    crossings += vec3(ha.a > 0.0 ? 1.0 : 0.0, hb.a > 0.0 ? 1.0 : 0.0, hc.a > 0.0 ? 1.0 : 0.0);
    vec4 h0 = rising ? ha : hc;
    vec4 h1 = hb;
    vec4 h2 = rising ? hc : ha;
    first = h0.a + h1.a + h2.a > 0.0 && first >= t1 ? t : first;
    glow += (1.0 - opacity) * h0.rgb;
    opacity += (1.0 - opacity) * h0.a;
    glow += (1.0 - opacity) * h1.rgb;
    opacity += (1.0 - opacity) * h1.a;
    glow += (1.0 - opacity) * h2.rgb;
    opacity += (1.0 - opacity) * h2.a;

    c_prev = live ? code : c_prev;
    p_prev = p;
    t += dt;
  }
  // The curtain beyond the last step.
  glow += !curtain_done ? (1.0 - opacity) * 0.12 * SECTION : vec3(0.0);
  opacity += !curtain_done ? (1.0 - opacity) * 0.12 : 0.0;

  vec3 color = glow + (1.0 - opacity) * behind;
  // Haze with distance to the first echo, as the columns have. A ray that
  // misses the grid's box leaves its exit (and so `first`) far behind the
  // eye: unclamped, exp overflowed and inf × 0 drew a black seam.
  float haze = (1.0 - exp(-clamp(first, 0.0, 1e5) / 900.0)) * 0.6 * opacity;
  color = mix(color, u_background, haze);
  fragColor = vec4(color, 1.0);
}
