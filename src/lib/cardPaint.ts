/**
 * Moving pictures on the backs of cards. One hidden WebGL canvas per kind draws every card in
 * turn, the cards only get copies (a page of cards needs one context). A fragment shader gets
 * `at` (-1..1, y down), uT (seconds), uSeed and uPx (the size of a pixel in `at`).
 */
import { isFxIdle, onFxIdle } from "@/lib/fx";

const MAX = 640;
const VERT = "attribute vec2 a; varying vec2 at; void main() { at = vec2(a.x, -a.y); gl_Position = vec4(a, 0.0, 1.0); }";

interface Picture {
  to: HTMLCanvasElement;
  g: CanvasRenderingContext2D;
  seed: number;
  /** Seconds it has been moving. */
  t: number;
  on: boolean;
}

type Gpu = {
  canvas: HTMLCanvasElement;
  gl: WebGLRenderingContext;
  u: Record<string, WebGLUniformLocation | null>;
  /** Its picture is there. Until then nothing is drawn, the still picture shows. */
  ready: boolean;
};

/** `run(false)` holds the picture where it is. */
export type CardPicture = { run: (on: boolean) => void; stop: () => void };

function start(name: string, frag: string, picture: boolean): Gpu | null {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = MAX;
  // (it's copied right after drawing, so the buffer doesn't have to be kept)
  const gl = canvas.getContext("webgl", { alpha: true, premultipliedAlpha: true, antialias: false, depth: false });
  if (!gl) return null;
  const p = gl.createProgram();
  if (!p) return null;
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
    gl.attachShader(p, s);
  }
  gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS)) return null;
  gl.useProgram(p);
  gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
  gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
  const a = gl.getAttribLocation(p, "a");
  gl.enableVertexAttribArray(a);
  gl.vertexAttribPointer(a, 2, gl.FLOAT, false, 0, 0);
  return { canvas, gl, u: Object.fromEntries(["uT", "uSeed", "uPx"].map((n) => [n, gl.getUniformLocation(p, n)])), ready: !picture };
}

/** Give the shader its picture (uPicture, 0..1 from the top left). */
async function load({ gl }: Gpu, url: string) {
  const img = new Image();
  img.src = url;
  await img.decode();
  gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
  gl.pixelStorei(gl.UNPACK_COLORSPACE_CONVERSION_WEBGL, gl.NONE);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGB, gl.RGB, gl.UNSIGNED_BYTE, img);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
}

/**
 * Returns the function that puts such a picture into a canvas (null without WebGL). `sharp` =
 * pixels per pixel on the screen; something soft needs only half of them. `together` = all of
 * them show the same moment. `picture` = a picture the shader reads as uPicture.
 */
export function cardPainter(
  name: string,
  frag: string,
  { sharp = 1, together = false, picture }: { sharp?: number; together?: boolean; picture?: string } = {},
): (to: HTMLCanvasElement, seed: number) => CardPicture | null {
  const all = new Set<Picture>();
  let gpu: Gpu | null = null;
  let raf = 0;
  let last = 0;
  let time = 0;
  let offIdle: (() => void) | null = null;

  const draw = (b: Picture) => {
    if (!gpu?.ready) return;
    const { canvas, gl, u } = gpu;
    const scale = Math.min(window.devicePixelRatio || 1, 2) * sharp;
    const fit = Math.min(1, MAX / Math.max(1, b.to.clientWidth * scale, b.to.clientHeight * scale));
    const w = Math.round(b.to.clientWidth * scale * fit);
    const h = Math.round(b.to.clientHeight * scale * fit);
    if (w < 2 || h < 2) return;
    if (b.to.width !== w || b.to.height !== h) {
      b.to.width = w;
      b.to.height = h;
    }
    gl.viewport(0, 0, w, h);
    gl.uniform1f(u.uT, b.t);
    gl.uniform1f(u.uSeed, b.seed);
    gl.uniform1f(u.uPx, 2 / w);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    b.g.clearRect(0, 0, w, h);
    // (the picture starts at the bottom left)
    b.g.drawImage(canvas, 0, MAX - h, w, h, 0, 0, w, h);
  };

  const frame = (now: number) => {
    raf = 0;
    const dt = Math.min((now - last) / 1000, 0.1);
    last = now;
    time += dt;
    let any = false;
    for (const b of all) {
      if (!b.on) continue;
      any = true;
      b.t = together ? time : b.t + dt;
      draw(b);
    }
    if (any && !isFxIdle()) raf = requestAnimationFrame(frame);
  };

  const go = () => {
    if (raf || isFxIdle()) return;
    last = performance.now();
    raf = requestAnimationFrame(frame);
  };

  return (to, seed) => {
    if (!gpu) {
      const mine = (gpu = start(name, frag, !!picture));
      if (mine && picture)
        load(mine, picture).then(
          () => {
            mine.ready = true;
            if (gpu === mine) all.forEach(draw);
          },
          () => console.warn(`${name}: no picture`),
        );
    }
    const g = to.getContext("2d");
    if (!gpu || !g) return null;
    const b: Picture = { to, g, seed, t: together ? time : 0, on: false };
    all.add(b);
    offIdle ??= onFxIdle((idle) => !idle && go());
    draw(b);
    return {
      run: (on) => {
        b.on = on;
        if (on) go();
      },
      stop: () => {
        all.delete(b);
        if (all.size) return;
        cancelAnimationFrame(raf);
        raf = 0;
        offIdle?.();
        offIdle = null;
        gpu?.gl.getExtension("WEBGL_lose_context")?.loseContext();
        gpu = null;
      },
    };
  };
}
