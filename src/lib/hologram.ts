/**
 * The pack press of the cyberpunk theme: a black plate throws up a hologram of the pack,
 * from below it turns real (drawn by pressPaint.ts).
 */
export const HOLOGRAM = `precision highp float;
varying vec2 at;
uniform vec2 uR;
uniform float uP, uW, uRun, uDone, uOut;
uniform sampler2D uTex;
// the pack is 1 wide and stands at z = 0
const float TALL = 1.47826;
const float TOP = -0.66;
const vec3 CYAN = vec3(0.0, 0.86, 1.0);
const vec3 YELLOW = vec3(0.99, 0.92, 0.05);
const vec3 PINK = vec3(1.0, 0.14, 0.62);
float hash(vec2 p) {
  vec3 q = fract(p.xyx * vec3(0.1031, 0.1030, 0.0973));
  q += dot(q, q.yzx + 33.33);
  return fract((q.x + q.y) * q.z);
}
float win(float x, float a, float s) { return smoothstep(a + s, a - s, abs(x)); }
// a black studio: a pale light above, cyan from the left, pink from the right
vec3 env(vec3 d) {
  vec3 c = mix(vec3(0.006, 0.007, 0.01), vec3(0.05, 0.055, 0.075), d.y * 0.5 + 0.5);
  if (d.y > 0.02) {
    vec2 q = d.xz / d.y;
    c += vec3(1.0, 0.97, 0.86) * win(q.x, 1.6, 0.3) * win(q.y - 0.35, 0.4, 0.1) * 1.35;
  }
  vec2 s = d.yz / max(abs(d.x), 0.02);
  return c + (d.x < 0.0 ? CYAN : PINK * 0.9) * win(s.x - 0.1, 1.4, 0.4) * win(s.y - 0.35, 0.22, 0.07) * 1.1;
}
vec4 print(vec2 uv) {
  return uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 ? vec4(0.0) : texture2D(uTex, uv);
}
// the pack drawn in light
vec4 hologram(vec2 uv) {
  // now and then a row slips
  float tick = floor(uW * 7.0);
  float slip = step(0.93, hash(vec2(floor(uv.y * 26.0), tick))) * uRun;
  uv.x += (hash(vec2(tick, 3.0)) - 0.5) * 0.16 * slip;
  vec4 c = print(uv);
  vec2 e = vec2(0.007, 0.0), f = vec2(0.0, 0.00476);
  vec4 l = print(uv + e), r = print(uv - e), o = print(uv + f), u = print(uv - f);
  float line = clamp(length(l.rgb - r.rgb) * 0.7 + length(o.rgb - u.rgb) * 0.45 + abs(l.a - r.a) + abs(o.a - u.a), 0.0, 1.0);
  float rows = 0.72 + 0.28 * sin(uv.y * 230.0);
  float scan = exp(-abs(fract(uv.y - uW * 0.22) - 0.5) * 22.0);
  float grey = dot(c.rgb, vec3(0.3, 0.55, 0.15));
  vec3 light = CYAN * (line * 0.95 + c.a * (0.1 + 0.16 * scan + 0.1 * grey)) * rows;
  return vec4(light, max(line * 0.55, 0.22 * c.a)) * (0.35 + 0.65 * uRun);
}
vec4 pack(vec3 ro, vec3 rd, out float t) {
  t = -ro.z / rd.z;
  vec3 p = ro + rd * t;
  if (t <= 0.0 || p.y < TOP - 0.02) return vec4(0.0);
  vec2 uv = vec2(p.x + 0.5, (p.y - TOP) / TALL);
  vec2 lift = vec2(0.0, (uDone * 0.05 + uOut * uOut * 0.7) / TALL);
  vec4 c = print(uv - lift);
  float real = smoothstep(uP + 0.003, uP - 0.003, uv.y - lift.y);
  c.rgb += CYAN * c.a * exp(-max(uP - uv.y, 0.0) * 9.0) * 0.35 * uRun;
  c *= real * (1.0 - smoothstep(0.25, 1.0, uOut));
  // (the next one lights up while this one leaves)
  c += hologram(uv) * max(1.0 - real, smoothstep(0.35, 1.0, uOut)) * (1.0 - c.a);
  c.rgb += (CYAN * 0.7 + 0.35) * exp(-abs(uv.y - uP) * 60.0) * print(uv).a * uRun;
  return c;
}
// an eight-sided plate
float plate(vec3 p, vec3 b, float cut) {
  vec3 q = abs(p) - b;
  float box = length(max(q, 0.0)) + min(max(q.x, max(q.y, q.z)), 0.0);
  return max(box, (abs(p.x) + abs(p.z) - (b.x + b.z - cut)) * 0.7071);
}
float map(vec3 p) {
  return min(
    plate(p - vec3(0.0, -0.9, 0.0), vec3(0.8, 0.1, 0.42), 0.22),
    plate(p - vec3(0.0, -0.775, 0.0), vec3(0.64, 0.03, 0.27), 0.16)) - 0.008;
}
vec3 slope(vec3 p, float s) {
  vec2 e = vec2(s, 0.0);
  return vec3(map(p + e.xyy) - map(p - e.xyy), map(p + e.yxy) - map(p - e.yxy), map(p + e.yyx) - map(p - e.yyx));
}
vec3 metal(vec3 p, vec3 rd) {
  vec3 n = normalize(slope(p, 0.0012)), r = reflect(rd, n);
  float t;
  vec4 k = pack(p, r, t);
  float rim = pow(1.0 - max(dot(n, -rd), 0.0), 3.0);
  vec3 c = vec3(0.022, 0.024, 0.031) + (env(r) * (1.0 - k.a) + k.rgb) * (0.24 + 0.76 * rim);
  c += vec3(0.075, 0.082, 0.105) * max(n.z, 0.0) * (0.75 - 0.35 * n.x);
  // its edges catch the light
  float edge = smoothstep(0.05, 0.5, 1.0 - length(slope(p, 0.014)) / 0.028);
  c += mix(CYAN * 0.55 + 0.12, vec3(0.62, 0.64, 0.7), smoothstep(-0.7, 0.3, p.x)) * edge * 0.5;
  // the ring of light on top, and a line in front
  float up = step(0.5, n.y);
  float ring = abs(max(max(abs(p.x) - 0.545, abs(p.z) - 0.17), (abs(p.x) + abs(p.z) - 0.62) * 0.7071));
  c = mix(c, (CYAN * 0.8 + 0.25) * (0.1 + uRun), win(ring, 0.013, 0.006) * up * step(-0.8, p.y));
  c += CYAN * exp(-ring * 16.0) * 0.4 * uRun * up;
  return mix(c, YELLOW * 0.95, win(p.y + 0.9, 0.007, 0.004) * win(p.x, 0.3, 0.004) * step(0.5, n.z) * (0.3 + 0.7 * uRun));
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
  vec3 c = k.rgb;
  float a = k.a, clear = 1.0;
  // the plate only takes the lower part of the picture
  if (v.y < -0.45) {
    float t = 7.5;
    bool hit = false;
    for (int i = 0; i < 60; i++) {
      float d = map(ro + rd * t);
      if (d < 0.0012) { hit = true; break; }
      t += d * 0.9;
      if (t > 11.0) break;
    }
    if (hit) {
      vec3 m = metal(ro + rd * t, rd);
      c = t > tPack ? m * (1.0 - k.a) + k.rgb : m;
      a = 1.0;
      clear = step(tPack, t);
    }
  }
  // the light that rises from the ring
  vec3 p = ro + rd * (-ro.z / rd.z);
  float h = p.y + 0.745;
  float beam = win(p.x, mix(0.52, 0.6, clamp(h / 1.6, 0.0, 1.0)), 0.05) * step(0.0, h) * exp(-h * 2.6);
  c += CYAN * beam * (0.7 + 0.3 * sin(p.x * 60.0 + sin(uW * 0.7) * 2.0)) * 0.3 * uRun * clear;
  c = mix(c, 1.0 - exp(-c * 1.35), 0.3);
  gl_FragColor = vec4(min(c, 1.0), clamp(a, 0.0, 1.0));
}`;
