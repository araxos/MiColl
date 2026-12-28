/**
 * Draws the pack press (PackPress.tsx). A fragment shader gets `at` (-1..1, y up), uR (the
 * size in pixels), uTex (the pack) and
 *   uP     how far the pack is, 0 to 1
 *   uW     seconds it has worked, stands still with the press
 *   uRun   1 = it works, uDone 1 = the pack is finished, uOut 0 to 1 = it's being taken out
 *   uA, uB the theme's two colours
 * Nothing is drawn while nothing moves.
 */
import { isFxIdle, onFxIdle } from "@/lib/fx";

const VERT = "attribute vec2 a; varying vec2 at; void main() { at = a; gl_Position = vec4(a, 0.0, 1.0); }";
const UNIFORMS = ["uR", "uP", "uW", "uRun", "uDone", "uOut", "uA", "uB"] as const;
/** The work is slow, it doesn't need every frame of the screen (ms between two). */
const PACE = 30;
/** So long the pack takes to leave (s). */
const OUT = 0.75;

export interface PressLook {
  /** 0 to 1 */
  p: number;
  run: boolean;
  done: boolean;
  /** No motion: it only shows how far it is. */
  still: boolean;
}

export type PressPicture = { set: (look: PressLook) => void; collect: () => void; stop: () => void };

/** A theme colour (#rrggbb) for the shader. */
function themeColour(name: string): [number, number, number] {
  const hex = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  const n = /^#[0-9a-f]{6}$/i.test(hex) ? parseInt(hex.slice(1), 16) : 0xffffff;
  return [(n >> 16) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
}

/** Puts the press into `host`, which gives it its size. null without WebGL. */
export function paintPress(host: HTMLElement, name: string, frag: string, pack: Promise<TexImageSource>): PressPicture | null {
  const canvas = document.createElement("canvas");
  canvas.style.cssText = "display:block;width:100%;height:100%;opacity:0;transition:opacity .4s";
  const gl = canvas.getContext("webgl", { alpha: true, premultipliedAlpha: true, antialias: false, depth: false });
  const program = gl?.createProgram();
  if (!gl || !program) return null;
  for (const [type, src] of [
    [gl.VERTEX_SHADER, VERT],
    [gl.FRAGMENT_SHADER, frag],
  ] as const) {
    const s = gl.createShader(type);
    if (!s) return null;
    gl.shaderSource(s, src);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) {
      console.warn(`${name}:`, gl.getShaderInfoLog(s));
      return null;
    }
    gl.attachShader(program, s);
  }
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) return null;
  gl.useProgram(program);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  const a = gl.getAttribLocation(program, "a");
  gl.enableVertexAttribArray(a);
  gl.vertexAttribPointer(a, 2, gl.FLOAT, false, 0, 0);
  const u = Object.fromEntries(UNIFORMS.map((n) => [n, gl.getUniformLocation(program, n)]));
  gl.uniform3fv(u.uA, themeColour("--color-brand-500"));
  gl.uniform3fv(u.uB, themeColour("--color-accent2-500"));
  host.append(canvas);

  const want: PressLook = { p: 0, run: false, done: false, still: true };
  const now = { p: 0, run: 0, done: 0, out: 0, w: 7 };
  let set = false;
  let loaded = false;
  let gone = false;
  let seen = true;
  let raf = 0;
  let last = 0;

  const draw = () => {
    // (twice the pixels smooth the edges)
    const scale = Math.max(1.5, Math.min(2, window.devicePixelRatio || 1));
    const w = Math.round(host.clientWidth * scale);
    const h = Math.round(host.clientHeight * scale);
    if (w < 2 || h < 2) return;
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    gl.viewport(0, 0, w, h);
    gl.uniform2f(u.uR, w, h);
    gl.uniform1f(u.uP, now.p);
    gl.uniform1f(u.uW, now.w);
    gl.uniform1f(u.uRun, now.run);
    gl.uniform1f(u.uDone, now.done);
    gl.uniform1f(u.uOut, now.out);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  };
  const jump = () => {
    now.p = want.p;
    now.run = want.run ? 1 : 0;
    now.done = want.done ? 1 : 0;
    now.out = 0;
  };
  /** Goes towards what is wanted. False = it's there. */
  const ease = (dt: number): boolean => {
    if (now.out > 0) {
      now.out += dt / OUT;
      if (now.out >= 1) {
        now.out = now.p = now.done = 0;
      }
      return true;
    }
    let moves = false;
    const to = { p: want.p, run: want.run ? 1 : 0, done: want.done ? 1 : 0 };
    for (const k of ["p", "run", "done"] as const) {
      const d = to[k] - now[k];
      if (Math.abs(d) < 0.002) now[k] = to[k];
      else {
        now[k] += d * (1 - Math.exp(-dt * 3.5));
        moves = true;
      }
    }
    return moves;
  };
  const frame = (t: number) => {
    raf = 0;
    if (gone || !seen || isFxIdle()) return;
    // (the first frame can be older than its start)
    const dt = Math.min(Math.max(t - last, 0) / 1000, 0.1);
    const works = want.run && !want.still;
    const calm = now.out === 0 && Math.abs(want.p - now.p) < 0.002 && now.run === (want.run ? 1 : 0) && now.done === (want.done ? 1 : 0);
    if (!calm || t - last >= PACE) {
      last = t;
      now.w += dt * now.run;
      const moves = ease(dt);
      draw();
      if (!moves && !works) return;
    }
    raf = requestAnimationFrame(frame);
  };
  const go = () => {
    if (gone || !loaded || !set || raf) return;
    if (want.still) {
      jump();
      draw();
      return;
    }
    last = performance.now();
    raf = requestAnimationFrame(frame);
  };

  void pack
    .then((picture) => {
      if (gone) return;
      gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, true);
      gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, true);
      gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, picture);
      for (const side of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D, side, gl.CLAMP_TO_EDGE);
      for (const way of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D, way, gl.LINEAR);
      loaded = true;
      jump();
      draw();
      canvas.style.opacity = "1";
      go();
    })
    .catch(() => {});
  const offIdle = onFxIdle((idle) => !idle && go());
  const onScreen = new IntersectionObserver(([e]) => {
    seen = e.isIntersecting;
    if (seen) go();
  });
  onScreen.observe(host);
  const sized = new ResizeObserver(() => loaded && set && draw());
  sized.observe(host);

  return {
    set: (look) => {
      Object.assign(want, look);
      if (!set) jump();
      set = true;
      go();
    },
    collect: () => {
      if (want.still || !loaded) return;
      now.out = 0.001;
      go();
    },
    stop: () => {
      gone = true;
      cancelAnimationFrame(raf);
      offIdle();
      onScreen.disconnect();
      sized.disconnect();
      canvas.remove();
      gl.getExtension("WEBGL_lose_context")?.loseContext();
    },
  };
}
