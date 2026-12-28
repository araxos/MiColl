/**
 * The pack press of the pyre theme: the pack burns backwards, sparks fall into a glowing
 * edge that climbs up and leaves it whole (drawn by pressPaint.ts).
 */
export const EMBER_SEAM = `precision highp float;
varying vec2 at;
uniform vec2 uR;
uniform float uP, uW, uRun, uDone, uOut;
uniform sampler2D uTex;
// the pack is 1 wide and stands at z = 0
const float TALL = 1.47826;
const float TOP = -0.66;
const vec3 RUBY = vec3(1.0, 0.08, 0.39);
const vec3 EMBER = vec3(1.0, 0.42, 0.22);
float hash(vec2 p) {
  vec3 q = fract(p.xyx * vec3(0.1031, 0.1030, 0.0973));
  q += dot(q, q.yzx + 33.33);
  return fract((q.x + q.y) * q.z);
}
float noise(vec2 p) {
  vec2 i = floor(p), f = fract(p);
  f = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), f.x), f.y);
}
float soft(vec2 p) { return noise(p) * 0.55 + noise(p * 2.1 + 3.7) * 0.29 + noise(p * 4.3 + 9.1) * 0.16; }
float win(float x, float a, float s) { return smoothstep(a + s, a - s, abs(x)); }
// a black studio: a pale light above, ruby from the left, embers from the right
vec3 env(vec3 d) {
  vec3 c = mix(vec3(0.008, 0.002, 0.004), vec3(0.07, 0.014, 0.03), d.y * 0.5 + 0.5);
  if (d.y > 0.02) {
    vec2 q = d.xz / d.y;
    c += vec3(1.0, 0.82, 0.87) * win(q.x, 1.6, 0.3) * win(q.y - 0.35, 0.36, 0.1) * 1.2;
  }
  vec2 s = d.yz / max(abs(d.x), 0.02);
  return c + (d.x < 0.0 ? RUBY : EMBER * 0.9) * win(s.x - 0.1, 1.4, 0.4) * win(s.y - 0.35, 0.22, 0.07) * 1.1;
}
vec4 print(vec2 uv) {
  return uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 ? vec4(0.0) : texture2D(uTex, uv);
}
// the pack that is still to come, faint
vec4 ghost(vec2 uv) {
  vec4 c = print(uv);
  return vec4(mix(vec3(dot(c.rgb, vec3(0.3, 0.55, 0.15))), RUBY * c.a * 0.6, 0.4) * 0.27, c.a * 0.3);
}
vec4 pack(vec3 ro, vec3 rd, out float t) {
  t = -ro.z / rd.z;
  vec3 p = ro + rd * t;
  if (t <= 0.0 || p.y < TOP - 0.02) return vec4(0.0);
  vec2 rest = vec2(p.x + 0.5, (p.y - TOP) / TALL);
  vec2 uv = rest - vec2(0.0, (uDone * 0.05 + uOut * uOut * 0.7) / TALL);
  vec4 c = print(uv);
  // how far above the burning edge
  float d = -1.0;
  if (uP < 0.9999) {
    d = uv.y - uP * 1.24 + 0.12;
    d -= (soft(vec2(uv.x * 5.0, uv.y * 3.0 + uW * 0.02)) - 0.5) * 0.2 + (noise(uv * vec2(38.0, 46.0)) - 0.5) * 0.022;
  }
  float whole = smoothstep(0.003, -0.003, d), below = max(-d, 0.0);
  float flicker = (0.65 + 0.7 * noise(vec2(uv.x * 14.0, uW * 1.3 + uv.y * 6.0))) * uRun;
  // charred behind the edge, and the edge glows
  c.rgb *= 1.0 - 0.75 * smoothstep(-0.13, -0.02, d) * (1.0 - uDone);
  c.rgb += c.a * (mix(RUBY, EMBER, 0.55) * exp(-below * 20.0) * 0.8 + vec3(1.0, 0.86, 0.62) * exp(-below * 95.0) * 1.3) * flicker;
  c *= whole * (1.0 - smoothstep(0.25, 1.0, uOut));
  vec4 g = ghost(rest);
  g.rgb += g.a * (RUBY * 0.7 + EMBER * 0.3) * exp(-max(d, 0.0) * 15.0) * 0.9 * flicker * (1.0 - whole);
  return c + g * (1.0 - c.a) * (1.0 - uDone * (1.0 - smoothstep(0.35, 1.0, uOut)));
}
// a slab of black glass
float map(vec3 p) {
  vec3 q = abs(p - vec3(0.0, -0.82, 0.0)) - vec3(0.71, 0.045, 0.27);
  return length(max(q, 0.0)) + min(max(q.x, max(q.y, q.z)), 0.0) - 0.03;
}
vec3 slope(vec3 p, float s) {
  vec2 e = vec2(s, 0.0);
  return vec3(map(p + e.xyy) - map(p - e.xyy), map(p + e.yxy) - map(p - e.yxy), map(p + e.yyx) - map(p - e.yyx));
}
vec3 slab(vec3 p, vec3 rd) {
  vec3 n = normalize(slope(p, 0.0015)), r = reflect(rd, n);
  float t;
  vec4 k = pack(p, r, t);
  float rim = pow(1.0 - max(dot(n, -rd), 0.0), 3.0);
  vec3 c = vec3(0.022, 0.008, 0.013) + (env(r) * (1.0 - k.a) + k.rgb) * (0.24 + 0.76 * rim);
  c += vec3(0.085, 0.03, 0.046) * max(n.z, 0.0) * (0.8 - 0.3 * n.x);
  float edge = smoothstep(0.05, 0.5, 1.0 - length(slope(p, 0.014)) / 0.028);
  c += mix(RUBY * 0.7 + 0.1, vec3(0.8, 0.5, 0.55), smoothstep(-0.7, 0.3, p.x)) * edge * 0.4;
  // embers in the cracks on top, and in front a line that shows how far it is
  float up = step(0.5, n.y);
  float crack = abs(noise(p.xz * vec2(7.0, 9.0) + 2.0) - 0.5) + abs(noise(p.xz * vec2(15.0, 17.0)) - 0.5) * 0.25;
  float glow = smoothstep(0.1, 0.0, crack) * exp(-pow(abs(p.x) / 0.62, 6.0));
  c += (mix(RUBY, EMBER, 0.6) * glow * 1.1 + RUBY * 0.16 * exp(-abs(p.z) * 6.0)) * up
    * (0.15 + 0.85 * uRun) * (0.7 + 0.6 * noise(vec2(p.x * 5.0, uW * 0.9)));
  float line = win(p.y + 0.82, 0.007, 0.004) * win(p.x, 0.5 * max(uP, 0.03), 0.004) * step(0.5, n.z);
  return mix(c, RUBY * 1.1 + 0.12, line * (0.35 + 0.65 * max(uRun, uDone)));
}
void main() {
  // the camera looks down on it a little
  const float TILT = 0.17;
  vec2 v = at * vec2(uR.x / uR.y, 1.0) * 1.24;
  vec3 aim = vec3(0.0, -0.04, 0.0), ro = aim + 9.0 * vec3(0.0, sin(TILT), cos(TILT));
  vec3 f = normalize(aim - ro), side = vec3(1.0, 0.0, 0.0);
  vec3 rd = normalize(f * 9.0 + side * v.x + cross(side, f) * v.y);
  float tPack;
  vec4 k = pack(ro, rd, tPack);
  vec3 c = k.rgb;
  float a = k.a;
  // the slab only takes the lower part of the picture
  if (v.y < -0.45) {
    float t = 7.5;
    bool hit = false;
    for (int i = 0; i < 48; i++) {
      float d = map(ro + rd * t);
      if (d < 0.0012) { hit = true; break; }
      t += d;
      if (t > 11.0) break;
    }
    if (hit) {
      vec3 m = slab(ro + rd * t, rd);
      c = t > tPack ? m * (1.0 - k.a) + k.rgb : m;
      a = 1.0;
    }
  }
  // the sparks fall back into the edge
  vec3 p = ro + rd * (-ro.z / rd.z);
  if (uRun > 0.01) for (int i = 0; i < 14; i++) {
    float n = float(i), h = hash(vec2(n, 2.0)), h2 = hash(vec2(n, 7.0));
    float way = fract(uW * (0.13 + 0.12 * h) + h2 * 3.0), left = 1.0 - way;
    vec2 b = vec2((h2 - 0.5) * 1.05 + 0.06 * sin(uW * 1.3 + n * 2.0) * left, TOP + uP * TALL - 0.05 + left * 0.75 * (0.5 + 0.5 * h));
    float d = length((p.xy - b) * vec2(1.0, 0.75));
    c += mix(RUBY, EMBER, h) * (exp(-d * 150.0) * 2.2 + exp(-d * 38.0) * 0.14) * sin(way * 3.14) * uRun;
  }
  c = mix(c, 1.0 - exp(-c * 1.35), 0.3);
  gl_FragColor = vec4(min(c, 1.0), clamp(a, 0.0, 1.0));
}`;
