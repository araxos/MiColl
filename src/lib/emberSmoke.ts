/**
 * What is printed on a Pyre pack: ruby smoke that rises and folds like silk (drawn by
 * cardPaint.ts). At 0 seconds it is the still picture pack-smoke.webp.
 */
import { cardPainter } from "@/lib/cardPaint";

const FRAG = `precision highp float;
varying vec2 at;
uniform float uT;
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
vec3 heat(float t) {
  t = clamp(t, 0.0, 1.0);
  vec3 c = mix(vec3(0.0), vec3(0.36, 0.0, 0.075), smoothstep(0.0, 0.3, t));
  c = mix(c, vec3(0.98, 0.055, 0.27), smoothstep(0.22, 0.58, t));
  c = mix(c, vec3(1.0, 0.48, 0.56), smoothstep(0.55, 0.82, t));
  return mix(c, vec3(1.0, 0.95, 0.93), smoothstep(0.8, 1.0, t));
}
void main() {
  // hundredths of the pack's width
  vec2 p = (at * 0.5 + 0.5) * vec2(100.0, 147.826);
  // the smoke rises and is stirred, big swirls first
  vec2 q = p * vec2(0.0165, 0.01188) + vec2(3.1, 1.7 + uT * 0.022);
  for (int i = 0; i < 4; i++) {
    float f = float(i), k = 1.1 + f * 0.35;
    vec2 w = vec2(soft(q * k + f * 3.7 + uT * vec2(0.016, 0.0)), soft(q * k + f * 3.7 + 11.0 - uT * vec2(0.0, 0.02))) - 0.42;
    q += vec2(w.y, -w.x) * 1.55 / (1.0 + f * 0.55) + w * 0.35;
  }
  float thick = soft(q * 1.1 + 4.0) + 0.22 * exp(-pow((p.x - 50.0 - 10.0 * sin(p.y * 0.035 + uT * 0.11)) / 30.0, 2.0));
  float fold = pow(1.0 - abs(2.0 * noise(q * 2.4) - 1.0), 2.6) * 0.75 + pow(1.0 - abs(2.0 * noise(q * 5.0 + 9.0) - 1.0), 4.0) * 0.3;
  thick = smoothstep(0.2, 0.62, thick);
  fold *= thick;
  vec3 c = mix(vec3(0.050, 0.005, 0.016), vec3(0.016, 0.004, 0.008), smoothstep(0.0, 90.0, length(p - vec2(50.0, 72.0))));
  c += vec3(0.62, 0.012, 0.1) * thick * 0.3;
  c = 1.0 - (1.0 - c) * (1.0 - heat(0.12 + fold * 0.66) * smoothstep(0.0, 0.35, fold));
  // calmer behind the title. (the foil above all of it takes some light)
  c *= mix(1.0, 0.5, smoothstep(100.0, 118.0, p.y));
  gl_FragColor = vec4(min(c * 1.2, 1.0), 1.0);
}`;

/** Let it rise in this canvas. (a pack being cut is two pictures, they have to match) */
export const addEmberSmoke = cardPainter("ember smoke", FRAG, { together: true });
