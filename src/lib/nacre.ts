/**
 * What is printed on an iridescent pack: mother of pearl that slowly flows, the logo raised in
 * it (drawn by cardPaint.ts). At 0 seconds it is the still picture pack-nacre.webp.
 */
import markUrl from "@/assets/cards/pack-nacre-mark.webp";
import { cardPainter } from "@/lib/cardPaint";

const FRAG = `precision highp float;
varying vec2 at;
uniform float uT;
// the logo: its slope in red and green, how far inside it is in blue
uniform sampler2D uPicture;
const float TALL = 147.826;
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
// the theme's four colours in a ring
vec3 tint(float t) {
  t = fract(t) * 4.0;
  vec3 a = vec3(0.74, 0.66, 1.0), b = vec3(1.0, 0.70, 0.93), c = vec3(0.62, 0.96, 0.84), d = vec3(0.60, 0.86, 1.0);
  float f = smoothstep(0.0, 1.0, fract(t));
  return t < 1.0 ? mix(a, b, f) : t < 2.0 ? mix(b, c, f) : t < 3.0 ? mix(c, d, f) : mix(d, a, f);
}
vec3 logo(vec2 p) {
  vec3 m = texture2D(uPicture, p / vec2(100.0, TALL)).rgb;
  return vec3(m.rg * 2.0 - 1.0, (m.b - 0.5) * 24.0);
}
// how high the layers lie
float layers(vec2 p) {
  vec2 q = vec2(p.x * 0.011 + p.y * 0.004, p.y * 0.011 - p.x * 0.006);
  vec2 w = vec2(noise(q * 1.3 + uT * 0.03), noise(q * 1.3 + 5.2 - uT * 0.025));
  float a = noise(q * 1.5 + w * 1.9 + vec2(0.0, uT * 0.02));
  return a * 0.72 + noise(q * 3.1 + w * 2.6 + a * 1.5) * 0.22;
}
void main() {
  // hundredths of the pack's width
  vec2 p = (at * 0.5 + 0.5) * vec2(100.0, TALL);
  vec3 m = logo(p);
  float inside = smoothstep(-0.18, 0.18, m.z);
  vec2 q = p - m.xy * 5.0 * inside;
  float e = 0.6, f = layers(q);
  vec2 n = vec2(layers(q + vec2(e, 0.0)) - f, layers(q + vec2(0.0, e)) - f) / e * 24.0;
  vec3 c = mix(vec3(1.0, 0.985, 1.0), tint(f * 2.7 + n.x * 0.35 - n.y * 0.25 + uT * 0.01 + inside * 0.42), 0.66);
  c += (0.055 * smoothstep(0.55, 1.0, sin(f * 95.0) * 0.5 + 0.5) - 0.02) * (1.0 - inside * 0.6);
  // light from the top left, on the layers and on the logo
  float l = dot(n, normalize(vec2(-1.0, -1.3)));
  c += vec3(1.0, 0.97, 1.0) * max(l, 0.0) * 0.34 - vec3(0.20, 0.17, 0.07) * max(-l, 0.0) * 0.55;
  float r = dot(m.xy, normalize(vec2(1.0, 1.3)));
  c += inside * (max(r, 0.0) * 0.55 - max(-r, 0.0) * vec3(0.40, 0.36, 0.16));
  float shadow = smoothstep(-5.5, 1.2, logo(p - vec2(1.3, 2.0)).z);
  c = mix(c, c * vec3(0.60, 0.53, 0.82), (1.0 - inside) * shadow * 0.62);
  gl_FragColor = vec4(min(c, 1.0), 1.0);
}`;

/** Let it flow in this canvas. (a pack being cut is two pictures, they have to match) */
export const addNacre = cardPainter("nacre", FRAG, { together: true, picture: markUrl });
