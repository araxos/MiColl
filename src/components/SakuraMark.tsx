import { useEffect, useRef, useSyncExternalStore } from "react";
import { isFxIdle, useFxLive } from "@/lib/fx";
import { cn } from "@/lib/utils";
import glassUrl from "@/assets/icons/micoll-logo-sakura-glass.png";

/**
 * Header logo on sakura: the M as pink glass (scripts/make-sakura-logo.py). Now and then
 * a light runs over it, it breaks up into petals, they circle and the M grows back.
 * Random timing on purpose so it doesn't feel like a loop. With animations off it's
 * just the picture.
 */

/** Min/max rest between two runs. */
const MIN_HOLD_MS = 15_000;
const MAX_HOLD_MS = 50_000;
const RUN_MS = 3600;

/* The timer lives in the module (not the component), because every page mounts a
   new header. A remount just joins the running clock. */
let startedAt = 0;
let running = false;
let timer: ReturnType<typeof setTimeout> | undefined;
const listeners = new Set<() => void>();

function arm() {
  const hold = running ? RUN_MS : MIN_HOLD_MS + Math.random() * (MAX_HOLD_MS - MIN_HOLD_MS);
  timer = setTimeout(() => {
    // not while the effects rest, or it would pop up half way through on the way back
    running = !running && !isFxIdle();
    if (running) startedAt = performance.now();
    arm();
    listeners.forEach((fn) => fn());
  }, hold);
}

function subscribe(fn: () => void) {
  listeners.add(fn);
  if (timer === undefined) arm();
  // never stopped, stopping it would reset the timing on the next page
  return () => {
    listeners.delete(fn);
  };
}

export function SakuraMark({ className }: { className?: string }) {
  const due = useSyncExternalStore(
    subscribe,
    () => running,
    () => false,
  );
  const live = useFxLive("logo");
  const img = useRef<HTMLImageElement>(null);

  return (
    <span className={cn("relative inline-flex", className)}>
      <img
        ref={img}
        src={glassUrl}
        alt=""
        aria-hidden
        draggable={false}
        className="absolute inset-0 h-full w-full"
      />
      {due && live && <PetalRun img={img} />}
    </span>
  );
}

/* ---- the run, all lengths in the 256 units of the logo picture ---- */

const U = 256;
/** The canvas is bigger than the logo so the petals have room. */
const VIEW = 300;
const PAD_X = 22;
const PAD_Y = 14;
/** The M inside the picture (the petal next to it stays where it is). */
const M_W = 206;
const M_TOP = 56;
const M_H = 170;

interface Petal {
  x: number;
  y: number;
  /** When it lets go, 0..1 (the right side first). */
  go: number;
  angle: number;
  radius: number;
  speed: number;
  size: number;
  turn: number;
  spin: number;
  front: CanvasGradient;
  back: CanvasGradient;
}

const clamp = (v: number) => Math.max(0, Math.min(1, v));
const ease = (v: number) => v * v * (3 - 2 * v);

function petalPath(c: CanvasRenderingContext2D) {
  c.beginPath();
  c.moveTo(0, 0.55);
  c.bezierCurveTo(-0.5, 0.33, -0.62, -0.24, -0.22, -0.55);
  c.lineTo(0, -0.37);
  c.lineTo(0.22, -0.55);
  c.bezierCurveTo(0.62, -0.24, 0.5, 0.33, 0, 0.55);
}

/** Spread petals over the M, each in the colour of the glass under it. */
function makePetals(img: HTMLImageElement, c: CanvasRenderingContext2D): Petal[] {
  const probe = document.createElement("canvas");
  probe.width = probe.height = U;
  const p = probe.getContext("2d", { willReadFrequently: true });
  if (!p) return [];
  p.drawImage(img, 0, 0, U, U);
  const px = p.getImageData(0, 0, U, U).data;
  const shade = (o: number, dim: number) => {
    const mix = (i: number, to: number, k: number) => Math.round((px[o + i] + (to - px[o + i]) * k) * dim);
    const g = c.createLinearGradient(0, 0.5, 0, -0.6);
    g.addColorStop(0, `rgb(${mix(0, 214, 0.45)},${mix(1, 50, 0.45)},${mix(2, 134, 0.45)})`);
    g.addColorStop(1, `rgb(${mix(0, 255, 0.6)},${mix(1, 228, 0.6)},${mix(2, 242, 0.6)})`);
    return g;
  };
  const out: Petal[] = [];
  for (let i = 0; i < 6000 && out.length < 150; i++) {
    const x = 4 + Math.random() * (M_W - 4);
    const y = M_TOP + Math.random() * M_H;
    const o = ((y | 0) * U + (x | 0)) * 4;
    if (px[o + 3] < 200) continue;
    if (out.some((q) => (q.x - x) ** 2 + (q.y - y) ** 2 < 132)) continue;
    out.push({
      x,
      y,
      go: 1 - ((x / M_W) * 0.62 + (1 - (y - M_TOP) / M_H) * 0.2 + Math.random() * 0.18),
      angle: Math.random() * 6.28,
      radius: 52 + Math.random() * 46,
      speed: 0.8 + Math.random() * 0.5,
      size: 10 + Math.random() * 7,
      turn: Math.random() * 6.28,
      spin: 1.5 + Math.random() * 2.5,
      front: shade(o, 1),
      back: shade(o, 0.84),
    });
  }
  return out;
}

function PetalRun({ img }: { img: React.RefObject<HTMLImageElement | null> }) {
  const ref = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    const cv = ref.current;
    const pic = img.current;
    const c = cv?.getContext("2d");
    if (!cv || !pic || !c) return;
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) return;

    let raf = 0;
    let petals: Petal[] | null = null;
    const size = Math.round(cv.clientWidth * Math.min(3, Math.max(1.5, window.devicePixelRatio)));
    cv.width = cv.height = size;
    const f = size / VIEW;

    const frame = () => {
      const t = (performance.now() - startedAt) / 1000;
      if (t >= RUN_MS / 1000 || !pic.complete || !pic.naturalWidth) {
        pic.style.opacity = "";
        c.clearRect(0, 0, size, size);
        if (t < RUN_MS / 1000) raf = requestAnimationFrame(frame);
        return;
      }
      petals ??= makePetals(pic, c);
      // the canvas draws the glass too, so holes can be cut into it
      pic.style.opacity = "0";
      c.setTransform(1, 0, 0, 1, 0, 0);
      c.clearRect(0, 0, size, size);
      c.setTransform(f, 0, 0, f, PAD_X * f, PAD_Y * f);
      c.drawImage(pic, 0, 0, U, U);

      const sweep = (t - 0.05) / 0.6;
      if (sweep > 0 && sweep < 1) {
        const x = -60 + sweep * 340;
        const g = c.createLinearGradient(x - 30, 0, x + 30, 22);
        g.addColorStop(0, "rgba(255,255,255,0)");
        g.addColorStop(0.5, "rgba(255,255,255,0.55)");
        g.addColorStop(1, "rgba(255,255,255,0)");
        c.globalCompositeOperation = "source-atop";
        c.fillStyle = g;
        c.fillRect(0, 0, U, U);
      }

      // cut a hole where a petal is out
      const away: [Petal, number][] = [];
      c.globalCompositeOperation = "destination-out";
      c.fillStyle = "#000";
      for (const p of petals) {
        const out = clamp((t - 0.75 - p.go * 0.75) / 0.7);
        const back = clamp((t - 2.05 - (1 - p.go) * 0.7) / 0.75);
        if (out <= 0 || back >= 1) continue;
        const open = Math.min(1, out * 4, (1 - back) * 4);
        c.save();
        c.translate(p.x, p.y);
        c.rotate(p.turn);
        c.scale(34 * open, 34 * open);
        petalPath(c);
        c.fill();
        c.restore();
        if (open > 0.7) {
          c.beginPath();
          c.arc(p.x, p.y, 15 * open, 0, 7);
          c.fill();
        }
        away.push([p, ease(out) * (1 - ease(back))]);
      }

      c.globalCompositeOperation = "source-over";
      for (const [p, e] of away) {
        const a = p.angle + t * p.speed * 2.6;
        const x = p.x + (112 + Math.cos(a) * p.radius * 1.05 - p.x) * e;
        const y = p.y + (134 + Math.sin(a) * p.radius * 0.92 - p.y) * e - Math.sin(e * Math.PI) * 16;
        const s = p.size * 1.9 * (0.55 + 0.45 * Math.min(1, e * 3));
        // seen from the side and from behind while it tumbles
        const flip = Math.cos(p.turn + t * p.spin * 2 * e + (1 - e));
        c.save();
        c.translate(x, y);
        c.rotate(p.turn + t * p.spin * e * 1.6);
        c.scale(s * Math.max(0.18, Math.abs(flip)), s);
        c.globalAlpha = Math.min(1, e * 40);
        c.fillStyle = flip > 0 ? p.front : p.back;
        petalPath(c);
        c.fill();
        c.restore();
      }
      raf = requestAnimationFrame(frame);
    };
    frame();
    return () => {
      cancelAnimationFrame(raf);
      pic.style.opacity = "";
    };
  }, [img]);

  return (
    <canvas
      ref={ref}
      aria-hidden
      className="pointer-events-none absolute max-w-none"
      style={{
        left: `${(-PAD_X / U) * 100}%`,
        top: `${(-PAD_Y / U) * 100}%`,
        width: `${(VIEW / U) * 100}%`,
        height: `${(VIEW / U) * 100}%`,
      }}
    />
  );
}
