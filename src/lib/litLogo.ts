/**
 * The pack press of the plain themes: the black pack is there already, its logo is dark glass
 * and fills with the theme's two colours (drawn by pressPaint.ts).
 */
export const LIT_LOGO = `precision highp float;
varying vec2 at;
uniform vec2 uR;
uniform float uP, uW, uRun, uDone, uOut;
uniform vec3 uA, uB;
uniform sampler2D uTex;
// the pack is 1 wide and stands at z = 0
const float TALL = 1.47826;
const float TOP = -0.66;
float win(float x, float a, float s) { return smoothstep(a + s, a - s, abs(x)); }
// the theme's two colours, from left to right
vec3 tint(float x) { return mix(uA, uB, smoothstep(-0.6, 0.6, x)); }
float lit() { return max(uRun, uDone); }
// a black studio: a white light above, the two colours from the sides
vec3 env(vec3 d) {
  vec3 c = mix(vec3(0.010), vec3(0.075, 0.075, 0.085), d.y * 0.5 + 0.5);
  if (d.y > 0.02) {
    vec2 q = d.xz / d.y;
    c += win(q.x, 1.6, 0.4) * win(q.y - 0.35, 0.38, 0.12) * 1.15;
  }
  vec2 s = d.yz / max(abs(d.x), 0.02);
  return c + (d.x < 0.0 ? uA : uB) * win(s.x - 0.1, 1.4, 0.4) * win(s.y - 0.35, 0.22, 0.07) * 0.95;
}
vec4 print(vec2 uv) {
  return uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 ? vec4(0.0) : texture2D(uTex, uv);
}
// the pack with its logo lit up to \`level\`
vec4 lamp(vec2 uv, float level, float glow) {
  vec4 c = print(uv);
  float colour = max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b));
  float logo = smoothstep(0.30, 0.46, colour), shine = colour * (1.0 - logo);
  float grey = dot(c.rgb, vec3(0.3, 0.55, 0.15));
  vec3 dark = mix(vec3(grey), vec3(0.085, 0.085, 0.095) + grey * grey * 0.16, logo) * mix(1.0, 0.55, min(shine * 3.0, 1.0));
  // (a little of the light reaches up over its edge)
  dark += shine * c.rgb * exp(-max(uv.y - level, 0.0) * 9.0) * 0.8 * lit() * glow;
  c.rgb = mix(dark, c.rgb * (1.0 + 0.10 * uRun * logo), smoothstep(level + 0.004, level - 0.004, uv.y));
  c.rgb += logo * c.a * (tint(uv.x - 0.5) * 0.6 + 0.5) * exp(-abs(uv.y - level) * 110.0) * uRun * glow;
  return c;
}
vec4 pack(vec3 ro, vec3 rd, out float t) {
  t = -ro.z / rd.z;
  vec3 p = ro + rd * t;
  if (t <= 0.0 || p.y < TOP - 0.09) return vec4(0.0);
  vec2 rest = vec2(p.x + 0.5, (p.y - TOP) / TALL);
  vec2 uv = rest - vec2(0.0, (uDone * 0.05 + uOut * uOut * 0.7) / TALL);
  // the logo is only in the middle of the pack
  float level = uP <= 0.0 ? -1.0 : uP >= 0.9999 ? 2.0
    : mix(0.32, 0.725, uP) + (sin(uv.x * 17.0 + uW * 1.6) * 0.0045 + sin(uv.x * 31.0 - uW * 1.1) * 0.0025) * uRun;
  vec4 c = lamp(uv, level, 1.0) * (1.0 - smoothstep(0.25, 1.0, uOut));
  // the next one, still dark
  if (uOut > 0.0) c += lamp(rest, -1.0, 0.0) * smoothstep(0.35, 1.0, uOut) * (1.0 - c.a);
  return c;
}
// a round black stand
float map(vec3 p) {
  p.y += 0.86;
  vec2 d = vec2(length(p.xz) - 0.70, abs(p.y) - 0.06) + 0.035;
  return length(max(d, 0.0)) + min(max(d.x, d.y), 0.0) - 0.035;
}
vec3 stand(vec3 p, vec3 rd) {
  vec2 e = vec2(0.0015, 0.0);
  vec3 n = normalize(vec3(map(p + e.xyy) - map(p - e.xyy), map(p + e.yxy) - map(p - e.yxy), map(p + e.yyx) - map(p - e.yyx)));
  vec3 r = reflect(rd, n);
  float t;
  vec4 k = pack(p, r, t) * 0.45;
  float rim = pow(1.0 - max(dot(n, -rd), 0.0), 3.0);
  vec3 c = vec3(0.020, 0.020, 0.024) + (env(r) * (1.0 - k.a) + k.rgb) * (0.20 + 0.8 * rim);
  c += vec3(0.080, 0.080, 0.092) * max(n.z, 0.0) * (0.85 + 0.4 * n.y);
  // the ring of light on it
  float up = step(0.5, n.y), ring = length(p.xz) - 0.575;
  c = mix(c, tint(p.x) * (0.12 + lit()) + 0.12 * lit(), win(ring, 0.012, 0.006) * up);
  return c + tint(p.x) * exp(-abs(ring) * 13.0) * 0.34 * lit() * up;
}
void main() {
  // the camera looks down on it a little
  const float TILT = 0.17;
  vec2 v = at * vec2(uR.x / uR.y, 1.0) * 1.24;
  vec3 aim = vec3(0.0, -0.02, 0.0), ro = aim + 9.0 * vec3(0.0, sin(TILT), cos(TILT));
  vec3 f = normalize(aim - ro), side = vec3(1.0, 0.0, 0.0);
  vec3 rd = normalize(f * 9.0 + side * v.x + cross(side, f) * v.y);
  float tPack;
  vec4 k = pack(ro, rd, tPack);
  vec3 c = k.rgb;
  float a = k.a;
  // the stand only takes the lower part of the picture
  if (v.y < -0.45) {
    float t = 7.5;
    bool hit = false;
    for (int i = 0; i < 56; i++) {
      float d = map(ro + rd * t);
      if (d < 0.0012) { hit = true; break; }
      t += d;
      if (t > 11.0) break;
    }
    if (hit) {
      vec3 m = stand(ro + rd * t, rd);
      c = t > tPack ? m * (1.0 - k.a) + k.rgb : m;
      a = 1.0;
    }
  }
  // the ring's light in the air
  vec3 p = ro + rd * (-ro.z / rd.z);
  vec2 edge = smoothstep(vec2(1.0), vec2(0.80, 0.88), abs(at));
  float h = p.y + 0.80;
  c += tint(p.x) * win(p.x, 0.50, 0.12) * step(0.0, h) * exp(-h * 4.5) * 0.20 * uRun * (1.0 - a * 0.6) * edge.x * edge.y;
  c = mix(c, 1.0 - exp(-c * 1.35), 0.3);
  gl_FragColor = vec4(clamp(c, 0.0, 1.0), clamp(a, 0.0, 1.0));
}`;
