#version 460 core

#include <flutter/runtime_effect.glsl>

precision highp float;

// Float uniforms, in setFloat() index order.
uniform vec2 u_resolution;     // 0, 1: canvas size in logical pixels
uniform float u_num_radials;   // 2: azimuth rows in u_radial_texture (360 or 720)
uniform float u_num_bins;      // 3: range bins in u_radial_texture
uniform float u_max_range_px;  // 4: radius in pixels of the outer edge of the last bin

// Samplers, in setImageSampler() index order.
uniform sampler2D u_radial_texture;  // 0: num_bins × num_radials; level in R, A = 255.
                                     //    Row i = azimuth [i, i+1) × 360°/num_radials.
uniform sampler2D u_palette_texture; // 1: 256 × 2; row 0 = RGB (A = 255),
                                     //    row 1 = straight alpha in R.

out vec4 fragColor;

const float TWO_PI = 6.283185307179586;

// Single exit point: Flutter warns that early `return`s combined with samplers
// can fail shader compilation on Windows (flutter/flutter#190809).
void main() {
  vec2 d = FlutterFragCoord().xy - u_resolution * 0.5;
  float r = length(d);
  float in_range = r < u_max_range_px ? 1.0 : 0.0;

  // Meteorological azimuth: 0 = north (screen up), increasing clockwise.
  float theta = atan(d.x, -d.y);
  theta += theta < 0.0 ? TWO_PI : 0.0;

  // Integer texel indices, clamped against float rounding at the edges.
  float row = min(floor(theta / TWO_PI * u_num_radials), u_num_radials - 1.0);
  float bin = min(floor(r / u_max_range_px * u_num_bins), u_num_bins - 1.0);

  // Sample at texel centres so the result is exact under nearest OR linear filtering.
  vec2 uv = (vec2(bin, row) + 0.5) / vec2(u_num_bins, u_num_radials);
  float level = floor(texture(u_radial_texture, uv).r * 255.0 + 0.5);

  float u = (level + 0.5) / 256.0;
  vec3 rgb = texture(u_palette_texture, vec2(u, 0.25)).rgb;
  float alpha = texture(u_palette_texture, vec2(u, 0.75)).r * in_range;

  // Flutter expects premultiplied output.
  fragColor = vec4(rgb * alpha, alpha);
}
