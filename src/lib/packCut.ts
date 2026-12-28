/**
 * The light of a pack that's being cut open: the edge behind the blade, the blade itself and
 * what flies off, different in every theme. PackCut.tsx moves the pack and calls `draw` once
 * a frame. Lengths are in widths of the pack, 0 / 0 is where the cut starts.
 */

/** Where the cut runs, in widths of the pack from its top (its height is 340 / 230). */
export const CUT_AT = 0.178;

const SKINS = ["std", "iridescent", "cyberpunk", "sakura", "corruptruby"] as const;
/** How uneven the edge is: light cuts straight, fire doesn't. */
const ROUGH = [0.005, 0, 0, 0.003, 0.012];
const skinId = (skin: string) => Math.max(0, SKINS.indexOf(skin as (typeof SKINS)[number]));

/** The cut's height at u (0..1), the same in the shader (edge). */
export function cutEdge(skin: string, u: number): number {
  return ROUGH[skinId(skin)] * (Math.sin(u * 23 + 1) * 0.5 + Math.sin(u * 57 + 2.3) * 0.3 + Math.sin(u * 131) * 0.2);
}
/** Where the strip is burnt away at the height v, the same in the shader (front). */
export function burnFront(v: number): number {
  return 0.03 * (Math.sin(v * 47 + 1) * 0.75 + Math.sin(v * 118) * 0.25);
}

export interface CutState {
  /** The pack in the canvas' host, in CSS pixels: its cut's left end and its width. */
  x: number;
  y: number;
  w: number;
  /** How far it's cut (0..1) and how fast right now (widths per second). */
  cut: number;
  speed: number;
  /** The blade is at work (0..1). */
  heat: number;
  /** How steep the cut part of the strip stands off. */
  lift: number;
  /** Pyre: how much of the strip is ashes. */
  burnt: number;
  /** The light when it's through, fades by itself. */
  flash: number;
  /** The hint where to cut (0..1). */
  hint: number;
  /** All of it, to fade out. */
  gone: number;
}

const HEAD = `#version 300 es
precision highp float;
`;

const SEAM_VERT = `${HEAD}
in vec2 aAt;
uniform vec4 uBox;
uniform vec2 uSize, uFrom, uTo;
out vec2 vQ;
void main() {
  vQ = mix(uFrom, uTo, aAt);
  vec2 c = (uBox.xy + vQ * uBox.z) / uSize * 2.0 - 1.0;
  gl_Position = vec4(c.x, -c.y, 0.0, 1.0);
}`;

const SEAM_FRAG = `${HEAD}
in vec2 vQ;
out vec4 o;
uniform float uCut, uT, uSpeed, uHeat, uLift, uBurnt, uFlash, uHint, uGone, uRough;
uniform int uSkin;
uniform float uSince[33];
uniform vec3 uTint;
uniform vec2 uFrom, uTo;

float hash(vec2 p) {
  vec3 q = fract(vec3(p.xyx) * 0.1031);
  q += dot(q, q.yzx + 33.33);
  return fract((q.x + q.y) * q.z);
}
float noise(vec2 p) {
  vec2 i = floor(p), f = fract(p);
  f = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash(i), hash(i + vec2(1, 0)), f.x), mix(hash(i + vec2(0, 1)), hash(i + vec2(1, 1)), f.x), f.y);
}
float cloud(vec2 p) {
  float v = 0.0, a = 0.5;
  for (int i = 0; i < 4; i++) { v += a * noise(p); p = mat2(1.6, 1.2, -1.2, 1.6) * p; a *= 0.5; }
  return v;
}
float edge(float u) { return uRough * (sin(u * 23.0 + 1.0) * 0.5 + sin(u * 57.0 + 2.3) * 0.3 + sin(u * 131.0) * 0.2); }
float front(float v) { return 0.03 * (sin(v * 47.0 + 1.0) * 0.75 + sin(v * 118.0) * 0.25); }
float since(float u) {
  float f = clamp(u, 0.0, 1.0) * 32.0;
  int i = int(f);
  return mix(uSince[i], uSince[min(i + 1, 32)], fract(f));
}
vec3 film(float x) { return 0.6 + 0.4 * cos(6.2832 * (vec3(0.0, 0.33, 0.67) + x)); }
vec3 fire(float x) {
  vec3 c = mix(vec3(0.32, 0.0, 0.07), vec3(1.0, 0.07, 0.24), smoothstep(0.0, 0.4, x));
  c = mix(c, vec3(1.0, 0.46, 0.24), smoothstep(0.38, 0.72, x));
  return mix(c, vec3(1.0, 0.94, 0.78), smoothstep(0.7, 1.0, x));
}

void main() {
  float u = vQ.x, y = vQ.y - edge(clamp(vQ.x, 0.0, 1.0));
  bool begun = uCut > 0.001;
  // the cut so far, how long ago it was made here, and the way to it
  float in_ = begun ? smoothstep(uCut + 0.004, uCut - 0.004, u) * smoothstep(-0.004, 0.004, u) : 0.0;
  float ago = since(min(u, uCut));
  float dl = length(vec2(max(max(-u, u - uCut), 0.0), y));
  vec2 q = vec2(u - uCut, y);
  float tip = length(q), power = 1.0 + 0.5 * min(uSpeed, 3.0);
  float on = begun ? 1.0 : 0.0;
  // the strip stands off: one sees into the pack
  float top = -(uCut - u) * uLift;
  // light from in there fans out over it, soft at its sides
  float high = max(-y, 0.0), from = uCut * 0.5 + (u - uCut * 0.5) / (1.0 + 1.5 * high / (0.25 + uCut));
  float side_ = 0.02 + 0.3 * high;
  float sides = smoothstep(-0.2 * side_, side_, from) * smoothstep(uCut + 0.1 * side_, uCut - side_, from) * step(0.001, uCut);
  float streak = noise(vec2(from * 13.0, uT * 0.5)) * noise(vec2(from * 31.0, uT * 0.8 + 7.0));
  float open_ = smoothstep(0.0, 0.07, uCut * uLift), above = smoothstep(top + 0.02, top - 0.02, y);
  // (the strip is in the light's way)
  float ray = 2.4 * streak * sides * exp(-high * 4.6) * open_ * above * mix(0.3, 1.0, smoothstep(top - ${CUT_AT.toFixed(3)} + 0.015, top - ${CUT_AT.toFixed(3)} - 0.015, y));
  float gap = sides * smoothstep(0.002, -0.004, y) * (1.0 - above) * exp(-high * 15.0) * (0.75 + 1.5 * streak);

  vec3 c = vec3(0.0), dark = vec3(0.02, 0.01, 0.015), tint = uTint;
  // cover: how much of what lies under it can't be seen any more
  float cover = 0.0, solid = 0.35;

  if (uSkin == 1) {
    // a thin blade of light in every colour of mother-of-pearl
    solid = 0.95;
    float hot = exp(-ago * 1.5);
    vec3 f = film(u * 1.5 - uT * 0.16 + y * 2.5);
    tint = f;
    c += on * mix(f, vec3(1.0), 0.75 * exp(-dl * 420.0)) * (exp(-dl * 230.0) * (0.75 + 1.2 * hot) + exp(-dl * 30.0) * (0.07 + 0.4 * hot));
    c += mix(film(u * 1.1 + uT * 0.1 - y * 4.0), vec3(1.0), 0.35) * gap * 1.1 + f * ray * 0.9;
    vec2 d = normalize(vec2(-0.34 - 0.1 * min(uSpeed, 2.0), 1.0));
    float along = dot(q, d), side = dot(q, vec2(d.y, -d.x));
    vec3 split = vec3(exp(-abs(side - 0.0055) * 210.0), exp(-abs(side) * 210.0), exp(-abs(side + 0.0055) * 210.0));
    float len = exp(-abs(along) * (along < 0.0 ? 2.1 : 4.6)) * smoothstep(-1.15, -0.6, vQ.y);
    c += on * uHeat * power * len * (split * mix(vec3(1.0), film(along * 1.3 + uT * 0.25), 0.55) * 1.1 + exp(-abs(side) * 700.0) + film(along + 0.2) * exp(-abs(side) * 34.0) * 0.16);
    c += on * uHeat * (vec3(1.0) * exp(-tip * 60.0) * 1.6 + film(tip * 5.0 - uT * 0.3) * exp(-tip * 13.0) * 0.55);
  } else if (uSkin == 2) {
    // a laser: white, cyan, then the edge cools down to magenta
    float hot = exp(-ago * 2.4);
    vec3 cyan = vec3(0.0, 0.9, 1.0), pink = vec3(1.0, 0.1, 0.78);
    vec3 e = mix(mix(pink, cyan, hot), vec3(1.0), exp(-ago * 9.0));
    tint = mix(pink, cyan, 0.5 + 0.5 * sin(u * 9.0 + uT * 2.0));
    c += on * mix(e, vec3(1.0), 0.6 * exp(-dl * 500.0)) * (exp(-dl * 240.0) * (0.7 + 1.3 * hot) + exp(-dl * 36.0) * (0.08 + 0.45 * hot));
    c += mix(cyan, pink, smoothstep(0.0, uCut + 0.01, u)) * gap * (0.75 + 0.35 * step(0.5, fract(y * 90.0 + uT * 3.0))) + tint * ray * 0.7;
    float beat = 0.82 + 0.18 * noise(vec2(uT * 55.0, 1.0));
    float beam = smoothstep(0.004, -0.004, y) * smoothstep(-1.15, -0.5, vQ.y);
    c += on * uHeat * beat * beam * (vec3(1.0) * exp(-abs(q.x) * 420.0) * 1.7 + cyan * exp(-abs(q.x) * 95.0) * 0.75 + cyan * exp(-abs(q.x) * 22.0) * 0.09);
    c += on * uHeat * beat * (vec3(1.0) * exp(-tip * 55.0) * 2.0 + cyan * exp(-tip * 15.0) * 0.6 + cyan * exp(-abs(y) * 260.0 - abs(q.x) * 6.0) * 0.8);
    // the picture slips where the beam is
    float row = floor(vQ.y * 78.0), tick = floor(uT * 17.0), n = hash(vec2(row, tick));
    float bar = step(0.86, n) * step(abs(u - uCut + 0.12 * (hash(vec2(tick, row + 3.0)) - 0.3)), 0.05 + 0.17 * hash(vec2(row + 9.0, tick))) * smoothstep(0.32, 0.05, abs(y));
    c += on * uHeat * bar * (n > 0.93 ? pink : cyan) * 0.5;
  } else if (uSkin == 3) {
    // a slash, light and rosy
    solid = 0.8;
    float hot = exp(-ago * 1.4);
    vec3 rose = vec3(1.0, 0.38, 0.66), pale = vec3(1.0, 0.93, 0.97);
    tint = mix(rose, pale, 0.35);
    c += on * mix(rose, pale, exp(-dl * 110.0)) * (exp(-dl * 220.0) * (0.75 + 1.1 * hot) + exp(-dl * 24.0) * (0.08 + 0.42 * hot));
    c += mix(rose, pale, 0.7 * exp(-high * 20.0)) * gap * 1.5 + mix(rose, pale, 0.25) * ray * 1.15;
    float R = 0.42;
    float arc = abs(length(q - vec2(-R * 0.94, R * 0.34)) - R);
    float near = exp(-tip * tip * 11.0);
    c += on * uHeat * power * near * (pale * exp(-arc * (150.0 + 900.0 * tip)) * 1.5 + rose * exp(-arc * 38.0) * 0.32);
    c += on * uHeat * (pale * exp(-tip * 52.0) * 1.5 + rose * exp(-tip * 12.0) * 0.5);
  } else if (uSkin == 4) {
    // it burns: the edge glows and chars, the strip goes up in flames
    float hot = exp(-ago * 0.75), n = noise(vec2(u * 34.0, vQ.y * 34.0)), live = 0.55 + 0.75 * noise(vec2(u * 15.0, uT * 1.7));
    tint = vec3(1.0, 0.12, 0.27);
    float below = step(0.0, y) * in_;
    cover = below * smoothstep(0.035 + 0.075 * n, 0.0, y) * (1.0 - 0.35 * hot * exp(-y * 60.0));
    float line = exp(-abs(y - 0.002) * 150.0) * in_, crack = pow(1.0 - abs(2.0 * cloud(vec2(u * 26.0, vQ.y * 26.0)) - 1.0), 7.0);
    c += fire(clamp(0.35 + 0.75 * hot * live, 0.0, 1.0)) * line * (0.4 + 1.5 * hot) * live;
    c += fire(0.45) * below * crack * exp(-y * 26.0) * (0.25 + 1.3 * hot) * live;
    // where the strip burns away, from the left
    float inStrip = smoothstep(-${CUT_AT.toFixed(3)} - 0.004, -${CUT_AT.toFixed(3)} + 0.004, vQ.y) * step(y, 0.0);
    float d2 = u - uBurnt - front(vQ.y), left = step(uBurnt, uCut + 0.05) * on;
    cover = max(cover, left * inStrip * in_ * step(0.0, d2) * smoothstep(0.05 + 0.06 * n, 0.0, d2));
    c += left * inStrip * smoothstep(-0.004, 0.004, u) * smoothstep(1.004, 0.996, u) * (fire(0.42 + 0.45 * live * n) * (exp(-abs(d2) * 90.0) * 1.3 + exp(-abs(d2) * 24.0) * 0.35) + fire(0.4) * crack * exp(-max(d2, 0.0) * 30.0) * step(0.0, d2) * in_ * 1.2);
    // flames
    float up = -y, at = exp(-q.x * q.x * 70.0) * uHeat, seat = max(exp(-pow((u - uBurnt) * 7.0, 2.0)) * left, 0.0);
    float lick = cloud(vec2(u * 11.0 + 0.4 * sin(uT * 2.0 + vQ.y * 9.0), vQ.y * 6.5 + uT * 3.1));
    // (ragged at its sides, narrower further up)
    float swing = u + (lick - 0.5) * min(up * 2.4, 0.2), thin = 0.35 * max(up, 0.0);
    float wide = smoothstep(uCut + 0.05 - thin, uCut - 0.03 - thin, swing) * smoothstep(-0.05 + thin, 0.03 + thin, swing);
    float tall = (0.035 + 0.13 * hot * exp(-ago * 0.7) + 0.2 * at * power + 0.17 * seat) * (0.55 + 0.9 * noise(vec2(u * 7.0, uT * 1.3)));
    float fl = on * wide * smoothstep(-0.012, 0.012, up) * smoothstep(0.0, 0.85, 1.0 - up / tall + (lick - 0.5) * 2.1) * step(up, tall * 2.2);
    fl *= smoothstep(tall * 2.2, tall * 0.9, up);
    c += fire(clamp(fl * (0.3 + 0.62 * lick) + 0.12 * exp(-up * 40.0), 0.0, 1.0)) * fl * 1.7;
    c += on * uHeat * (fire(1.0) * exp(-tip * 50.0) * 1.7 + fire(0.45) * exp(-tip * 9.0) * 0.55);
    c += tint * on * exp(-dl * 12.0) * 0.16 * (0.4 + hot);
  } else {
    // light breaks out in the theme's own colour
    float hot = exp(-ago * 1.6);
    vec3 pale = mix(uTint, vec3(1.0), 0.75);
    c += on * mix(uTint, vec3(1.0), 0.9 * exp(-dl * 90.0)) * (exp(-dl * 220.0) * (0.7 + 1.2 * hot) + exp(-dl * 26.0) * (0.08 + 0.45 * hot));
    c += mix(uTint, pale, 0.65 * exp(-high * 22.0)) * gap * 1.7 + mix(uTint, pale, 0.12) * ray * 1.7;
    float star = exp(-abs(q.y) * 230.0 - abs(q.x) * 6.0) + exp(-abs(q.x) * 230.0 - abs(q.y) * 6.0);
    c += on * uHeat * power * (pale * star * 0.9 + vec3(1.0) * exp(-tip * 55.0) * 1.6 + uTint * exp(-tip * 11.0) * 0.6);
  }

  // the way that's still to go, and a light that runs along it
  float inside = smoothstep(0.0, 0.03, u) * smoothstep(1.0, 0.97, u);
  float ahead = inside * smoothstep(uCut, uCut + 0.03, u);
  float dash = smoothstep(0.32, 0.38, abs(fract(u * 34.0) - 0.5));
  float ly = abs(y);
  cover = max(cover, uHint * ahead * dash * smoothstep(0.0045, 0.002, abs(y - 0.0035)) * 0.45);
  c += uHint * ahead * dash * smoothstep(0.0042, 0.002, ly) * mix(tint, vec3(1.0), 0.7) * 0.75;
  float run = fract(uT * 0.42) * 1.7 - 0.2, k = u - max(run, uCut);
  c += uHint * inside * (exp(-ly * 210.0) * 1.3 + exp(-ly * 34.0) * 0.35) * exp(-k * k * 130.0) * smoothstep(uCut - 0.02, uCut + 0.05, run) * mix(tint, vec3(1.0), 0.55);
  c += uHint * (1.0 - on) * exp(-length(vec2(u, y)) * 42.0) * (0.6 + 0.4 * sin(uT * 4.0)) * mix(tint, vec3(1.0), 0.6) * 1.1;

  // through: the whole edge flares up
  float whole = length(vec2(max(max(-u, u - 1.0), 0.0), y));
  c += uFlash * (vec3(1.0) * exp(-whole * 46.0) * 1.7 + tint * exp(-whole * 7.5) * 0.9);

  // nothing ends at the border of the drawing
  vec2 e = smoothstep(vec2(0.0), vec2(0.18), min(vQ - uFrom, uTo - vQ));
  c = (1.0 - exp(-max(c, 0.0) * 1.35)) * e.x * e.y;
  float m = max(c.r, max(c.g, c.b));
  c += (hash(gl_FragCoord.xy) - 0.5) / 255.0 * step(0.004, m);
  o = vec4(c + dark * cover * (1.0 - m), max(cover, m * solid)) * uGone;
}`;

const BITS = 420;
const FIELDS = 9;
const BIT_VERT = `${HEAD}
in vec4 aPlace;
in vec4 aColor;
in float aKind;
uniform vec4 uBox;
uniform vec2 uSize;
uniform float uDpr;
out vec4 vColor;
out float vTurn;
flat out int vKind;
void main() {
  vec2 c = (uBox.xy + aPlace.xy * uBox.z) / uSize * 2.0 - 1.0;
  gl_Position = vec4(c.x, -c.y, 0.0, 1.0);
  gl_PointSize = aPlace.z * uBox.z;
  vTurn = aPlace.w;
  vColor = aColor;
  vKind = int(aKind);
}`;

const BIT_FRAG = `${HEAD}
in vec4 vColor;
in float vTurn;
flat in int vKind;
out vec4 o;
uniform float uGone;
void main() {
  vec2 p = gl_PointCoord * 2.0 - 1.0;
  float r = length(p), m, cover = 0.25;
  vec3 c = vColor.rgb;
  vec2 q = mat2(cos(vTurn), -sin(vTurn), sin(vTurn), cos(vTurn)) * p;
  if (vKind == 1) {
    // a spark, drawn out along its way
    m = smoothstep(0.14, 0.02, abs(q.y)) * smoothstep(1.0, 0.1, abs(q.x));
    c = mix(c, vec3(1.0), 0.55 * smoothstep(0.05, 0.0, abs(q.y)));
  } else if (vKind == 2) {
    // a petal, notched at its tip
    q.x /= 0.45 + 0.45 * abs(cos(vTurn * 0.7));
    float w = 0.62 * sqrt(max(1.0 - q.y * q.y, 0.0)) * (0.75 + 0.35 * q.y) - 0.16 * smoothstep(0.55, 0.95, q.y) * (1.0 - min(abs(q.x) * 5.0, 1.0));
    m = smoothstep(0.0, 0.12, w - abs(q.x)) * step(abs(q.y), 0.96);
    c = mix(vec3(0.95, 0.42, 0.65), vec3(1.0, 0.9, 0.95), clamp(q.y * 0.5 + 0.55, 0.0, 1.0));
    cover = 1.0;
  } else if (vKind == 3) {
    // a glint with four points
    m = exp(-r * r * 26.0) + (exp(-abs(p.x) * 26.0) * exp(-abs(p.y) * 4.5) + exp(-abs(p.y) * 26.0) * exp(-abs(p.x) * 4.5)) * 0.8;
    m *= smoothstep(1.0, 0.6, r);
    c = mix(c, vec3(1.0), 0.6 * exp(-r * r * 30.0));
    cover = 0.8;
  } else if (vKind == 4) {
    // a shred of foil that turns in the light
    float flat_ = 0.12 + 0.4 * abs(cos(vTurn * 1.7));
    m = smoothstep(flat_ + 0.08, flat_, abs(q.y) + 0.12 * q.x) * smoothstep(0.75, 0.66, abs(q.x));
    c = mix(c * 0.55, vec3(1.0), pow(abs(sin(vTurn * 1.7 + 0.6)), 6.0));
    cover = 1.0;
  } else if (vKind == 5) {
    // smoke
    m = smoothstep(1.0, 0.0, r) * 0.5;
    cover = 1.0;
  } else {
    m = exp(-r * r * 7.0) * smoothstep(1.0, 0.7, r) * 1.3;
    c = mix(c, vec3(1.0, 0.95, 0.85), 0.6 * exp(-r * r * 30.0));
  }
  m *= vColor.a * uGone;
  o = vec4(c * m, m * cover);
}`;

interface Bit {
  x: number;
  y: number;
  vx: number;
  vy: number;
  size: number;
  turn: number;
  spin: number;
  age: number;
  life: number;
  kind: number;
  color: number[];
  /** Pull down, and how much the air holds it. */
  fall: number;
  drag: number;
  sway: number;
}

const between = (a: number, b: number) => a + (b - a) * Math.random();

/** One piece that flies off at x (0..1), `power` = how hard. */
function bit(skin: number, x: number, y: number, power: number, tint: number[]): Bit {
  const b: Bit = {
    x, y, vx: between(-0.25, 0.25), vy: between(-0.5, -0.1) * power, size: 0.03, turn: between(0, 6.3), spin: between(-3, 3),
    age: 0, life: between(0.5, 1.1), kind: 0, color: tint, fall: 0, drag: 1.6, sway: 0,
  };
  if (skin === 1) {
    const h = Math.random();
    b.kind = Math.random() < 0.7 ? 3 : 0;
    b.color = [0, 0.33, 0.67].map((k) => 0.66 + 0.34 * Math.cos(6.283 * (k + h)));
    b.size = b.kind === 3 ? between(0.03, 0.1) : between(0.012, 0.03);
    b.vy = between(-0.42, 0.12) * power;
    b.life = between(0.7, 1.7);
    b.drag = 2.4;
  } else if (skin === 2) {
    const a = between(-2.9, -0.25);
    const v = between(0.5, 1.9) * power;
    b.kind = 1;
    b.vx = Math.cos(a) * v - 0.3;
    b.vy = Math.sin(a) * v * 0.7;
    b.size = between(0.03, 0.085);
    b.fall = 3.4;
    b.life = between(0.25, 0.75);
    b.color = Math.random() < 0.72 ? [0.25, 0.95, 1] : [1, 0.2, 0.8];
    b.drag = 0.6;
  } else if (skin === 3) {
    b.kind = Math.random() < 0.82 ? 2 : 0;
    b.vx = between(-0.5, 0.45) * power;
    b.vy = between(-0.75, -0.12) * power;
    b.size = b.kind === 2 ? between(0.028, 0.066) : between(0.015, 0.035);
    b.fall = 0.42;
    b.drag = 2.1;
    b.sway = between(0.15, 0.5);
    b.life = between(1.3, 2.8);
    b.color = [1, 0.62, 0.8];
  } else if (skin === 4) {
    const smoke = Math.random() < 0.16;
    b.kind = smoke ? 5 : 0;
    b.vx = between(-0.12, 0.16);
    b.vy = between(-0.75, -0.2) * power;
    b.size = smoke ? between(0.12, 0.26) : between(0.01, 0.028);
    // (the smoke comes from above the flames)
    if (smoke) b.y -= between(0.26, 0.4);
    b.color = smoke ? [0.1, 0.045, 0.06] : Math.random() < 0.6 ? [1, 0.42, 0.2] : [1, 0.14, 0.26];
    b.fall = smoke ? -0.1 : -0.25;
    b.sway = between(0.1, 0.5);
    b.drag = 0.9;
    b.life = smoke ? between(1, 2) : between(0.6, 1.7);
  } else {
    b.kind = Math.random() < 0.45 ? 4 : 0;
    b.vx = between(-0.6, 0.35) * power;
    b.vy = between(-0.85, -0.2) * power;
    b.size = b.kind === 4 ? between(0.02, 0.05) : between(0.012, 0.03);
    b.fall = 1.5;
    b.spin = between(-9, 9);
    b.life = between(0.7, 1.5);
  }
  return b;
}

function program(gl: WebGL2RenderingContext, vert: string, frag: string): WebGLProgram | null {
  const p = gl.createProgram();
  if (!p) return null;
  for (const [type, src] of [
    [gl.VERTEX_SHADER, vert],
    [gl.FRAGMENT_SHADER, frag],
  ] as const) {
    const s = gl.createShader(type);
    if (!s) return null;
    gl.shaderSource(s, src);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) {
      console.warn("pack cut:", gl.getShaderInfoLog(s));
      return null;
    }
    gl.attachShader(p, s);
  }
  gl.linkProgram(p);
  return gl.getProgramParameter(p, gl.LINK_STATUS) ? p : null;
}

/** Any CSS colour as 0..1 numbers. */
function rgb(css: string): number[] {
  const c = document.createElement("canvas");
  c.width = c.height = 1;
  const g = c.getContext("2d");
  if (!g) return [1, 1, 1];
  g.fillStyle = css;
  g.fillRect(0, 0, 1, 1);
  return [...g.getImageData(0, 0, 1, 1).data].slice(0, 3).map((v) => v / 255);
}

export interface PackCutLight {
  draw: (s: CutState, dt: number) => void;
  /** Pieces fly off along the whole cut. */
  burst: (power: number) => void;
  /** Dark again, for the next pack. */
  clear: () => void;
  /** Takes about 150 ms: only with the whole window. */
  stop: () => void;
}

/** Draws into `host` (the canvas fills it). Null without WebGL. */
export function packCutLight(host: HTMLElement, skin: string): PackCutLight | null {
  const canvas = document.createElement("canvas");
  canvas.style.cssText = "position:absolute;inset:0;width:100%;height:100%;pointer-events:none";
  const gl = canvas.getContext("webgl2", { alpha: true, premultipliedAlpha: true, antialias: false, depth: false });
  if (!gl) return null;
  const seam = program(gl, SEAM_VERT, SEAM_FRAG);
  const bitsOf = program(gl, BIT_VERT, BIT_FRAG);
  if (!seam || !bitsOf) return null;
  host.appendChild(canvas);
  const id = skinId(skin);
  const tint = rgb(getComputedStyle(host).getPropertyValue("--stage").trim() || "#fff");
  const at = (p: WebGLProgram, n: string) => gl.getUniformLocation(p, n);
  const U = Object.fromEntries(
    ["uBox", "uSize", "uFrom", "uTo", "uCut", "uT", "uSpeed", "uHeat", "uLift", "uBurnt", "uFlash", "uHint", "uGone", "uRough", "uSkin", "uSince", "uTint"].map(
      (n) => [n, at(seam, n)],
    ),
  );
  const B = Object.fromEntries(["uBox", "uSize", "uDpr", "uGone"].map((n) => [n, at(bitsOf, n)]));

  const quadVao = gl.createVertexArray();
  gl.bindVertexArray(quadVao);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([0, 0, 1, 0, 0, 1, 1, 1]), gl.STATIC_DRAW);
  const a0 = gl.getAttribLocation(seam, "aAt");
  gl.enableVertexAttribArray(a0);
  gl.vertexAttribPointer(a0, 2, gl.FLOAT, false, 0, 0);

  const data = new Float32Array(BITS * FIELDS);
  const bitVao = gl.createVertexArray();
  const bitBuffer = gl.createBuffer();
  gl.bindVertexArray(bitVao);
  gl.bindBuffer(gl.ARRAY_BUFFER, bitBuffer);
  gl.bufferData(gl.ARRAY_BUFFER, data.byteLength, gl.DYNAMIC_DRAW);
  for (const [name, size, from] of [
    ["aPlace", 4, 0],
    ["aColor", 4, 4],
    ["aKind", 1, 8],
  ] as const) {
    const l = gl.getAttribLocation(bitsOf, name);
    gl.enableVertexAttribArray(l);
    gl.vertexAttribPointer(l, size, gl.FLOAT, false, FIELDS * 4, from * 4);
  }
  gl.enable(gl.BLEND);
  gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);

  const bits: Bit[] = [];
  const add = (b: Bit) => {
    if (bits.length >= BITS) bits.shift();
    bits.push(b);
  };
  /** Seconds since the cut came by, at 33 places. */
  const since = new Float32Array(33).fill(99);
  let time = 0;
  let last = 0;
  let owed = 0;
  // sparks per width that's cut, and per second while the blade rests in it
  const PER_WIDTH = [90, 80, 150, 75, 120][id];
  const PER_SECOND = [6, 9, 26, 5, 22][id];

  return {
    draw(s, dt) {
      time += dt;
      for (let i = 0; i < 33; i++) {
        const u = i / 32;
        if (u > s.cut) since[i] = 0;
        else since[i] = u > last || last === 0 ? 0 : since[i] + dt;
      }
      const moved = Math.max(0, s.cut - last);
      owed += moved * PER_WIDTH + (s.cut > 0.001 ? s.heat * PER_SECOND * dt : 0);
      const power = 0.75 + Math.min(s.speed, 4) * 0.28;
      for (; owed >= 1; owed--) add(bit(id, s.cut - Math.random() * moved, cutEdge(skin, s.cut), power, tint));
      // Pyre: embers from where the strip burns
      if (id === 4 && s.cut > 0.02 && s.burnt < s.cut && Math.random() < dt * 34) add(bit(4, s.burnt + 0.01, between(-CUT_AT, 0), 0.9, tint));
      last = s.cut;

      const dpr = Math.min(window.devicePixelRatio || 1, 1.5);
      const w = Math.round(host.clientWidth * dpr);
      const h = Math.round(host.clientHeight * dpr);
      if (canvas.width !== w || canvas.height !== h) {
        canvas.width = w;
        canvas.height = h;
      }
      gl.viewport(0, 0, w, h);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
      const box = [s.x * dpr, s.y * dpr, s.w * dpr, 0];

      gl.useProgram(seam);
      gl.uniform4fv(U.uBox, box);
      gl.uniform2f(U.uSize, w, h);
      gl.uniform2f(U.uFrom, -0.75, -1.2);
      gl.uniform2f(U.uTo, 1.75, 0.75);
      gl.uniform1f(U.uCut, s.cut);
      gl.uniform1f(U.uT, time);
      gl.uniform1f(U.uSpeed, s.speed);
      gl.uniform1f(U.uHeat, s.heat);
      gl.uniform1f(U.uLift, s.lift);
      gl.uniform1f(U.uBurnt, s.burnt);
      gl.uniform1f(U.uFlash, s.flash);
      gl.uniform1f(U.uHint, s.hint);
      gl.uniform1f(U.uGone, s.gone);
      gl.uniform1f(U.uRough, ROUGH[id]);
      gl.uniform1i(U.uSkin, id);
      gl.uniform1fv(U.uSince, since);
      gl.uniform3fv(U.uTint, tint);
      gl.bindVertexArray(quadVao);
      gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4);

      let n = 0;
      for (let i = bits.length - 1; i >= 0; i--) {
        const b = bits[i];
        b.age += dt;
        if (b.age >= b.life) {
          bits.splice(i, 1);
          continue;
        }
        const hold = Math.exp(-b.drag * dt);
        b.vx *= hold;
        b.vy = b.vy * hold + b.fall * dt;
        b.x += (b.vx + Math.sin(b.age * 3.1 + b.turn) * b.sway * 0.3) * dt;
        b.y += b.vy * dt;
        b.turn = b.kind === 1 ? Math.atan2(b.vy, b.vx) : b.turn + b.spin * dt;
        const k = b.age / b.life;
        const lit = Math.min(1, b.age * 14) * (b.kind === 2 || b.kind === 4 ? Math.min(1, (1 - k) * 3) : (1 - k) ** 1.2);
        const blink = b.kind === 3 ? 0.35 + 0.65 * Math.abs(Math.sin(b.age * 7 + b.spin)) : 1;
        data.set([b.x, b.y, b.kind === 5 ? b.size * (1 + k) : b.size, b.turn, ...b.color, lit * blink, b.kind], n * FIELDS);
        n++;
      }
      if (n) {
        gl.useProgram(bitsOf);
        gl.uniform4fv(B.uBox, box);
        gl.uniform2f(B.uSize, w, h);
        gl.uniform1f(B.uGone, s.gone);
        gl.bindVertexArray(bitVao);
        gl.bindBuffer(gl.ARRAY_BUFFER, bitBuffer);
        gl.bufferSubData(gl.ARRAY_BUFFER, 0, data.subarray(0, n * FIELDS));
        gl.drawArrays(gl.POINTS, 0, n);
      }
    },
    burst(power) {
      const many = Math.round([90, 90, 120, 110, 120][id] * Math.min(1.5, 0.7 + power * 0.25));
      for (let i = 0; i < many; i++) {
        const u = Math.random();
        add(bit(id, u, cutEdge(skin, u), (1.1 + power * 0.25) * between(0.7, 1.5), tint));
      }
    },
    clear() {
      bits.length = 0;
      since.fill(99);
      last = 0;
      owed = 0;
      gl.clear(gl.COLOR_BUFFER_BIT);
    },
    stop() {
      gl.getExtension("WEBGL_lose_context")?.loseContext();
      canvas.remove();
    },
  };
}
