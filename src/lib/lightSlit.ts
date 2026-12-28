/**
 * The pack press of the iridescent theme: a block of black glass with a glowing slit, the
 * pack comes up out of it (drawn by pressPaint.ts).
 */
export const LIGHT_SLIT = `precision highp float;
varying vec2 at;
uniform vec2 uR;
uniform float uP, uW, uRun, uDone, uOut;
uniform sampler2D uTex;
// the pack is 1 wide and stands at z = 0
const float TALL = 1.47826;
const float TOP = -0.66;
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
vec3 film(float t) {
  vec3 k = tint(t);
  return mix(k * k, 0.5 + 0.5 * cos(6.283 * (t * 1.2 + vec3(0.0, 0.36, 0.68))), 0.28);
}
float win(float x, float a, float s) { return smoothstep(a + s, a - s, abs(x)); }
// the colour of the light in the slit
vec3 glow(float x) { return tint(x * 0.4 + uW * 0.06); }
// a dark studio with a big light above and one on each side
vec3 env(vec3 d) {
  vec3 c = mix(vec3(0.015, 0.015, 0.04), vec3(0.11, 0.10, 0.22), d.y * 0.5 + 0.5);
  if (d.y > 0.02) {
    vec2 q = d.xz / d.y;
    c += (tint(q.x * 0.13 + 0.1) * 0.35 + 0.65) * win(q.x, 1.7, 0.35) * win(q.y - 0.35, 0.42, 0.12) * 1.5;
  }
  vec2 s = d.yz / max(abs(d.x), 0.02);
  c += (d.x < 0.0 ? vec3(0.72, 0.6, 1.0) : vec3(0.6, 0.95, 0.88)) * win(s.x - 0.1, 1.5, 0.5) * win(s.y - 0.35, 0.2, 0.09) * 1.1;
  return c;
}
vec4 pack(vec3 ro, vec3 rd, out float t) {
  t = -ro.z / rd.z;
  vec3 p = ro + rd * t;
  if (t <= 0.0 || p.y < TOP) return vec4(0.0);
  float low = TOP - (1.0 - uP) * TALL * 1.02 + uDone * 0.09 + uOut * uOut * 0.7;
  vec2 uv = vec2(p.x + 0.5, (p.y - low) / TALL);
  if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) return vec4(0.0);
  vec4 c = texture2D(uTex, uv);
  // still hot from the slit
  float h = p.y - TOP;
  c.rgb += c.a * (glow(p.x) * 0.6 + 0.4) * (exp(-h * 18.0) * 0.75 + exp(-h * 3.5) * 0.32) * uRun;
  return c * (1.0 - smoothstep(0.25, 1.0, uOut));
}
// the pack that is still to come, faint
vec4 ghost(vec3 p) {
  vec2 uv = vec2(p.x + 0.5, (p.y - TOP) / TALL);
  if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) return vec4(0.0);
  vec4 c = texture2D(uTex, uv);
  float g = dot(c.rgb, vec3(0.3, 0.55, 0.15));
  return vec4(mix(vec3(g), vec3(0.62, 0.6, 0.85) * c.a, 0.35), c.a) * 0.2;
}
float map(vec3 p) {
  vec3 q = abs(p - vec3(0.0, -0.885, 0.0)) - vec3(0.79, 0.155, 0.29);
  return length(max(q, 0.0)) + min(max(q.x, max(q.y, q.z)), 0.0) - 0.07;
}
vec3 normal(vec3 p) {
  vec2 e = vec2(0.0015, 0.0);
  return normalize(vec3(map(p + e.xyy) - map(p - e.xyy), map(p + e.yxy) - map(p - e.yxy), map(p + e.yyx) - map(p - e.yyx)));
}
vec3 mirrored(vec3 p, vec3 r) {
  float t;
  vec4 k = pack(p, r, t);
  return env(r) * (1.0 - k.a) + k.rgb;
}
vec3 glass(vec3 p, vec3 rd) {
  vec3 n = normal(p), r = reflect(rd, n);
  float rim = pow(1.0 - max(dot(n, -rd), 0.0), 3.0);
  vec3 c = vec3(0.014, 0.014, 0.035) + mirrored(p, r) * (0.2 + 0.8 * rim);
  c += (vec3(0.55, 0.52, 0.9) * 0.13 + film(p.x * 0.3 + 0.55) * 0.05)
    * smoothstep(-1.12, -0.7, p.y) * (0.5 + 0.5 * smoothstep(-0.9, 0.5, p.x)) * step(0.5, n.z);
  // the slit, and its light on the glass
  float up = smoothstep(0.9, 0.99, n.y);
  float past = max(abs(p.x) - 0.53, 0.0);
  vec3 light = glow(p.x) * 0.7 + 0.35;
  c = mix(c, light * (0.1 + 1.25 * uRun), win(p.z, 0.028, 0.006) * win(p.x, 0.545, 0.006) * up);
  c += light * exp(-length(vec2(past, p.z)) * 9.0) * up * 0.65 * uRun;
  c += light * exp(-(length(vec2(past, 1.0)) - 1.0) * 9.0) * smoothstep(-0.8, TOP, p.y) * (1.0 - up) * 0.3 * uRun;
  return c + film(p.x * 0.35 + 0.2) * smoothstep(0.02, 0.3, n.y * (1.0 - n.y)) * 0.3;
}
void main() {
  // the camera looks down on it a little
  const float TILT = 0.17;
  vec2 v = at * vec2(uR.x / uR.y, 1.0) * 1.24;
  vec3 aim = vec3(0.0, -0.08, 0.0), ro = aim + 9.0 * vec3(0.0, sin(TILT), cos(TILT));
  vec3 f = normalize(aim - ro), side = vec3(1.0, 0.0, 0.0);
  vec3 rd = normalize(f * 9.0 + side * v.x + cross(side, f) * v.y);
  float tPack;
  vec4 k = pack(ro, rd, tPack);
  k += ghost(ro + rd * (-ro.z / rd.z)) * (1.0 - k.a) * (1.0 - uDone * (1.0 - smoothstep(0.35, 1.0, uOut)));
  vec3 c = k.rgb;
  float a = k.a;
  // the block only takes the lower part of the picture
  if (v.y < -0.35 && abs(v.x) < 1.0) {
    float t = 8.0;
    bool hit = false;
    for (int i = 0; i < 48; i++) {
      float d = map(ro + rd * t);
      if (d < 0.0012) { hit = true; break; }
      t += d;
      if (t > 11.0) break;
    }
    if (hit) {
      vec3 g = glass(ro + rd * t, rd);
      c = t > tPack ? g * (1.0 - k.a) + k.rgb : g;
      a = 1.0;
    }
  }
  // the light that rises from the slit
  vec3 p = ro + rd * (-ro.z / rd.z);
  float h = p.y - TOP;
  float rise = exp(-max(abs(p.x) - 0.5, 0.0) * 13.0) * (h > 0.0 ? exp(-h * 4.2) : exp(h * 24.0));
  c += (glow(p.x) * 0.75 + 0.2) * rise * (0.55 + 0.75 * soft(vec3(p.x * 9.0, uW * 0.25, h * 0.5))) * 0.42 * uRun * (1.0 - a * 0.45);
  c = mix(c, 1.0 - exp(-c * 1.35), 0.35);
  gl_FragColor = vec4(min(c, 1.0), clamp(a, 0.0, 1.0));
}`;
