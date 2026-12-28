/**
 * The wind on the back of a sakura card: petals come off the left side of the logo and are
 * carried away up to the left. One loop draws all backs that face the user.
 */
import petalUrl from "@/assets/cards/back-sakura-petal.webp";
import { isFxIdle, onFxIdle } from "@/lib/fx";

/** Everything is measured in hundredths of the card's width, like the picture was drawn. */
const FROM = { x: 32, y: 72 };
const DIR = { x: -0.622, y: -0.783 };
const COUNT = 30;
/** The picture has three petals side by side, light to dark. */
const CELL = { w: 105, h: 144, len: 135 };

interface Petal {
  /** Seconds on its way, and how long it takes. */
  t: number;
  life: number;
  side: number;
  size: number;
  turn: number;
  spin: number;
  flip: number;
  sway: number;
  tone: number;
}

interface Wind {
  to: HTMLCanvasElement;
  g: CanvasRenderingContext2D;
  petals: Petal[];
  t: number;
  on: boolean;
}

const winds = new Set<Wind>();
let sprite: HTMLImageElement | null = null;
let raf = 0;
let last = 0;
let offIdle: (() => void) | null = null;

const between = (a: number, b: number) => a + Math.random() * (b - a);

function petal(fresh: boolean): Petal {
  const life = between(9, 15);
  return {
    t: fresh ? 0 : Math.random() * life,
    life,
    side: between(-1, 1),
    size: between(3.3, 6.8),
    turn: between(0, 6.28),
    spin: between(0.25, 0.9) * (Math.random() < 0.5 ? -1 : 1),
    flip: between(0.6, 1.5),
    sway: between(0, 6.28),
    tone: Math.random() < 0.55 ? 0 : Math.random() < 0.65 ? 1 : 2,
  };
}

function draw(w: Wind, dt: number): void {
  if (!sprite?.complete || !sprite.naturalWidth) return;
  const { to, g } = w;
  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  const width = Math.round(to.clientWidth * dpr);
  const height = Math.round(to.clientHeight * dpr);
  if (width < 2) return;
  if (to.width !== width || to.height !== height) {
    to.width = width;
    to.height = height;
  }
  const unit = width / 100;
  g.setTransform(1, 0, 0, 1, 0, 0);
  g.clearRect(0, 0, width, height);
  g.imageSmoothingQuality = "high";
  // the wind comes in gusts
  const gust = 1 + 0.35 * Math.sin(w.t * 0.7) + 0.2 * Math.sin(w.t * 1.73 + 1);
  w.t += dt;
  for (let i = 0; i < w.petals.length; i++) {
    const p = w.petals[i];
    p.t += dt * gust;
    const k = p.t / p.life;
    // it comes loose slowly, then the wind has it
    const way = 88 * (0.35 * k + 0.65 * k * k * (1.6 - 0.6 * k));
    const across = p.side * (8 + way * 0.24) - 9 * Math.sin(way * 0.055) + 1.6 * Math.sin(p.t * 1.1 + p.sway) * Math.min(1, k * 4);
    const x = FROM.x + DIR.x * way - DIR.y * across;
    const y = FROM.y + DIR.y * way + DIR.x * across;
    if (k >= 1 || x < -6 || y < -6) {
      w.petals[i] = petal(true);
      continue;
    }
    const lay = 0.25 + 0.75 * Math.abs(Math.cos(p.t * p.flip + p.sway));
    const h = (p.size * unit * CELL.h) / CELL.len;
    const wide = (h * CELL.w) / CELL.h;
    const turn = p.turn + p.t * p.spin;
    g.setTransform(Math.cos(turn) * lay, Math.sin(turn) * lay, -Math.sin(turn), Math.cos(turn), x * unit, y * unit);
    g.globalAlpha = Math.min(1, k * 9, (1 - k) * 6);
    g.drawImage(sprite, p.tone * CELL.w, 0, CELL.w, CELL.h, -wide / 2, -h / 2, wide, h);
  }
}

function frame(now: number): void {
  raf = 0;
  const dt = Math.min((now - last) / 1000, 0.1);
  last = now;
  let any = false;
  for (const w of winds) {
    if (!w.on) continue;
    any = true;
    draw(w, dt);
  }
  if (any && !isFxIdle()) raf = requestAnimationFrame(frame);
}

function go(): void {
  if (raf || isFxIdle()) return;
  last = performance.now();
  raf = requestAnimationFrame(frame);
}

/** Let petals fly in this canvas. `run(false)` holds them where they are. */
export function addPetalWind(to: HTMLCanvasElement): { run: (on: boolean) => void; stop: () => void } | null {
  const g = to.getContext("2d");
  if (!g) return null;
  if (!sprite) {
    sprite = new Image();
    sprite.src = petalUrl;
  }
  const w: Wind = { to, g, petals: Array.from({ length: COUNT }, () => petal(false)), t: Math.random() * 20, on: false };
  winds.add(w);
  offIdle ??= onFxIdle((idle) => !idle && go());
  return {
    run: (on) => {
      w.on = on;
      if (on) go();
    },
    stop: () => {
      winds.delete(w);
      if (winds.size) return;
      cancelAnimationFrame(raf);
      raf = 0;
      offIdle?.();
      offIdle = null;
    },
  };
}
