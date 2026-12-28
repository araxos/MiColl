/**
 * The viewer's holo picture: the subject stays as it is and floats a little, the
 * background behind it becomes the foil of a trading card. The light and the depth follow
 * a pointer (-1..1), drawn with WebGL2. Needs the subject's mask; with a depth map too,
 * everything moves by how near it is and the light follows the shapes (holoMask in the api).
 */

const VERT = `#version 300 es
in vec2 p; out vec2 uv;
void main(){ uv = vec2(p.x*.5+.5, .5-p.y*.5); gl_Position = vec4(p,0.,1.); }`;

/** The foils, in the order of the shader's K. */
export const HOLO_FOILS = ["prism", "pearl", "neon", "blossoms", "embers", "gold"] as const;
export type HoloFoil = (typeof HOLO_FOILS)[number];
/** This foil moves by itself too, not only with the pointer. */
export const foilLives = (foil: HoloFoil) => foil === "neon";

/**
 * The background without the subject (premultiplied, alpha = is background). Its smaller
 * mip levels fill the hole behind the subject when the background moves.
 */
const BACK = `#version 300 es
precision highp float;
in vec2 uv; out vec4 o;
uniform sampler2D img, mask;
void main(){
  vec2 t = vec2(uv.x, 1. - uv.y); // a framebuffer is written bottom up
  float m = 0.;
  for (int i = 0; i < 8; i++) {
    float a = float(i) * .7854;
    m = max(m, texture(mask, t + vec2(cos(a), sin(a)) * .006).r);
  }
  float k = 1. - smoothstep(.03, .3, m);
  o = vec4(texture(img, t).rgb * k, k);
}`;

/**
 * The depth of the two layers apart, each premultiplied with its share (rg = subject,
 * ba = background). Otherwise the depths of both mix along the outline and it wobbles.
 */
const LAYERS = `#version 300 es
precision highp float;
in vec2 uv; out vec4 o;
uniform sampler2D mask, depth;
void main(){
  vec2 t = vec2(uv.x, 1. - uv.y);
  float d = texture(depth, t).r;
  float m = texture(mask, t).r;
  float f = smoothstep(.5, .95, m), b = 1. - smoothstep(.02, .3, m);
  o = vec4(d * f, f, d * b, b);
}`;

/**
 * The depth the drawing uses: r = subject, g = background, each continued past its outline
 * and soft enough that nothing tears where something near ends. ba = the mean of both.
 */
const DEEP = `#version 300 es
precision highp float;
in vec2 uv; out vec4 o;
uniform sampler2D layers;
void main(){
  vec2 t = vec2(uv.x, 1. - uv.y);
  vec4 v = vec4(0.);
  for (int y = -3; y <= 3; y++) for (int x = -3; x <= 3; x++) {
    vec2 k = vec2(x, y);
    v += exp(-dot(k, k) * .22) * textureLod(layers, t + k * 2.5 / 512., 1.3);
  }
  // further out what is around, the closer the more it counts
  for (int l = 0; l < 5; l++) v += pow(.06, float(l + 1)) * textureLod(layers, t, 3.5 + float(l) * 1.4);
  vec4 all = textureLod(layers, vec2(.5), 12.);
  o = vec4(v.r / max(v.g, 1e-6), v.b / max(v.a, 1e-6), all.r / max(all.g, 1e-3), all.b / max(all.a, 1e-3));
}`;

const FRAG = `#version 300 es
precision highp float;
in vec2 uv; out vec4 o;
uniform sampler2D img, mask, back, deep;
uniform vec2 P;      // pointer, -1..1
uniform vec2 shape;  // width and height with the shorter side = 1
uniform float S;     // strength, 0 = the plain picture
uniform float D;     // 1 = there is a depth map (deep)
uniform float G;     // how strong the foil shines, 1 = normal
uniform int K;       // which foil (HOLO_FOILS)
uniform vec2 T;      // seconds it has been running, and where in its randomness it began

float hash(vec2 p){ p = fract(p * vec2(123.34, 456.21)); p += dot(p, p + 45.32); return fract(p.x * p.y); }
vec2 hash2(vec2 p){ return vec2(hash(p), hash(p + 17.17)); }
vec3 spectrum(float t){ return .5 + .5 * cos(6.2832 * (t + vec3(0., .33, .67))); }

// one foil at a spot: what shines, the color it gives to bright spots and how much of it
struct Foil { vec3 shine; vec3 hue; float tint; };

float noise(vec2 p){
  vec2 i = floor(p), f = fract(p); f = f * f * (3. - 2. * f);
  return mix(mix(hash(i), hash(i + vec2(1., 0.)), f.x), mix(hash(i + vec2(0., 1.)), hash(i + 1.), f.x), f.y);
}
float cloud(vec2 p){
  float v = 0., a = .5;
  for (int i = 0; i < 4; i++) { v += a * noise(p); p = mat2(1.6, 1.2, -1.2, 1.6) * p; a *= .5; }
  return v;
}
mat2 turn(float a){ float s = sin(a), c = cos(a); return mat2(c, -s, s, c); }
// 0..1 when something with a random angle (r, 0..1) faces the light, sharp = how briefly
float faces(vec2 r, float sharp){
  return pow(.5 + .5 * cos(r.x * 6.2832 + dot(vec2(cos(r.y * 6.2832), sin(r.y * 6.2832)), P) * 9.), sharp);
}
// tiny flakes that flash when they face the light, as small stars
float glints(vec2 q, float amount){
  float sum = 0.;
  for (int i = 0; i < 2; i++) {
    vec2 f = q * (i == 0 ? 54. : 120.) + float(i) * 31.;
    vec2 fi = floor(f), r = hash2(fi + 7.7), e = fract(f) - .5 - (r - .5) * .5;
    float star = smoothstep(.16, 0., length(e)) + .55 * smoothstep(.45, 0., abs(e.x) + abs(e.y) * 9.) + .55 * smoothstep(.45, 0., abs(e.y) + abs(e.x) * 9.);
    sum += faces(r, 40.) * star * (i == 0 ? 1.7 : 1.1);
  }
  return sum * amount;
}

// the trading card: cracked ice with rainbow bands
Foil prism(vec2 q){
  // cracked foil: every facet has its own angle to the light
  vec2 g = q * 7.; vec2 cell = floor(g), id = cell; float d1 = 9., d2 = 9.;
  for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) {
    vec2 c = cell + vec2(x, y);
    float d = length(c + hash2(c) - g);
    if (d < d1) { d2 = d1; d1 = d; id = c; } else if (d < d2) d2 = d;
  }
  float a = hash(id + 3.1) * 6.2832;
  float tilt = dot(vec2(cos(a), sin(a)), P);
  float facet = pow(.5 + .5 * cos(hash(id) * 6.2832 + tilt * 6.), 2.2);
  float edge = 1. - smoothstep(.01, .06, d2 - d1);

  // rainbow bands over all of it, they wander with the pointer
  float along = dot(q, vec2(.86, .5));
  float across = dot(q, vec2(-.45, .89));
  float band = .24 + .76 * pow(.5 + .5 * cos(6.2832 * (along * 1.15 - P.x * .75 - P.y * .45)), 1.4);
  float band2 = pow(.5 + .5 * cos(6.2832 * (across * 1.7 + P.x * .5 - P.y * .8)), 3.);
  vec3 rain = spectrum(along * 1.25 + across * .3 - P.x * .6 - P.y * .45 + (hash(id + 9.) - .5) * .22 + tilt * .12);
  vec3 rain2 = spectrum(across * 1.1 + P.x * .4 + tilt * .35 + .4);
  vec3 foil = rain * band * (.4 + .95 * facet) + rain2 * band2 * (.12 + .4 * facet);
  foil += rain2 * edge * .18 * band;

  return Foil(foil + mix(vec3(1.), rain, .3) * glints(q, 1.), rain, band);
}

// Iridescent: mother-of-pearl, soft waves of lilac, pink, mint and sky
vec3 nacre(float t){
  t = fract(t) * 4.;
  vec3 a = vec3(.66, .56, 1.), b = vec3(1., .62, .95), c = vec3(.5, .98, .76), d = vec3(.52, .84, 1.);
  vec3 v = mix(a, b, smoothstep(0., 1., t));
  v = mix(v, c, smoothstep(1., 2., t)); v = mix(v, d, smoothstep(2., 3., t));
  return mix(v, a, smoothstep(3., 4., t));
}
Foil pearl(vec2 q){
  vec2 w = vec2(cloud(q * 1.5 + 3.), cloud(q * 1.5 + 9.));
  float n = cloud(q * 1.7 + w * 1.9 + P * .16);
  float t = n * 2.3 + dot(q, vec2(.3, .2)) - P.x * .34 - P.y * .26;
  vec3 hue = nacre(t);
  // thin layers of the shell, and the broad sheen that wanders over them
  float layer = pow(.5 + .5 * sin(n * 64. + dot(P, vec2(2.4, 1.6))), 5.);
  float sheen = .42 + .58 * pow(.5 + .5 * cos(6.2832 * (n * 1.7 + dot(q, vec2(.5, .3)) - P.x * .6 - P.y * .4)), 1.5);
  return Foil(hue * sheen * .95 + nacre(t + .3) * layer * sheen * .4 + glints(q, .6), pow(hue, vec3(2.4)), .6 + .6 * sheen);
}

// Cyberpunk: a circuit board that a scan beam wakes up. The beam follows the pointer, below it
// the traces light up, data runs in them and the lines of a hologram show
float jog(float y){ // how far the lanes have moved sideways, all of them bend together
  return clamp(y - .10, 0., .09) - clamp(y - .36, 0., .17) + clamp(y - .74, 0., .12)
    + clamp(y - 1.02, 0., .10) - clamp(y - 1.25, 0., .08);
}
float bend(float y){ return (jog(y + .004) - jog(y - .004)) / .008; }
// one lane at a spot (f = how far beside its middle): a trace with a pad at each end and a
// few small packets, or data only. a = how much is there
vec4 lane(vec2 q, float id, float f, bool data, float empty, float run, float awake, vec3 c){
  const vec3 sun = vec3(1., .93, .05);
  vec2 r = hash2(vec2(id, 8.));
  float len = data ? 1.15 : .8, u = q.y / len + r.x, part = floor(u), t = (u - part) * len;
  vec2 h = hash2(vec2(id, part + 20.));
  float there = smoothstep(empty - .02, empty + .02, h.x);
  if (there <= 0.) return vec4(0.);
  float from = .03 + .14 * h.y, to = len - .03 - .2 * fract(h.y * 7.3);
  float in_ = smoothstep(from, from + .002, t) * smoothstep(to, to - .002, t);
  vec3 sum = vec3(0.); float on = 0., x = f - jog(q.y);
  if (!data) {
    float k = bend(q.y), y = abs(f) / sqrt(1. + k * k);
    float pd = min(length(vec2(x + jog(q.y + from - t), t - from)), length(vec2(x + jog(q.y + to - t), t - to)));
    on = max(smoothstep(.0032, .0013, y) * in_ * smoothstep(.0105, .0115, pd), smoothstep(.0032, .0013, abs(pd - .011)));
    sum = c * on * (.2 + .95 * awake) + mix(c, vec3(1.), .65) * on * .75 * awake * awake + c * exp(-y * 90.) * in_ * .34 * awake;
  }
  // blocks that turn with the lane, the first of a packet is the brightest
  float pitch = data ? .032 : .026, v = t + run * (.8 + .6 * r.y), n = floor(v / pitch), d = (v / pitch - n - .5) * pitch;
  vec2 dir = normalize(vec2(-bend(q.y - d), 1.)), e = vec2(x + jog(q.y - d), d);
  e = abs(vec2(e.x * dir.y - e.y * dir.x, dot(e, dir)));
  // by its middle, so a block is never cut
  float along = fract((v - d) / (data ? .52 : .62) + h.y * 3.), mid = t - d;
  vec2 b = data ? vec2(.0085, .011) : vec2(.0062, .0085);
  float block = smoothstep(b.x + .001, b.x - .001, e.x) * smoothstep(b.y + .001, b.y - .001, e.y)
    * smoothstep(from, from + .02, mid) * smoothstep(to, to - .02, mid)
    * pow(along, data ? 1.6 : 5.) * smoothstep(1., .97, along)
    * (data ? step(.16, hash(vec2(n, id + 50.))) : step(.55, h.y));
  vec3 head = hash(vec2(id, 77.)) < .34 ? sun : vec3(1.);
  sum += mix(c, head, .85 * smoothstep(.9, .96, along)) * block * (.34 + 1.15 * awake);
  return vec4(sum, max(on, block)) * there;
}
Foil neon(vec2 q){
  const vec3 cyan = vec3(0., .9, 1.), pink = vec3(1., .12, .82);
  // it swings between quiet (0) and full of data (1), never the same way twice
  float begun = smoothstep(0., 1.5, T.x);
  float full = begun * smoothstep(.2, .8, noise(vec2(T.x * .38 + T.y, 3.)));
  float dy = q.y - (.48 + P.y * .5) * shape.y;
  float awake = dy > 0. ? exp(-dy * mix(2.1, 1.3, full)) : exp(dy * 11.);
  // cyan on the left and pink on the right, as the card's frame
  vec3 c = mix(cyan, pink, smoothstep(.22, .8, q.x / shape.x + (q.y / shape.y - .5) * .22));

  float a = (q.x + jog(q.y)) / .053, id = floor(a), f = (a - id - .5) * .053;
  // every lane turns from a trace into data and back in its own time
  float mine = clamp(full + begun * (noise(vec2(id * 3., T.x * .6 + T.y)) - .5) * .5, 0., 1.);
  float data = smoothstep(-.03, .03, mix(.27, .62, mine) - hash(vec2(id, 31.)));
  float empty = mix(.3, .2, mine), run = -P.y * .55 - P.x * .5 - T.x * .05;
  vec4 l = vec4(0.);
  if (data < 1.) l += lane(q, id, f, false, empty, run, awake, c) * (1. - data);
  if (data > 0.) l += lane(q, id, f, true, empty, run, awake, c) * data;

  // the hologram's lines, and the beam itself
  float row = floor(q.y / .0135), line = smoothstep(.32, .14, abs(fract(q.y / .0135) - .5));
  float tear = step(.93, hash(vec2(floor(q.y * 24.), 6.))) * step(.5, noise(vec2(q.x * 4. + row * 3., row)));
  vec3 shine = l.rgb + c * line * (.03 + mix(.36, .58, full) * awake * awake * (.75 + .5 * hash(vec2(row, 4.))) + .25 * tear * awake);
  shine += mix(c, vec3(1.), .65) * smoothstep(.0042, .001, abs(dy)) * 1.4 + c * exp(-abs(dy) * 26.) * .42;
  return Foil(shine, c, .22 + .5 * awake + .35 * l.a);
}

// Sakura: petals in three depths that turn towards the light, over a rose sheen
Foil blossoms(vec2 q){
  float wave = .5 + .5 * cos(6.2832 * (dot(q, vec2(.7, .5)) + cloud(q * 2.) * .5 - P.x * .6 - P.y * .4));
  vec3 hue = mix(vec3(1., .42, .68), vec3(1., .74, .72), wave);
  vec3 shine = hue * (.2 + .42 * wave);
  float petals = 0.;
  for (int l = 2; l >= 0; l--) {
    // the far ones first: small, many, a bit soft
    float n = 5. + float(l) * 3.2;
    vec2 g = q * n + float(l) * 17.3 + P * (.55 - float(l) * .16), id = floor(g);
    float soft = fwidth(g.x) * 2.5 + .05 + .05 * float(l);
    for (int y = -1; y <= 1; y++) for (int x = -1; x <= 1; x++) {
      vec2 c = id + vec2(x, y), r = hash2(c + 2.9 + float(l));
      if (hash(c + 5.) > .62) continue;
      vec2 e = turn(r.x * 6.2832 + (P.x - P.y) * .5) * (g - c - .2 - .6 * r);
      // a petal: round, pointed at the stem and with the notch at the tip. It turns, so it
      // gets narrow and wide
      e /= .36 + .14 * r.y; e.x /= .5 + .4 * faces(r.yx, 1.);
      float body = length(vec2(e.x * (1.25 - .55 * e.y), e.y)) + .4 * smoothstep(.24, 0., abs(e.x)) * smoothstep(.4, 1., e.y);
      float a = smoothstep(1., 1. - soft, body) * (.95 - .2 * float(l));
      vec3 col = mix(vec3(1., .3, .58), vec3(1., .84, .9), clamp(.45 + .55 * e.y, 0., 1.));
      // the vein, and the edge that catches the light
      col += .14 * smoothstep(.07, 0., abs(e.x)) * smoothstep(1., -.4, e.y);
      shine = mix(shine, col * (.42 + .85 * faces(r, 2.)), a);
      petals = mix(petals, .45 + .55 * clamp(.5 - .5 * e.y, 0., 1.), a);
    }
  }
  hue = mix(hue, vec3(1., .02, .36), petals);
  return Foil(shine + glints(q, .6) * vec3(1., .86, .92), hue, .5 + .45 * wave + .5 * petals);
}

// Pyre: ruby shards with fire behind them and sparks that rise
Foil embers(vec2 q){
  // tongues of fire: ridges of a cloud that is stretched upwards
  vec2 w = vec2(q.x * 2.6 - P.x * .35, q.y * 1.05 + P.y * .35);
  w.x += (cloud(w * 1.3 + 4.) - .5) * 1.5;
  float ridge = 1. - abs(2. * cloud(w * 1.25 + 1.7) - 1.);
  float fire = pow(ridge, 5.) * (.55 + .45 * smoothstep(-.1, 1.1, q.y));
  float deep_ = pow(ridge, 2.);
  // shards of ruby: triangles from a skewed grid, each with its own angle to the light
  vec2 g = mat2(1., 0., -.55, 1.12) * q * 6.2, id = floor(g), c = fract(g);
  float side = step(c.x + c.y, 1.);
  vec2 r = hash2(id + side * 5.3), k = side > .5 ? c : 1. - c;
  float cut = min(min(k.x, k.y), abs(c.x + c.y - 1.) * .7);
  float face = faces(r, 3.), line = smoothstep(.03, .008, cut);
  vec3 hot = mix(vec3(.62, 0., .16), vec3(1., .06, .36), smoothstep(.05, .5, fire));
  hot = mix(hot, vec3(1., .66, .6), smoothstep(.55, 1., fire));
  vec3 shine = hot * (fire * 1.1 + deep_ * .22 + face * (.35 + .5 * deep_) + .05);
  shine += vec3(1., .35, .5) * line * (.05 + .5 * face * deep_);
  // sparks that rise
  vec2 s = q * 26. + vec2(0., P.y * 3.), si = floor(s), sr = hash2(si + 1.3);
  vec2 e = (fract(s) - .5 - (sr - .5) * .6) * vec2(1.5, .8);
  float spark = (smoothstep(.12, 0., length(e)) + .35 * smoothstep(.4, 0., length(e))) * step(.74, sr.x) * faces(sr, 4.);
  return Foil(shine + vec3(1., .5, .38) * spark * 1.5, mix(vec3(.3, -.5, -.3), vec3(1., -.1, .2), max(fire, face * .7)), 1.);
}

// the rare one: engraved gold leaf, two crossed rosettes of fine lines on brushed metal
Foil gold(vec2 q){
  const vec3 deep_ = vec3(.62, .32, .04), mid = vec3(1., .72, .2), hot = vec3(1., .95, .7);
  vec2 c = q - vec2(.5, .62); float r = length(c), a = atan(c.y, c.x);
  float brushed = noise(vec2(q.x * 4. + q.y * 2., (q.y - q.x * .4) * 210.));
  float w = sin(a * 14.) * (1.6 + 2.2 * r);
  float cut = smoothstep(.8, 1., cos(r * 105. + w)) + smoothstep(.8, 1., cos(r * 105. - w));
  // a broad sheen and rays that turn with the card
  float sheen = pow(.5 + .5 * cos(6.2832 * (dot(q, vec2(.8, .55)) * 1.05 + cloud(q * 1.4) * .35 - P.x * .8 - P.y * .5)), 2.);
  float ray = pow(.5 + .5 * cos(a * 11. + P.x * 5. - P.y * 4.), 8.) * smoothstep(.05, .5, r);
  vec3 col = mix(mix(deep_, mid, .3 + .7 * sheen), hot, .65 * pow(sheen, 3.));
  vec3 shine = col * (.34 + .62 * sheen + .2 * brushed) + mix(mid, hot, sheen) * cut * (.1 + .5 * sheen) + hot * ray * .26;
  return Foil(shine + glints(q, 1.3) * vec3(1., .9, .62), vec3(1., .66, .04), .75 + .25 * sheen);
}

// how far the pointer moves a point of the subject / background, by its depth from the mean
float moveS(float z){ return clamp(.007 + .042 * z, -.016, .024); }
float moveB(float z){ return clamp(-.015 + .03 * z, -.023, .004); }

void main(){
  // two layers: the subject moves with the pointer, the background against it
  vec2 fuv = (uv - .5) / (1. + mix(.014, .05, D) * S) + .5;
  vec2 buv = (uv - .5) / (1. + mix(.034, .05, D) * S) + .5;
  vec2 light = vec2(0.);
  if (D > .5) {
    vec2 mean = texture(deep, vec2(.5)).ba, dir = P * S / shape;
    // within a layer every point moves by its own depth: go through the depths from the
    // near side on, the first one that reaches the line of sight is what's visible there
    float z = 1., before = 0.;
    for (int i = 0; i <= 12; i++) {
      z = 1. - float(i) / 12.;
      float gap = texture(deep, fuv - dir * moveS(z - mean.x)).r - z;
      if (gap >= 0.) { z += i == 0 ? 0. : gap / (gap - before) / 12.; break; }
      before = gap;
    }
    fuv -= dir * moveS(z - mean.x);
    vec2 g = buv;
    for (int i = 0; i < 4; i++) buv = g - dir * moveB(texture(deep, buv).g - mean.y);
    // the slope of the subject's surface, for the light on it
    vec2 e = vec2(.007) / shape;
    light = vec2(texture(deep, fuv + vec2(e.x, 0.)).r - texture(deep, fuv - vec2(e.x, 0.)).r,
                 texture(deep, fuv + vec2(0., e.y)).r - texture(deep, fuv - vec2(0., e.y)).r);
  } else {
    fuv -= P * .006 * S;
    buv += P * .014 * S;
  }
  float m = smoothstep(.12, .8, texture(mask, fuv).r);

  // background, with the subject's hole filled from what is around it
  vec4 near = texture(back, buv);
  vec4 fill = vec4(0.);
  for (int l = 1; l < 9; l++) fill += (1. - fill.a) * textureLod(back, buv, float(l));
  vec3 bg = mix(fill.rgb / max(fill.a, .001), texture(img, buv).rgb, near.a);

  // the subject's soft shadow on it, away from the light
  float sh = textureLod(mask, fuv + P * .022 - vec2(0., .012), 4.6).r;
  bg *= 1. - .42 * sh * S;

  float lum = dot(bg, vec3(.299, .587, .114));
  // with depth the foil lies behind the background like a second, deeper sheet
  vec2 q = buv * shape + P * .03 * D;

  Foil f;
  if (K == 1) f = pearl(q);
  else if (K == 2) f = neon(q);
  else if (K == 3) f = blossoms(q);
  else if (K == 4) f = embers(q);
  else if (K == 5) f = gold(q);
  else f = prism(q);

  // light where the pointer is
  vec2 h = (uv - (P * .5 + .5)) * shape;
  float glare = exp(-dot(h, h) * 3.2);
  f.shine *= (.8 + .75 * glare) * G;

  // screen shows on dark parts, the tint on light ones (screen can't be seen on white)
  float body = mix(.5, 1., smoothstep(.02, .55, lum));
  vec3 holo = bg * mix(vec3(1.), .55 + .75 * f.hue, min(1., .75 * f.tint * G) * smoothstep(.3, 1., lum));
  holo = 1. - (1. - holo) * (1. - clamp(f.shine * .7 * body, 0., 1.));
  bg = mix(bg, holo, S);

  // the subject: only a touch of the light, and the foil's colours along the outline
  vec3 fg = texture(img, fuv).rgb;
  float rim = m * (1. - smoothstep(.35, 1., textureLod(mask, fuv, 3.6).r));
  // slopes that face the pointer catch the light, the others lose a little
  float lit = clamp(-dot(light, P) * 7., -1., 1.) * D;
  fg *= 1. + (lit < 0. ? .16 : .1) * lit * S;
  f.hue = max(f.hue, 0.);
  fg = 1. - (1. - fg) * (1. - clamp(f.hue * rim * .34 * G + glare * .07 + (.6 + .4 * f.hue) * max(lit, 0.) * .1, 0., 1.) * S);

  // the very first moment is the plain picture, so switching over can't be seen
  o = vec4(mix(texture(img, uv).rgb, mix(bg, fg, m), min(1., S * 8.)), 1.);
}`;

export interface HoloPicture {
  /** Size of the drawing in real pixels. */
  resize: (w: number, h: number) => void;
  /** time: seconds a living foil (foilLives) has been running, 0 = at rest. */
  draw: (x: number, y: number, strength: number, time?: number) => void;
  /** Which foil, and how strong it shines (1 = normal). Shows with the next draw. */
  foil: (foil: HoloFoil, gain: number) => void;
  /** Another picture on the same canvas (nothing has to be compiled again). */
  load: (picture: HoloSource, mask: TexImageSource, depth: TexImageSource | null) => boolean;
  dispose: () => void;
}

export type HoloSource = TexImageSource & { width: number; height: number };

/**
 * Set up a canvas for a picture (depth: white = near, null = flat layers). null = WebGL2
 * isn't there or refused, the plain picture stays then.
 */
export function createHoloPicture(
  canvas: HTMLCanvasElement,
  picture: HoloSource,
  mask: TexImageSource,
  depth: TexImageSource | null = null,
): HoloPicture | null {
  const gl = canvas.getContext("webgl2", { alpha: false, antialias: false, powerPreference: "high-performance" });
  if (!gl) return null;

  const program = (frag: string) => {
    const p = gl.createProgram();
    if (!p) return null;
    for (const [type, src] of [[gl.VERTEX_SHADER, VERT], [gl.FRAGMENT_SHADER, frag]] as const) {
      const s = gl.createShader(type);
      if (!s) return null;
      gl.shaderSource(s, src);
      gl.compileShader(s);
      if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) console.warn("holo shader:", gl.getShaderInfoLog(s));
      gl.attachShader(p, s);
      gl.deleteShader(s);
    }
    gl.bindAttribLocation(p, 0, "p");
    gl.linkProgram(p);
    if (!gl.getProgramParameter(p, gl.LINK_STATUS)) {
      console.warn("holo shader:", gl.getProgramInfoLog(p));
      return null;
    }
    return p;
  };
  const used: (WebGLTexture | null)[] = [];
  const texture = (unit: number, fill: () => void) => {
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.deleteTexture(used[unit] ?? null);
    const t = gl.createTexture();
    used[unit] = t;
    gl.bindTexture(gl.TEXTURE_2D, t);
    fill();
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
    return t;
  };
  const dispose = () => gl.getExtension("WEBGL_lose_context")?.loseContext();

  const back = program(BACK);
  const main = program(FRAG);
  let layers: WebGLProgram | null = null;
  let deep: WebGLProgram | null = null;
  if (!back || !main) {
    dispose();
    return null;
  }
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);

  const upload = (src: TexImageSource) => () => {
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE, src);
    gl.generateMipmap(gl.TEXTURE_2D);
  };
  // draws a helper texture once from the ones that are there (512 is enough: one stands in
  // for what the subject hid, the depth is soft anyway)
  const derive = (unit: number, p: WebGLProgram, inputs: Record<string, number>, type: number) => {
    const N = 512;
    const half = type === gl.HALF_FLOAT;
    const t = texture(unit, () =>
      gl.texImage2D(gl.TEXTURE_2D, 0, half ? gl.RGBA16F : gl.RGBA8, N, N, 0, gl.RGBA, type, null),
    );
    gl.useProgram(p);
    for (const [name, u] of Object.entries(inputs)) gl.uniform1i(gl.getUniformLocation(p, name), u);
    const fb = gl.createFramebuffer();
    gl.bindFramebuffer(gl.FRAMEBUFFER, fb);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, t, 0);
    gl.viewport(0, 0, N, N);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.deleteFramebuffer(fb);
    gl.generateMipmap(gl.TEXTURE_2D);
  };

  gl.useProgram(main);
  const at = (n: string) => gl.getUniformLocation(main, n);
  gl.uniform1i(at("img"), 0);
  gl.uniform1i(at("mask"), 1);
  gl.uniform1i(at("back"), 2);
  gl.uniform1i(at("deep"), 3);
  const uD = at("D");
  const uShape = at("shape");
  const uP = at("P");
  const uS = at("S");
  const uG = at("G");
  const uK = at("K");
  const uT = at("T");
  let seed = 0;
  gl.uniform1f(uG, 1);

  const load: HoloPicture["load"] = (picture, mask, depth) => {
    if (depth) {
      layers ??= program(LAYERS);
      deep ??= program(DEEP);
      if (!layers || !deep) return false;
    }
    texture(0, upload(picture));
    texture(1, upload(mask));
    derive(2, back, { img: 0, mask: 1 }, gl.UNSIGNED_BYTE);
    if (depth && layers && deep) {
      // half floats, 256 steps would show as terraces in the light
      const fine = gl.getExtension("EXT_color_buffer_float") || gl.getExtension("EXT_color_buffer_half_float");
      const type = fine ? gl.HALF_FLOAT : gl.UNSIGNED_BYTE;
      texture(4, upload(depth));
      derive(5, layers, { mask: 1, depth: 4 }, type);
      derive(3, deep, { layers: 5 }, type);
    }
    seed = Math.random() * 60;
    gl.useProgram(main);
    gl.viewport(0, 0, canvas.width, canvas.height);
    gl.uniform1f(uD, depth ? 1 : 0);
    const short = Math.min(picture.width, picture.height);
    gl.uniform2f(uShape, picture.width / short, picture.height / short);
    return true;
  };
  if (!load(picture, mask, depth)) {
    dispose();
    return null;
  }

  return {
    load,
    resize: (w, h) => {
      if (canvas.width !== w) canvas.width = w;
      if (canvas.height !== h) canvas.height = h;
      gl.viewport(0, 0, w, h);
    },
    draw: (x, y, strength, time = 0) => {
      gl.uniform2f(uP, x, y);
      gl.uniform1f(uS, strength);
      gl.uniform2f(uT, time, seed);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
    },
    foil: (foil, gain) => {
      gl.uniform1i(uK, HOLO_FOILS.indexOf(foil));
      gl.uniform1f(uG, gain);
    },
    dispose,
  };
}
