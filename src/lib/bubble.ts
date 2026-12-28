/**
 * The soap bubble on the back of an iridescent card: a film that turns round a ball, seen
 * from the front and, fainter, through it on the far side (drawn by cardPaint.ts).
 */
import { cardPainter } from "@/lib/cardPaint";

/** The canvas is this much bigger than the ball, which wobbles a little. */
const ROOM = 1.12;

const FRAG = `precision highp float;
varying vec2 at;
uniform float uT, uSeed, uPx;
const float TAU = 6.28318;
float hash(vec3 p) {
  p = fract(p * vec3(0.1031, 0.1030, 0.0973));
  p += dot(p, p.yzx + 33.33);
  return fract((p.x + p.y) * p.z);
}
float noise(vec3 p) {
  vec3 i = floor(p), f = fract(p);
  f = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
  return mix(
    mix(mix(hash(i), hash(i + vec3(1, 0, 0)), f.x), mix(hash(i + vec3(0, 1, 0)), hash(i + vec3(1, 1, 0)), f.x), f.y),
    mix(mix(hash(i + vec3(0, 0, 1)), hash(i + vec3(1, 0, 1)), f.x), mix(hash(i + vec3(0, 1, 1)), hash(i + vec3(1, 1, 1)), f.x), f.y),
    f.z);
}
float soft(vec3 p) { return noise(p) * 0.68 + noise(p * 1.9 + 7.0) * 0.32; }
// the theme's four colours in a ring
vec3 tint(float t) {
  t = fract(t) * 4.0;
  vec3 a = vec3(0.70, 0.62, 1.0), b = vec3(1.0, 0.68, 0.95), c = vec3(0.66, 0.94, 0.86), d = vec3(0.60, 0.86, 1.0);
  float f = smoothstep(0.0, 1.0, fract(t));
  return t < 1.0 ? mix(a, b, f) : t < 2.0 ? mix(b, c, f) : t < 3.0 ? mix(c, d, f) : mix(d, a, f);
}
// the film at a place on the ball. It turns round a leaning axis and slowly runs down
vec3 film(vec3 n) {
  float s = sin(0.38), c = cos(0.38);
  vec3 p = vec3(c * n.x + s * n.y, c * n.y - s * n.x, n.z);
  float a = uT * 0.42 + uSeed;
  p = vec3(cos(a) * p.x + sin(a) * p.z, p.y, cos(a) * p.z - sin(a) * p.x);
  p += uSeed;
  vec3 q = p * 1.15 + vec3(0.0, uT * 0.03, 0.0);
  float w = soft(q);
  float t = n.y * 0.42 + soft(q * 1.1 + w * 2.3) * 2.0 + w * 0.5;
  vec3 thin = 0.5 + 0.5 * cos(TAU * (t * 1.2 + vec3(0.0, 0.36, 0.68)));
  vec3 k = tint(t);
  return mix(k * k * 0.95, thin, 0.26) * (0.62 + 0.55 * w);
}
float glint(vec2 p, vec2 at, float turn, vec2 size) {
  p -= at;
  p = vec2(cos(turn) * p.x - sin(turn) * p.y, sin(turn) * p.x + cos(turn) * p.y) / size;
  return exp(-dot(p, p));
}
void main() {
  vec2 v = at * ${ROOM.toFixed(2)};
  float px = uPx * ${ROOM.toFixed(2)};
  float a = atan(v.y, v.x);
  // it never is quite round
  float r = length(v) / (1.0 + 0.013 * sin(a * 2.0 + uT * 1.25 + uSeed) + 0.008 * sin(a * 3.0 - uT * 1.7));
  float in_ = smoothstep(1.0 + px, 1.0 - px, r);
  if (in_ <= 0.0) { gl_FragColor = vec4(0.0); return; }
  vec2 q = v / length(v) * min(r, 1.0);
  float z = sqrt(max(1.0 - r * r, 0.0));
  float rim = pow(1.0 - z, 1.35);
  float thick = 0.26 + 0.86 * rim;
  vec3 c = film(vec3(q, z)) * thick + film(vec3(q, -z)) * thick * 0.3;
  c += vec3(1.0) * glint(q, vec2(-0.5, -0.56), 0.72, vec2(0.25, 0.085)) * 0.9;
  c += vec3(0.9, 0.95, 1.0) * glint(q, vec2(0.52, 0.62), 0.69, vec2(0.22, 0.05)) * 0.42;
  c += (0.42 + 0.36 * sin(a * 2.0 - uT * 0.5 + uSeed)) * smoothstep(0.955, 0.992, r);
  c = clamp(c, 0.0, 1.0) * in_;
  float o = max(c.r, max(c.g, c.b));
  gl_FragColor = vec4(c, o);
}`;

/** Let a bubble turn in this canvas. */
export const addBubble = cardPainter("bubble", FRAG);
