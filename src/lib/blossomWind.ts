/**
 * The pack press of the sakura theme: petals blow in over a dish, lie down and turn into
 * the pack, from below up (drawn by pressPaint.ts).
 */
export const BLOSSOM_WIND = `precision highp float;
varying vec2 at;
uniform vec2 uR;
uniform float uP, uW, uRun, uDone, uOut;
uniform sampler2D uTex;
// the pack is 1 wide and stands at z = 0
const float TALL = 1.47826;
const float TOP = -0.66;
// how many petals lie on it
const vec2 PETALS = vec2(8.0, 12.0);
const vec3 ROSE = vec3(1.0, 0.55, 0.76);
const vec3 GOLD = vec3(1.0, 0.78, 0.66);
float hash(vec2 p) {
  vec3 q = fract(p.xyx * vec3(0.1031, 0.1030, 0.0973));
  q += dot(q, q.yzx + 33.33);
  return fract((q.x + q.y) * q.z);
}
float win(float x, float a, float s) { return smoothstep(a + s, a - s, abs(x)); }
mat2 turn(float a) { return mat2(cos(a), sin(a), -sin(a), cos(a)); }
// a cherry petal, 1 long, its notch up. Below 0 = inside
float petal(vec2 p) {
  p.x = abs(p.x);
  float w = 0.36 * sqrt(max(1.0 - pow(abs(p.y - 0.08) / 0.56, 2.2), 0.0)) * (1.0 - 0.28 * smoothstep(0.1, -0.5, p.y));
  return max(p.x - w, max(p.y - 0.5 + smoothstep(0.1, 0.0, p.x) * 0.12, -0.5 - p.y));
}
vec3 petalColor(vec2 p, float h) {
  vec3 c = mix(vec3(0.93, 0.38, 0.62), vec3(1.0, 0.8, 0.9), smoothstep(-0.5, 0.5, p.y + h * 0.4 - 0.2));
  return c * (0.86 + 0.14 * smoothstep(0.0, 0.05, abs(p.x))) + 0.06 * smoothstep(0.3, 0.0, abs(p.x - 0.12));
}
// a rosy studio with a big light above and one on each side
vec3 env(vec3 d) {
  vec3 c = mix(vec3(0.03, 0.008, 0.018), vec3(0.17, 0.06, 0.11), d.y * 0.5 + 0.5);
  if (d.y > 0.02) {
    vec2 q = d.xz / d.y;
    c += vec3(1.0, 0.9, 0.93) * win(q.x, 1.6, 0.4) * win(q.y - 0.35, 0.42, 0.14) * 1.3;
  }
  vec2 s = d.yz / max(abs(d.x), 0.02);
  return c + (d.x < 0.0 ? vec3(1.0, 0.66, 0.82) : vec3(0.9, 0.22, 0.5)) * win(s.x - 0.1, 1.4, 0.5) * win(s.y - 0.35, 0.22, 0.09);
}
vec4 print(vec2 uv) {
  return uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 ? vec4(0.0) : texture2D(uTex, uv);
}
// the pack that is still to come, faint
vec4 ghost(vec2 uv) {
  vec4 c = print(uv);
  return vec4(mix(vec3(dot(c.rgb, vec3(0.3, 0.55, 0.15))), ROSE * c.a, 0.5) * 0.16, c.a * 0.22);
}
vec4 pack(vec3 ro, vec3 rd, out float t) {
  t = -ro.z / rd.z;
  vec3 p = ro + rd * t;
  if (t <= 0.0 || p.y < TOP - 0.02 || abs(p.x) > 0.68) return vec4(0.0);
  vec2 rest = vec2(p.x + 0.5, (p.y - TOP) / TALL);
  vec2 uv = rest - vec2(0.0, (uDone * 0.05 + uOut * uOut * 0.7) / TALL);
  vec4 c = print(uv);
  if (uP < 0.9999) {
    vec2 g = uv * PETALS, cell = floor(g);
    float lies = 0.0, fresh = 0.0;
    vec3 color = vec3(0.0);
    for (int j = -1; j <= 1; j++) for (int i = -1; i <= 1; i++) {
      vec2 k = cell + vec2(i, j);
      if (k.x < 0.0 || k.x >= PETALS.x || k.y < 0.0 || k.y >= PETALS.y) continue;
      float h = hash(k + 3.1), h2 = hash(k + 9.7);
      // so long since it came
      float age = uP * 1.09 - 0.03 - (k.y + 0.5) / PETALS.y * 0.86 - h * 0.14;
      if (age < 0.0) continue;
      vec2 q = turn(h2 * 6.28) * (g - k - 0.5 - vec2(h - 0.5, h2 - 0.5) * 0.5) / 1.95;
      if (petal(q) > 0.0) continue;
      float f = smoothstep(0.2, 0.02, age);
      if (lies < 0.5 || f > fresh) {
        fresh = f;
        color = petalColor(q, h);
      }
      lies = 1.0;
    }
    float a = max(c.a, smoothstep(0.02, 0.35, fresh)) * lies;
    c = vec4(mix(c.rgb, color * a, smoothstep(0.0, 0.45, fresh) * 0.94) * lies, a);
  }
  c *= 1.0 - smoothstep(0.25, 1.0, uOut);
  return c + ghost(rest) * (1.0 - c.a) * (1.0 - uDone * (1.0 - smoothstep(0.35, 1.0, uOut)));
}
// a shallow dish of dark lacquer with a round golden rim
float map(vec3 p) {
  float r = length(p.xz);
  float bowl = max(abs(p.y + 0.93 - 0.16 * smoothstep(0.25, 0.95, r)) - 0.012, r - 0.78);
  return min(bowl, length(vec2(r - 0.785, p.y + 0.792)) - 0.024) * 0.8;
}
vec3 normal(vec3 p) {
  vec2 e = vec2(0.0015, 0.0);
  return normalize(vec3(map(p + e.xyy) - map(p - e.xyy), map(p + e.yxy) - map(p - e.yxy), map(p + e.yyx) - map(p - e.yyx)));
}
vec3 dish(vec3 p, vec3 rd) {
  vec3 n = normal(p), r = reflect(rd, n);
  float t, R = length(p.xz);
  vec4 k = pack(p, r, t);
  float rim = pow(1.0 - max(dot(n, -rd), 0.0), 3.0);
  vec3 c = vec3(0.126, 0.02, 0.062) + (env(r) * (1.0 - k.a) + k.rgb) * (0.16 + 0.64 * rim) + vec3(0.1, 0.024, 0.056) * max(n.z, 0.0);
  c += ROSE * exp(-R * 2.6) * 0.55 * uRun * max(n.y, 0.0);
  // (the rim is only a few pixels wide, a sharp reflection would flicker on it)
  vec3 gold = GOLD * vec3(0.6, 0.42, 0.44) * (0.45 + 1.5 * pow(max(n.y * 0.75 + n.z * 0.66, 0.0), 3.0));
  return mix(c, gold, smoothstep(0.755, 0.77, R));
}
void main() {
  // the camera looks down on it a little
  const float TILT = 0.17;
  vec2 v = at * vec2(uR.x / uR.y, 1.0) * 1.24;
  vec3 aim = vec3(0.0, -0.05, 0.0), ro = aim + 9.0 * vec3(0.0, sin(TILT), cos(TILT));
  vec3 f = normalize(aim - ro), side = vec3(1.0, 0.0, 0.0);
  vec3 rd = normalize(f * 9.0 + side * v.x + cross(side, f) * v.y);
  float tPack;
  vec4 k = pack(ro, rd, tPack);
  vec3 c = k.rgb;
  float a = k.a;
  // the dish only takes the lower part of the picture
  if (v.y < -0.45) {
    float t = 7.5;
    bool hit = false;
    for (int i = 0; i < 80; i++) {
      float d = map(ro + rd * t);
      if (d < 0.0012) { hit = true; break; }
      t += d * 0.85;
      if (t > 11.0) break;
    }
    if (hit) {
      vec3 m = dish(ro + rd * t, rd);
      c = t > tPack ? m * (1.0 - k.a) + k.rgb : m;
      a = 1.0;
    }
  }
  // the petals on their way to where the next ones lie down
  vec3 p = ro + rd * (-ro.z / rd.z);
  if (uRun > 0.01) for (int i = 0; i < 9; i++) {
    float n = float(i), h = hash(vec2(n, 4.0)), h2 = hash(vec2(n, 8.0));
    float way = fract(uW * (0.1 + 0.05 * h) + h2), left = 1.0 - way;
    float from = i < 5 ? -1.0 : 1.0;
    vec2 b = vec2((h - 0.5) * 0.86, TOP + uP * TALL + (h2 - 0.3) * 0.1);
    b += vec2(from * (left * left * 0.75 + 0.12 * sin(way * 7.0 + n) * left), left * (1.25 - uP * 0.9) * (0.55 + 0.45 * h));
    vec2 q = turn(uW * (h - 0.5) * 2.4 + n) * (p.xy - b) / 0.105;
    // it tumbles
    q.x /= 0.35 + 0.65 * abs(cos(uW * (0.7 + h) + n * 2.0));
    float there = smoothstep(0.04, -0.04, petal(q)) * smoothstep(0.0, 0.2, way) * smoothstep(1.0, 0.93, way) * uRun;
    there *= smoothstep(0.86, 0.8, abs(b.x));
    c = mix(c, petalColor(q, h), there);
    a = mix(a, 1.0, there);
  }
  c = mix(c, 1.0 - exp(-c * 1.35), 0.3);
  gl_FragColor = vec4(min(c, 1.0), clamp(a, 0.0, 1.0));
}`;
