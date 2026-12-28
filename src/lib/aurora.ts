/**
 * What is printed on an iridescent pack: northern lights over still water, with the logo's
 * reflection in it (drawn by cardPaint.ts). At 0 seconds it is the still picture pack-aurora.webp.
 */
import { cardPainter } from "@/lib/cardPaint";

const FRAG = `precision highp float;
varying vec2 at;
uniform float uT;
const float TALL = 147.826;
const float SHORE = 93.0;
float hash(vec2 p) {
  p = fract(p * vec2(123.34, 456.21));
  p += dot(p, p + 45.32);
  return fract(p.x * p.y);
}
float noise(vec2 p) {
  vec2 i = floor(p), f = fract(p);
  f = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
  return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + 1.0), f.x), f.y);
}
float soft(vec2 p) { return noise(p) * 0.6 + noise(mat2(1.5, 1.1, -1.1, 1.5) * p + 7.0) * 0.24; }
// the theme's four colours in a ring
vec3 tint(float t) {
  t = fract(t) * 4.0;
  vec3 a = vec3(0.70, 0.62, 1.0), b = vec3(1.0, 0.68, 0.95), c = vec3(0.66, 0.94, 0.86), d = vec3(0.60, 0.86, 1.0);
  float f = smoothstep(0.0, 1.0, fract(t));
  return t < 1.0 ? mix(a, b, f) : t < 2.0 ? mix(b, c, f) : t < 3.0 ? mix(c, d, f) : mix(d, a, f);
}
vec3 sky(vec2 p) {
  float y = p.y / 92.0;
  vec3 c = mix(vec3(0.018, 0.020, 0.070), vec3(0.085, 0.075, 0.24), y);
  vec2 cell = floor(p / 3.4);
  if (hash(cell + 9.0) > 0.8) {
    vec2 h = vec2(hash(cell + 4.0), hash(cell + 21.3));
    float d = length(p - (cell + 0.2 + h * 0.6) * 3.4);
    c += vec3(0.85, 0.88, 1.0) * exp(-d * d * 22.0) * mix(0.25, 0.9, h.x) * (1.0 - y) * (0.8 + 0.2 * cos(uT * (0.8 + h.y) + h.x * 40.0));
  }
  // three curtains, one behind the other
  for (int i = 0; i < 3; i++) {
    float f = float(i);
    float hem = 62.0 - f * 15.0 + 26.0 * (soft(vec2(p.x * 0.02 + f * 3.1 + uT * 0.045, f * 7.0 + uT * 0.06)) - 0.4)
      + 5.0 * sin(p.x * 0.045 + f * 2.0 + uT * 0.16);
    float up = hem - p.y;
    float ray = 0.45 + 0.605 * noise(vec2(p.x * 0.16 + 3.0 * soft(vec2(p.x * 0.03 + uT * 0.03, f + uT * 0.05)), f * 5.0 + 1.0 + uT * 0.28))
      + 0.22 * noise(vec2(p.x * 0.55 + uT * 0.12, f + uT * 0.4));
    float high = 26.0 + 16.0 * noise(vec2(p.x * 0.035 - uT * 0.04, f + 2.0 + uT * 0.05));
    float v = smoothstep(-5.0, 3.5, up) * exp(-max(up, 0.0) / high) * ray * (1.0 + 0.12 * sin(uT * 0.5 + f * 2.0));
    vec3 k = tint(0.52 - up / high * 0.36 + f * 0.17 + p.x * 0.0016);
    c += k * k * v * mix(0.92, 0.52, f / 2.0);
  }
  return c;
}
void main() {
  // hundredths of the pack's width
  vec2 p = (at * 0.5 + 0.5) * vec2(100.0, TALL);
  vec3 c;
  if (p.y < SHORE) {
    c = sky(p) + vec3(0.70, 0.72, 1.0) * 0.22 * exp(-(SHORE - p.y) * 0.22);
  } else {
    float z = p.y - SHORE, far = 1.0 + z * 0.02;
    float wave = (noise(vec2(p.x * 0.03 + 2.0, z * 1.15 / far - uT * 0.55)) - 0.5) * (0.7 + z * 0.13)
      + (noise(vec2(p.x * 0.05 + uT * 0.1, z * 2.7 / far - uT * 0.9)) - 0.5) * (0.3 + z * 0.05);
    vec2 q = vec2(p.x + wave, SHORE - z * 1.05 - wave * 0.5);
    c = sky(q) * 0.7;
    // the logo's two feet in the water
    vec2 e = vec2(abs(q.x - 50.0) - 13.8, max(q.y - 81.4, 0.0));
    float blur = 0.3 + z * 0.09;
    c = mix(c, vec3(0.63, 0.63, 0.85), smoothstep(blur, -blur, length(e) - 7.9) * exp(-z * 0.1) * 0.8);
    c += vec3(0.70, 0.72, 1.0) * 0.24 * exp(-z * 0.35);
    c += 0.05 * vec3(0.6, 0.6, 1.0) * smoothstep(0.62, 0.9, noise(vec2(p.x * 0.045, z * 2.2 / far - uT * 0.7))) * exp(-z * 0.03);
  }
  // (the foil above it takes some light)
  gl_FragColor = vec4(min(c * 1.2, 1.0), 1.0);
}`;

/** Let them drift in this canvas. (a pack being cut is two pictures, they have to match) */
export const addAurora = cardPainter("aurora", FRAG, { together: true });
