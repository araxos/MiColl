/**
 * The fire behind the burnt paper on the back of a Pyre card (drawn by cardPaint.ts). It is
 * seen through the hole of back-burnt.webp and drawn like its still picture back-burnt-fire.
 */
import { cardPainter } from "@/lib/cardPaint";

const FRAG = `precision highp float;
varying vec2 at;
uniform float uT, uSeed;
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
float smoke(vec2 p) {
  float s = 0.0, a = 0.5;
  for (int i = 0; i < 4; i++) {
    s += a * noise(p);
    p = mat2(1.6, 1.2, -1.2, 1.6) * p + 3.1;
    a *= 0.5;
  }
  return s + 0.016;
}
vec3 heat(float t) {
  t = clamp(t, 0.0, 1.0);
  vec3 c = mix(vec3(0.0), vec3(0.36, 0.0, 0.075), smoothstep(0.0, 0.3, t));
  c = mix(c, vec3(0.98, 0.055, 0.27), smoothstep(0.22, 0.58, t));
  c = mix(c, vec3(1.0, 0.48, 0.56), smoothstep(0.55, 0.82, t));
  return mix(c, vec3(1.0, 0.95, 0.93), smoothstep(0.8, 1.0, t));
}
void main() {
  // hundredths of the card's width
  vec2 p = vec2(20.0, 42.0) + (at * 0.5 + 0.5) * vec2(68.0, 56.0);
  // the flames rise, what they lick at moves slower
  vec2 sway = vec2(uSeed, uT * 0.11);
  float f = smoke(vec2(p.x * 0.07, p.y * 0.045 + uT * 0.2) + uSeed + soft(p * 0.05 + sway) * 1.6);
  float flicker = 0.035 * sin(uT * 2.3 + uSeed) + 0.025 * sin(uT * 5.1 + p.x * 0.09);
  float t = mix(0.29, 0.62, smoothstep(0.32, 0.66, f)) + 0.34 * smoothstep(52.0, 96.0, p.y) + flicker;
  gl_FragColor = vec4(heat(t), 1.0);
}`;

/** Let it burn in this canvas. */
export const addBurn = cardPainter("burn", FRAG, { sharp: 0.5 });
