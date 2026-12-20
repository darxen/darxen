#version 460 core

#include <flutter/runtime_effect.glsl>

precision highp float;

// The 3D storm view: the echo tops as a height field of columns standing on
// a ground image, seen from a perspective camera. km throughout: x east,
// y north, z up, the radar at the origin.

// Camera (set every paint from Storm3DCamera).
uniform vec2 u_size;        // canvas, logical px
uniform vec3 u_eye;         // camera position, km
uniform vec3 u_forward;     // unit view direction
uniform vec3 u_right;       // unit, screen right
uniform vec3 u_up;          // unit, screen up
uniform float u_focal;      // px from the eye to the image plane

// Heights (set per echo tops frame).
uniform float u_has_heights;  // 0: the ground alone
uniform float u_num_radials;  // rows of u_heights_tex (360)
uniform float u_num_bins;     // columns of u_heights_tex
uniform float u_max_range_km; // outer edge of the last bin
uniform float u_et_scale;     // kft = (level & 127) / scale - offset
uniform float u_et_offset;
uniform float u_exaggeration; // vertical: drawn height / true height
uniform float u_top_km;       // drawn height of the tallest column, plus a margin

// Ground (the 2D view captured top-down).
uniform float u_has_ground;
uniform vec2 u_ground_origin;      // the radar in the image, px
uniform float u_ground_px_per_km;
uniform vec2 u_ground_size;        // the image, px
uniform vec3 u_background;         // the map's background colour

// Bound by index, in this order (the web has no named samplers).
uniform sampler2D u_heights_tex;  // echo tops levels in R, num_bins × num_radials
uniform sampler2D u_palette_tex;  // 256 × 2: row 0 RGB, row 1 alpha in R
uniform sampler2D u_ground_tex;   // the captured 2D view, premultiplied

out vec4 fragColor;

const float TWO_PI = 6.283185307179586;
const float KM_PER_KFT = 0.3048;
const int STEPS = 160;
const int REFINE = 6;
const vec3 LIGHT = vec3(-0.45, 0.55, 0.70);

// The bin under (x, y): (column, row), or (-1, -1) outside the range.
vec2 binAt(vec2 p) {
  float range_km = length(p);
  float theta = atan(p.x, p.y);
  theta += theta < 0.0 ? TWO_PI : 0.0;
  float row = min(floor(theta / TWO_PI * u_num_radials), u_num_radials - 1.0);
  float bin = min(floor(range_km / u_max_range_km * u_num_bins), u_num_bins - 1.0);
  return range_km < u_max_range_km ? vec2(bin, row) : vec2(-1.0);
}

float levelAt(vec2 bin) {
  vec2 uv = (max(bin, vec2(0.0)) + 0.5) / vec2(u_num_bins, u_num_radials);
  float level = floor(texture(u_heights_tex, uv).r * 255.0 + 0.5);
  return bin.x < 0.0 ? 0.0 : level;
}

// Drawn height of a level, km; 0 for empty and unused levels.
float heightOf(float level) {
  float data = mod(level, 128.0);
  float kft = data / max(u_et_scale, 1e-6) - u_et_offset;
  bool valid = level >= 2.0 && data >= 2.0 && kft >= 0.0 && kft < 70.0;
  return valid ? kft * KM_PER_KFT * u_exaggeration : 0.0;
}

float heightAt(vec2 p) {
  return heightOf(levelAt(binAt(p)));
}

// Whether p is inside a column (empty bins have none: a point a hair below
// the ground is not a hit).
bool insideColumn(vec3 p) {
  float h = heightAt(p.xy);
  return h > 0.0 && p.z < h;
}

vec3 groundColor(vec2 p) {
  vec2 px = u_ground_origin + vec2(p.x, -p.y) * u_ground_px_per_km;
  vec2 uv = px / max(u_ground_size, vec2(1.0));
  bool inside = u_has_ground > 0.5 && uv.x >= 0.0 && uv.y >= 0.0 && uv.x <= 1.0 && uv.y <= 1.0;
  vec4 g = texture(u_ground_tex, clamp(uv, vec2(0.0), vec2(1.0)));
  return inside ? g.rgb + u_background * (1.0 - g.a) : u_background;
}

// Single exit point: Flutter warns that early `return`s combined with samplers
// can fail shader compilation on Windows (flutter/flutter#190809).
void main() {
  vec2 frag = FlutterFragCoord().xy;
  vec2 s = frag - u_size * 0.5;
  vec3 dir = normalize(u_forward * u_focal + u_right * s.x - u_up * s.y);

  // Sky above the horizon, darker upwards.
  vec3 color = mix(u_background, u_background * 0.55, clamp(dir.z * 4.0, 0.0, 1.0));

  bool down = dir.z < -1e-5;
  float t_ground = down ? -u_eye.z / dir.z : 1e9;
  if (down) {
    color = groundColor(u_eye.xy + dir.xy * t_ground);
  }

  // The slab the columns stand in: from where the ray comes below the
  // tallest top to where it meets the ground.
  bool march = u_has_heights > 0.5 && down && u_top_km > 0.0;
  float t0 = max((u_eye.z - u_top_km) / max(-dir.z, 1e-6), 0.0);
  float t1 = min(t_ground, t0 + 1500.0);
  float dt = max(t1 - t0, 0.0) / float(STEPS);

  bool hit = false;
  float lo = t0;
  float hi = t0;
  for (int i = 1; i <= STEPS; i++) {
    float t = t0 + float(i) * dt;
    vec3 p = u_eye + dir * t;
    bool inside = march && !hit && insideColumn(p);
    lo = inside ? t - dt : lo;
    hi = inside ? t : hi;
    hit = hit || inside;
  }
  for (int i = 0; i < REFINE; i++) {
    float mid = (lo + hi) * 0.5;
    vec3 p = u_eye + dir * mid;
    bool inside = insideColumn(p);
    hi = inside ? mid : hi;
    lo = inside ? lo : mid;
  }

  if (hit) {
    vec3 p_hi = u_eye + dir * hi;
    vec3 p_lo = u_eye + dir * lo;
    vec2 bin_hi = binAt(p_hi.xy);
    vec2 bin_lo = binAt(p_lo.xy);
    float level = levelAt(bin_hi);
    // Entered through the top when the ray was above this column's top
    // just before; else through the side it crossed: a range edge (radial
    // normal) or an azimuth edge (tangential normal), facing the camera.
    bool top = p_lo.z >= heightOf(level) - 1e-3;
    vec2 radial = normalize(p_hi.xy + vec2(1e-6));
    vec2 side = bin_hi.x != bin_lo.x ? radial : vec2(radial.y, -radial.x);
    side = dot(side, dir.xy) > 0.0 ? -side : side;
    vec3 normal = top ? vec3(0.0, 0.0, 1.0) : vec3(side, 0.0);
    float light = 0.38 + 0.62 * max(dot(normal, normalize(LIGHT)), 0.0);

    vec3 rgb = texture(u_palette_tex, vec2((level + 0.5) / 256.0, 0.25)).rgb;
    // Topped: the echo reached the highest scan, so the real top may be
    // higher. Lighten the cap.
    bool topped = level >= 128.0;
    rgb = top && topped ? mix(rgb, vec3(1.0), 0.4) : rgb;
    // A little haze with distance keeps far columns from crowding near ones.
    float haze = 1.0 - exp(-hi / 900.0);
    color = mix(rgb * light, u_background, haze * 0.6);
  }

  fragColor = vec4(color, 1.0);
}
