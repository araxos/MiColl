/**
 * What is printed on a Sakura pack: rose satin whose folds wander (drawn by cardPaint.ts).
 * At 0 seconds it is the still picture pack-silk.webp.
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
// how high the cloth lies: folds side by side that bend and wander
float cloth(vec2 p) {
  float c = cos(0.5), s = sin(0.5);
  p -= 50.0;
  p = vec2(c * p.x + s * p.y, c * p.y - s * p.x) + 50.0;
  vec2 a = p * vec2(0.02, 0.009) + vec2(0.0, uT * 0.018);
  vec2 q = vec2(soft(a + 13.0), soft(a + vec2(2.0, 8.0) + uT * vec2(0.011, 0.0)));
  float w = p.x * 0.095 + q.x * 7.0 + q.y * 3.0 - uT * 0.16;
  return (sin(w) + 0.35 * sin(w * 1.9 + q.y * 6.0 + 1.0)) * 5.2;
}
void main() {
  // hundredths of the pack's width
  vec2 p = (at * 0.5 + 0.5) * vec2(100.0, 147.826);
  vec2 e = vec2(0.5, 0.0);
  vec3 n = normalize(vec3(cloth(p - e) - cloth(p + e), cloth(p - e.yx) - cloth(p + e.yx), 1.0));
  // satin: light from the top left, a little coming back from the other side
  float d = clamp(dot(n, normalize(vec3(-0.55, -0.45, 0.85))), 0.0, 1.0);
  vec3 c = mix(vec3(0.17, 0.018, 0.085), vec3(0.8, 0.16, 0.42), smoothstep(0.1, 0.8, d));
  c = mix(c, vec3(1.0, 0.44, 0.68), smoothstep(0.72, 1.0, d));
  c += vec3(1.0, 0.82, 0.9) * pow(d, 26.0) * 0.34;
  c += vec3(0.95, 0.35, 0.62) * pow(max(dot(n, normalize(vec3(0.7, 0.3, 0.75))), 0.0), 9.0) * 0.35;
  // calmer behind the title
  c *= mix(1.0, 0.42, smoothstep(88.0, 118.0, p.y));
  gl_FragColor = vec4(min(c, 1.0), 1.0);
}`;

/** Let it flow in this canvas. (a pack being cut is two pictures, they have to match) */
export const addRoseSilk = cardPainter("rose silk", FRAG, { together: true });
