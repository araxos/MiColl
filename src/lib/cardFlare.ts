/**
 * The light of a rare card (and out of a torn pack): beams, a glow along the card's edge
 * and dust that fits the foil. One WebGL canvas draws all
 * of them, so nothing is cut off at the edge of a window or a card next to it.
 */
import type { HoloFoil } from "@/lib/holoPicture";

export type FlareKind = Exclude<HoloFoil, "prism"> | "pack";

interface Flare {
  el: HTMLElement;
  kind: FlareKind;
  start: number;
  /** No two shine the same way. */
  seed: number;
  /** It goes: fades from here on, at the place it was last. */
  end: number;
  box: { x: number; y: number; w: number; h: number } | null;
}

const FADE = 0.35;
const flares = new Set<Flare>();
const wake = new Set<() => void>();

/** Light around `el` from now on; the returned function lets it fade. */
export function addFlare(el: HTMLElement, kind: FlareKind, delay = 0): () => void {
  const f: Flare = { el, kind, start: performance.now() / 1000 + delay, end: 0, seed: Math.random() * 50, box: null };
  flares.add(f);
  wake.forEach((w) => w());
  return () => {
    f.end = performance.now() / 1000;
    // (nobody draws: nobody would take it away)
    if (!wake.size) flares.delete(f);
  };
}

/** Near the card, further out, far away; how much stays after the burst. */
const LOOK: Record<FlareKind, { id: number; near: number[]; mid: number[]; far: number[]; stay: number }> = {
  pearl: { id: 1, near: [1, 0.97, 1], mid: [0.8, 0.72, 1], far: [0.45, 0.6, 1], stay: 0.5 },
  neon: { id: 2, near: [0.75, 1, 1], mid: [0, 0.85, 1], far: [1, 0.1, 0.75], stay: 0.5 },
  blossoms: { id: 3, near: [1, 0.93, 0.96], mid: [1, 0.5, 0.72], far: [0.75, 0.14, 0.45], stay: 0.5 },
  embers: { id: 4, near: [1, 0.86, 0.84], mid: [1, 0.12, 0.34], far: [0.5, 0, 0.14], stay: 0.55 },
  gold: { id: 5, near: [1, 0.9, 0.62], mid: [1, 0.68, 0.22], far: [0.72, 0.28, 0.04], stay: 0.8 },
  pack: { id: 6, near: [1, 1, 1], mid: [1, 1, 1], far: [1, 1, 1], stay: 0 },
};

const HEAD = `precision highp float;
uniform vec2 uSize, uMid, uHalf;
uniform float uUnit, uT, uKind, uStay, uGone, uDpr, uSeed;
`;

const LIGHT_VERT = `${HEAD}
attribute vec2 aAt;
varying vec2 vP;
void main() {
  vec2 q = aAt * (uHalf + uUnit * 1.2);
  vP = q / uUnit;
  vec2 c = (uMid + q) / uSize * 2.0 - 1.0;
  gl_Position = vec4(c.x, -c.y, 0.0, 1.0);
}`;

const LIGHT_FRAG = `${HEAD}
varying vec2 vP;
uniform vec3 uNear, uFarther, uFar;
uniform float uOver, uRound, uCut;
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
void main() {
  // how far outside of the card
  vec2 hf = uHalf / uUnit;
  vec2 q = abs(vP) - hf + uRound;
  float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - uRound;
  // the cut corner of a cyberpunk card
  if (uCut > 0.5) d = max(d, dot(vP - vec2(hf.x, hf.y * 0.8), normalize(vec2(0.2 * hf.y, 0.28 * hf.x))));
  float o = max(d, 0.0);
  // (out of a pack it fans out from inside)
  vec2 dir = normalize(vP + (uKind == 6.0 ? vec2(1e-4, -0.32) : vec2(1e-4)));

  float burst = smoothstep(0.0, 0.25, uT) * exp(-max(uT - 0.25, 0.0) * 1.35);
  float stay = smoothstep(0.4, 2.2, uT) * uStay * (0.92 + 0.08 * sin(uT * 0.9));

  // beams of uneven width and length that slowly drift through each other
  float n1 = noise(vec3(dir * 3.1, uT * 0.1 + uSeed));
  float n2 = noise(vec3(dir * 8.5 + 9.0, uT * 0.16 + uSeed));
  float n3 = noise(vec3(dir * 26.0 - 5.0, uT * 0.2 + uSeed));
  float beam = smoothstep(0.36, 0.84, n1 * 0.42 + n2 * 0.38 + n3 * 0.2);
  beam *= 0.45 + 0.75 * n3;
  float open = 1.0 - exp(-uT * 5.0);
  float light = beam * exp(-o * mix(11.0, 3.4, beam * open)) * (burst * 1.45 + stay * 0.4);

  // the glow that hugs the card, and its bright edge
  light += (exp(-o * 38.0) * 0.34 + exp(-o * 11.0) * 0.2) * (burst * 1.1 + stay * 0.9);
  light += exp(-abs(d) * 260.0) * (burst + stay * 0.7) * (uKind == 6.0 ? 0.12 : 0.5);

  float g = clamp(o * 2.4 + (n2 - 0.5) * 0.35, 0.0, 1.0);
  vec3 tint = mix(mix(uNear, uFarther, smoothstep(0.0, 0.035, o)), uFar, smoothstep(0.2, 0.95, g));
  if (uKind == 1.0) {
    vec3 film = 0.66 + 0.34 * cos(6.2832 * (vec3(0.0, 0.33, 0.67) + o * 1.7 + n1 * 1.1 + uT * 0.03));
    tint = mix(tint, film, smoothstep(0.0, 0.08, o) * 0.85);
  } else if (uKind == 2.0) {
    tint = mix(tint, mix(uFarther, uFar, smoothstep(0.46, 0.54, n1)), smoothstep(0.0, 0.12, o));
  }

  // the pack's inside is never seen, also while it fades
  if (uKind == 6.0) light *= smoothstep(0.05, -0.07, vP.y);
  vec3 c = tint * light;
  c *= (1.0 - smoothstep(0.55, 1.12, o)) * uGone;
  c = 1.0 - exp(-c * 1.5);
  // over a window the card itself stays free
  if (uOver > 0.5) c *= smoothstep(-0.004, 0.002, d);
  c += (hash(vec3(gl_FragCoord.xy, 1.0)) - 0.5) / 255.0 * step(0.002, c.r + c.g + c.b);
  c = max(c, 0.0);
  gl_FragColor = vec4(c, max(c.r, max(c.g, c.b)) * 0.3);
}`;

const DUST = 150;
const DUST_VERT = `${HEAD}
attribute float aI;
varying float vLit, vTurn, vMix;
float rnd(float k) { return fract(sin((aI + 1.0 + floor(uSeed * 9.0)) * 12.9898 + k * 78.233) * 43758.5453); }
void main() {
  float a = rnd(1.0) * 6.2832, r2 = rnd(2.0), r3 = rnd(3.0), r4 = rnd(4.0), r5 = rnd(5.0);
  // most fly off with the burst, the rest float around the card as long as it's there
  float loop = step(0.62, aI / ${DUST}.0);
  float life = mix(1.0 + 1.9 * r2, 3.5 + 3.5 * r2, loop);
  float t = mix(uT - 0.12 - r5 * 0.18, mod(uT + r5 * life, life), loop);
  float k = t / life;
  float on = step(0.0, t) * step(k, 1.0) * mix(1.0, smoothstep(0.8, 2.4, uT) * step(0.01, uStay), loop);

  vec2 dir = vec2(cos(a), sin(a));
  vec2 hf = uHalf / uUnit;
  vec2 p = dir * min(hf.x / max(abs(dir.x), 1e-3), hf.y / max(abs(dir.y), 1e-3));
  if (uKind == 6.0) {
    p = vec2((r4 * 2.0 - 1.0) * hf.x, 0.0);
    dir = normalize(vec2(p.x * 1.6 + (r2 - 0.5) * 0.3, -0.45));
  }
  float far = mix(0.08 + 0.62 * r3 * r3, 0.04 + 0.16 * r3, loop);
  p += dir * far * (1.0 - exp(-2.4 * t));
  float sway = sin(t * (1.1 + r2 * 1.6) + r4 * 6.28);
  if (uKind == 4.0) p += vec2(sway * 0.03 * t, -0.11 * t);
  else if (uKind == 3.0) p += vec2(sway * 0.05 * t, 0.045 * t * t);
  else if (uKind == 2.0) p.x += dir.x * 0.05 * t;
  else p += vec2(sway * 0.012 * t, uKind == 5.0 ? 0.018 * t * t : -0.02 * t);

  float big = r4 * r4 * r4;
  float s = uKind == 5.0 ? 8.0 + 26.0 * big : uKind == 3.0 ? 6.0 + 9.0 * r4 : uKind == 1.0 ? 3.0 + 13.0 * big : uKind == 2.0 ? 4.0 + 10.0 * big : 3.0 + 6.0 * big;
  gl_PointSize = on * s * uDpr * clamp(uUnit / uDpr / 330.0, 0.6, 1.3);
  float glint = 0.5 + 0.5 * sin(t * (4.0 + 8.0 * r2) + r3 * 40.0);
  if (uKind == 5.0) glint = 0.18 + 0.82 * glint * glint * glint;
  else if (uKind == 3.0) glint = 0.85;
  vLit = on * uGone * glint * smoothstep(0.0, 0.12, k) * pow(max(1.0 - k, 0.0), 1.3) * (uKind == 1.0 ? mix(0.9, 0.3, big) : 1.0);
  vTurn = r5 * 6.28 + t * (r3 - 0.5) * 5.0;
  vMix = r2;
  vec2 c = (uMid + p * uUnit) / uSize * 2.0 - 1.0;
  gl_Position = vec4(c.x, -c.y, 0.0, 1.0);
}`;

const DUST_FRAG = `${HEAD}
uniform vec3 uNear, uFarther, uFar;
varying float vLit, vTurn, vMix;
void main() {
  vec2 p = gl_PointCoord * 2.0 - 1.0;
  float r = length(p), m;
  vec3 c = mix(uNear, uFarther, vMix);
  float cover = 0.2;
  if (uKind == 5.0) {
    // a glint with four fine points
    m = exp(-r * r * 26.0) + (exp(-abs(p.x) * 26.0) * exp(-abs(p.y) * 4.5) + exp(-abs(p.y) * 26.0) * exp(-abs(p.x) * 4.5)) * 0.7;
    m *= smoothstep(1.0, 0.6, r);
  } else if (uKind == 3.0) {
    // a petal, notched at its tip, turning
    vec2 q = mat2(cos(vTurn), -sin(vTurn), sin(vTurn), cos(vTurn)) * p;
    q.x /= 0.5 + 0.4 * abs(cos(vTurn * 0.7));
    float w = 0.62 * sqrt(max(1.0 - q.y * q.y, 0.0)) * (0.75 + 0.35 * q.y) - 0.16 * smoothstep(0.55, 0.95, q.y) * (1.0 - min(abs(q.x) * 5.0, 1.0));
    m = smoothstep(0.0, 0.14, w - abs(q.x)) * step(abs(q.y), 0.96);
    c = mix(vec3(0.98, 0.48, 0.69), vec3(1.0, 0.88, 0.93), clamp(q.y * 0.5 + 0.55, 0.0, 1.0));
    cover = 0.9;
  } else if (uKind == 1.0) {
    // a small bubble of film
    m = smoothstep(1.0, 0.82, r) * (0.25 + 0.75 * smoothstep(0.35, 0.95, r));
    c = 0.7 + 0.3 * cos(6.2832 * (vec3(0.0, 0.33, 0.67) + vMix * 2.0 + p.y * 0.3));
  } else if (uKind == 2.0) {
    // a short line of light
    m = smoothstep(0.24, 0.1, abs(p.y)) * smoothstep(1.0, 0.7, abs(p.x));
    c = vMix > 0.55 ? uFar : vMix > 0.12 ? uFarther : vec3(0.99, 0.93, 0.04);
  } else {
    m = exp(-r * r * 7.0) * smoothstep(1.0, 0.7, r) * 1.2;
  }
  m *= vLit;
  gl_FragColor = vec4(c * m, m * cover);
}`;

function program(gl: WebGLRenderingContext, vert: string, frag: string): WebGLProgram | null {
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
      console.warn("card light:", gl.getShaderInfoLog(s));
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

/**
 * Draw the light into `host` (the canvas fills it) until the returned function is called.
 * `over` = the host lies over the cards, so the cards themselves stay free. Null without
 * WebGL.
 */
export function drawFlares(host: HTMLElement, over: boolean): (() => void) | null {
  const canvas = document.createElement("canvas");
  canvas.style.cssText = "position:absolute;inset:0;width:100%;height:100%;pointer-events:none";
  const gl = canvas.getContext("webgl", { alpha: true, premultipliedAlpha: true, antialias: false, depth: false });
  if (!gl) return null;
  const light = program(gl, LIGHT_VERT, LIGHT_FRAG);
  const dust = program(gl, DUST_VERT, DUST_FRAG);
  if (!light || !dust) return null;
  host.appendChild(canvas);

  const buffer = (data: Float32Array) => {
    const b = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, b);
    gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW);
    return b;
  };
  const quad = buffer(new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]));
  const index = buffer(Float32Array.from({ length: DUST }, (_, i) => i));
  const names = ["uSize", "uMid", "uHalf", "uUnit", "uT", "uKind", "uStay", "uGone", "uDpr", "uSeed", "uNear", "uFarther", "uFar", "uOver", "uRound", "uCut"];
  const where = (p: WebGLProgram) => Object.fromEntries(names.map((n) => [n, gl.getUniformLocation(p, n)]));
  const passes = [
    { p: light, u: where(light), at: gl.getAttribLocation(light, "aAt"), b: quad, size: 2, draw: () => gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4) },
    { p: dust, u: where(dust), at: gl.getAttribLocation(dust, "aI"), b: index, size: 1, draw: () => gl.drawArrays(gl.POINTS, 0, DUST) },
  ];
  gl.enable(gl.BLEND);
  gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);

  const cut = document.documentElement.dataset.accent === "cyberpunk";
  const stage = rgb(getComputedStyle(host).getPropertyValue("--stage").trim() || "#fff");
  const white = (k: number) => stage.map((v) => v + (1 - v) * k);
  let raf = 0;
  const frame = () => {
    raf = 0;
    const now = performance.now() / 1000;
    const dpr = Math.min(window.devicePixelRatio || 1, 1.5);
    const area = host.getBoundingClientRect();
    const w = Math.round(area.width * dpr);
    const h = Math.round(area.height * dpr);
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    gl.viewport(0, 0, w, h);
    gl.clear(gl.COLOR_BUFFER_BIT);
    for (const f of flares) {
      if (f.end && now - f.end > FADE) {
        flares.delete(f);
        continue;
      }
      if (!f.end) {
        const r = f.el.getBoundingClientRect();
        if (r.width) f.box = { x: r.left - area.left, y: r.top - area.top, w: r.width, h: r.height };
      }
      const t = now - f.start;
      if (!f.box || t < 0) continue;
      const { x, y, w: bw, h: bh } = f.box;
      const look = LOOK[f.kind];
      const pack = f.kind === "pack";
      // everything is measured in heights of the card
      const unit = (pack ? bw * 1.5 : bh) * dpr;
      for (const { p, u, at, b, size, draw } of passes) {
        gl.useProgram(p);
        gl.uniform2f(u.uSize, w, h);
        gl.uniform2f(u.uMid, (x + bw / 2) * dpr, (y + bh / 2) * dpr);
        gl.uniform2f(u.uHalf, (bw / 2) * dpr, (bh / 2) * dpr);
        gl.uniform1f(u.uUnit, unit);
        gl.uniform1f(u.uT, t);
        gl.uniform1f(u.uKind, look.id);
        // (nothing keeps floating over the words of a window)
        gl.uniform1f(u.uStay, over && p === dust ? 0 : look.stay);
        gl.uniform1f(u.uGone, f.end ? 1 - (now - f.end) / FADE : 1);
        gl.uniform1f(u.uDpr, dpr);
        gl.uniform1f(u.uSeed, f.seed);
        gl.uniform3fv(u.uNear, pack ? white(0.85) : look.near);
        gl.uniform3fv(u.uFarther, pack ? white(0.35) : look.mid);
        gl.uniform3fv(u.uFar, pack ? stage : look.far);
        gl.uniform1f(u.uOver, over ? 1 : 0);
        gl.uniform1f(u.uRound, pack || cut ? 0.001 : 0.036);
        gl.uniform1f(u.uCut, cut && !pack ? 1 : 0);
        gl.bindBuffer(gl.ARRAY_BUFFER, b);
        gl.enableVertexAttribArray(at);
        gl.vertexAttribPointer(at, size, gl.FLOAT, false, 0, 0);
        draw();
      }
    }
    if (flares.size) raf = requestAnimationFrame(frame);
  };
  const go = () => {
    if (!raf) raf = requestAnimationFrame(frame);
  };
  wake.add(go);
  go();
  return () => {
    wake.delete(go);
    cancelAnimationFrame(raf);
    for (const f of flares) if (f.end) flares.delete(f);
    canvas.remove();
    gl.getExtension("WEBGL_lose_context")?.loseContext();
  };
}
