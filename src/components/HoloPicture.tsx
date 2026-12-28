import { useEffect, useRef, useState } from "react";
import { holoMask } from "@/api/library";
import { isFxIdle } from "@/lib/fx";
import { useHoloLook } from "@/lib/holoLook";
import { createHoloPicture, foilLives, type HoloFoil, type HoloPicture as Drawing } from "@/lib/holoPicture";

/** Longest side that goes to the graphics card (zoomed in further the picture itself shows). */
const MAX_SIDE = 3072;
/** Longest side of the copy the mask is made from, the network works at 1024. */
const MASK_SIDE = 1024;
/** A living foil is drawn this often while the mouse rests. */
const LIVE_MS = 33;
/** How far the card turns, in degrees. */
const TILT = 7;
/** The card is a bit smaller than the picture, so its turned corners fit on the stage. */
const SHRINK = 0.045;

/** The light runs over the card once at the start (s), faster in a preview. */
const INTRO = 1.8;
const INTRO_PREVIEW = 1.2;

/** "PREVIEW" twice, the second line shifted by half: repeated it covers the picture. */
const PREVIEW_MARK = `url("data:image/svg+xml,${encodeURIComponent(
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 600 260"><g fill="#fff" stroke="#000" stroke-opacity=".28" stroke-width="3" paint-order="stroke" font-family="Segoe UI,Arial,sans-serif" font-weight="800" font-size="104" text-anchor="middle"><text x="300" y="102" textLength="500">PREVIEW</text><text x="0" y="232" textLength="500">PREVIEW</text><text x="600" y="232" textLength="500">PREVIEW</text></g></svg>',
)}")`;

/** The displayed picture, at most `side` px long. */
function shrink(img: HTMLImageElement, side: number): Promise<ImageBitmap> {
  const k = Math.min(1, side / Math.max(img.naturalWidth, img.naturalHeight));
  return createImageBitmap(img, {
    resizeWidth: Math.max(1, Math.round(img.naturalWidth * k)),
    resizeHeight: Math.max(1, Math.round(img.naturalHeight * k)),
    resizeQuality: "high",
  });
}

// the masks being made right now (a card's still and the mouse on it ask for the same one)
const making = new Map<string, Promise<HTMLImageElement>>();

/** The mask of a picture, made if it isn't there yet. mark keeps smaller copies' masks apart. */
export function maskOf(
  kind: "subject" | "depth",
  img: HTMLImageElement,
  path: string,
  mark = 0,
): Promise<HTMLImageElement> {
  const ratio = mark + Math.round((img.naturalWidth * 1000) / img.naturalHeight);
  const key = `${kind}|${ratio}|${path}`;
  let mask = making.get(key);
  if (!mask) {
    mask = makeMask(kind, img, path, ratio).finally(() => making.delete(key));
    making.set(key, mask);
  }
  return mask;
}

async function makeMask(
  kind: "subject" | "depth",
  img: HTMLImageElement,
  path: string,
  ratio: number,
): Promise<HTMLImageElement> {
  let url = await holoMask(kind, path, ratio);
  if (!url) {
    const small = await shrink(img, MASK_SIDE);
    const cv = document.createElement("canvas");
    cv.width = small.width;
    cv.height = small.height;
    cv.getContext("2d")?.drawImage(small, 0, 0);
    small.close();
    url = await holoMask(kind, path, ratio, cv.toDataURL("image/jpeg", 0.92));
  }
  if (!url) throw new Error("no mask");
  const mask = new Image();
  mask.src = url;
  await mask.decode();
  return mask;
}

interface HoloProps {
  /** The displayed file (the mask is kept for it). */
  path: string;
  /** The depth model is there: real depth instead of two flat layers. */
  depth: boolean;
  /** false fades back to the plain picture. */
  on: boolean;
  /** Only a look at it: "PREVIEW" lies over the picture. */
  preview?: boolean;
  view: { scale: number; tx: number; ty: number };
  dragging: boolean;
  /** The foil of the picture's card, else the picked one. */
  card?: HoloFoil;
  onBusy: (busy: boolean) => void;
  /** It's drawn and starts to shine. */
  onShown?: () => void;
  onFail: (error: string) => void;
}

/**
 * Holo over the viewer's picture: the background turns into the foil of a trading card,
 * the subject floats in front of it, and the whole card tilts with the mouse. Lies on top
 * of the <img> next to it (same place, zoom and pan) and lets every click through to it.
 * Only draws while something moves (a living foil always does).
 */
export function HoloPicture(props: HoloProps) {
  // stays a moment after switching off, to fade out
  const [kept, setKept] = useState(false);
  useEffect(() => {
    if (props.on) setKept(true);
  }, [props.on]);
  return props.on || kept ? <Card {...props} onGone={() => setKept(false)} /> : null;
}

function Card({
  path,
  depth,
  on,
  preview = false,
  view,
  dragging,
  card,
  onBusy,
  onShown,
  onFail,
  onGone,
}: HoloProps & { onGone: () => void }) {
  const boxRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const markRef = useRef<HTMLDivElement>(null);
  // (it stays one while it fades out)
  const marked = useRef(preview);
  if (on) marked.current = preview;
  const { foil: picked, strength } = useHoloLook();
  const foil = card ?? picked;
  const live = useRef({ on, scale: view.scale, foil, strength, onBusy, onShown, onFail, onGone });
  live.current = { on, scale: view.scale, foil, strength, onBusy, onShown, onFail, onGone };
  // redraw / carry on (set once the drawing is there)
  const wake = useRef<(resized?: boolean) => void>(() => {});

  useEffect(() => {
    const box = boxRef.current;
    const canvas = canvasRef.current;
    const img = box?.parentElement?.querySelector<HTMLImageElement>("img[data-viewer-frame]");
    if (!box || !canvas || !img) return;
    let alive = true;
    let drawing: Drawing | null = null;
    let raf = 0;
    const still =
      window.matchMedia("(prefers-reduced-motion: reduce)").matches ||
      document.documentElement.dataset.animations === "off";

    const target = { x: 0, y: 0 };
    const cur = { x: 0, y: 0, s: 0 };
    let last = 0;
    let begin = 0;
    let time = 0;
    let beat = 0;
    let moved = false;
    // the plain picture stays there invisibly and keeps taking the clicks
    let shown = false;
    const show = (v: boolean) => {
      shown = v;
      canvas.style.visibility = v ? "visible" : "hidden";
      img.style.opacity = v ? "0" : "";
    };

    const layout = () => {
      if (!drawing) return;
      const [w, h] = [img.offsetWidth, img.offsetHeight];
      if (!w || !h) return;
      box.style.left = `${img.offsetLeft}px`;
      box.style.top = `${img.offsetTop}px`;
      box.style.width = `${w}px`;
      box.style.height = `${h}px`;
      // without any rounding (Iridescent) the browser draws the slanted edges as steps
      if (getComputedStyle(canvas).borderRadius === "0px") canvas.style.borderRadius = "1px";
      const px = window.devicePixelRatio * Math.max(1, live.current.scale);
      const k = Math.min(1, MAX_SIDE / (Math.max(w, h) * px)) * px;
      drawing.resize(Math.round(w * k), Math.round(h * k));
      // a new size empties the canvas, don't wait for the next frame
      if (shown) drawing.draw(cur.x, cur.y, cur.s, time);
    };

    const frame = (now: number) => {
      raf = 0;
      if (!drawing) return;
      const dt = Math.min(0.05, last ? (now - last) / 1000 : 0.016);
      last = now;
      if (!begin) begin = now;
      const { on, scale, foil, strength } = live.current;
      const ease = 1 - Math.exp(-dt * 8);
      // once at the start the light runs over the card, so the effect shows without a mouse
      const t = (now - begin) / 1000;
      const quick = marked.current;
      const way = t / (quick ? INTRO_PREVIEW : INTRO);
      const intro = !still && !moved && on && way < 1;
      const sweep = intro ? Math.sin(way * Math.PI * 2) * Math.sin(way * Math.PI) : 0;
      const tx = on ? target.x + sweep * 0.8 : 0;
      const ty = on ? target.y - sweep * 0.45 : 0;
      cur.x += (tx - cur.x) * ease;
      cur.y += (ty - cur.y) * ease;
      cur.s += ((on ? 1 : 0) - cur.s) * (1 - Math.exp(-dt * (!on ? 9 : quick ? 7 : 4)));
      if (on && cur.s > 0.995) cur.s = 1;
      drawing.foil(foil, strength / 100);
      const lives = foilLives(foil) && !still;
      if (lives) time += dt;
      drawing.draw(cur.x, cur.y, cur.s, time);
      if (!still) {
        // zoomed in it's about the details, the card turns less
        const f = (TILT * cur.s) / Math.max(1, scale);
        canvas.style.transform = `scale(${(1 - SHRINK * cur.s).toFixed(4)}) rotateX(${(-cur.y * f).toFixed(2)}deg) rotateY(${(cur.x * f).toFixed(2)}deg)`;
      }
      if (!shown) show(true);
      // it lies on the card and turns with it
      const mark = markRef.current;
      if (mark) {
        mark.style.opacity = quick ? cur.s.toFixed(3) : "0";
        mark.style.transform = canvas.style.transform;
      }
      if (!on && cur.s < 0.01) {
        show(false);
        live.current.onGone();
        return;
      }
      const rest = Math.abs(tx - cur.x) + Math.abs(ty - cur.y) < 0.0015 && (cur.s === 1 || !on) && !intro;
      if (rest && on) {
        if (lives) beat = window.setTimeout(next, LIVE_MS);
        else last = 0;
      } else raf = requestAnimationFrame(frame);
    };
    // the window isn't in use: the foil waits
    const next = () => {
      if (isFxIdle()) beat = window.setTimeout(next, 400);
      else run();
    };
    const run = () => {
      window.clearTimeout(beat);
      if (!live.current.on && !shown) live.current.onGone();
      else if (!raf && drawing) raf = requestAnimationFrame(frame);
    };
    wake.current = (resized) => {
      if (resized) layout();
      run();
    };

    const onMove = (e: MouseEvent) => {
      const r = img.getBoundingClientRect();
      // the edge of the picture is the full turn, a bit of room around it doesn't flip it
      const at = (p: number, from: number, size: number) =>
        Math.max(-1, Math.min(1, ((p - from) / Math.max(1, size)) * 2 - 1));
      target.x = at(e.clientX, r.left, r.width);
      target.y = at(e.clientY, r.top, r.height);
      moved = true;
      run();
    };
    const onLeave = () => {
      target.x = 0;
      target.y = 0;
      run();
    };
    const onLost = (e: Event) => {
      // the graphics driver restarted: back to the plain picture
      e.preventDefault();
      if (!drawing) return;
      drawing = null;
      show(false);
    };
    window.addEventListener("mousemove", onMove);
    document.documentElement.addEventListener("mouseleave", onLeave);
    canvas.addEventListener("webglcontextlost", onLost);
    const ro = new ResizeObserver(() => wake.current(true));
    ro.observe(img);
    if (box.parentElement) ro.observe(box.parentElement);

    // a moment of rest first: paging through quickly makes no masks
    let start = 0;
    const make = async () => {
      live.current.onBusy(true);
      try {
        await img.decode();
        const mask = await maskOf("subject", img, path);
        // it's an extra, the flat holo works without
        const near = depth
          ? await maskOf("depth", img, path).catch((e) => {
              if (`${e}` === "skipped") throw e;
              console.warn("holo depth:", e);
              return null;
            })
          : null;
        const picture = await shrink(img, MAX_SIDE);
        if (alive) {
          drawing = createHoloPicture(canvas, picture, mask, near);
          if (!drawing) throw new Error("WebGL2 isn't available");
          wake.current(true);
          live.current.onShown?.();
        }
        picture.close();
      } catch (e) {
        if (!alive) return;
        // the picture before was asked for in between
        if (`${e}` === "skipped") start = window.setTimeout(make, 300);
        else live.current.onFail(`${e}`);
      } finally {
        if (alive) live.current.onBusy(false);
      }
    };
    start = window.setTimeout(make, 160);

    return () => {
      alive = false;
      window.clearTimeout(start);
      window.clearTimeout(beat);
      cancelAnimationFrame(raf);
      ro.disconnect();
      window.removeEventListener("mousemove", onMove);
      document.documentElement.removeEventListener("mouseleave", onLeave);
      canvas.removeEventListener("webglcontextlost", onLost);
      live.current.onBusy(false);
      wake.current = () => {};
      show(false);
      drawing?.dispose();
      drawing = null;
    };
  }, [path, depth]);

  useEffect(() => wake.current(), [on, foil, strength]);
  useEffect(() => wake.current(true), [view.scale]);

  return (
    <div
      ref={boxRef}
      aria-hidden
      className="pointer-events-none absolute [perspective:1100px]"
      style={{
        transform: `translate(${view.tx}px, ${view.ty}px) scale(${view.scale})`,
        transition: dragging ? "none" : "transform 180ms ease-out",
      }}
    >
      <canvas
        ref={canvasRef}
        className="invisible h-full w-full rounded-lg shadow-2xl [will-change:transform]"
      />
      <div ref={markRef} className="absolute inset-0 overflow-hidden rounded-lg opacity-0 [container-type:size]">
        <div
          className="absolute left-1/2 top-1/2 h-[150cqmax] w-[150cqmax] -translate-x-1/2 -translate-y-1/2 -rotate-[28deg] opacity-40"
          style={{ backgroundImage: PREVIEW_MARK, backgroundPosition: "center", backgroundSize: "92cqmin auto" }}
        />
      </div>
    </div>
  );
}

/** A tilted card with the light running over it, drawn like the lucide icons. */
export function HoloIcon({ className }: { className?: string }) {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      className={className}
      aria-hidden
    >
      <path d="M8.2 3.4 18.6 5a1.6 1.6 0 0 1 1.3 1.8l-2 12.4a1.6 1.6 0 0 1-1.8 1.3L5.7 18.9a1.6 1.6 0 0 1-1.3-1.8l2-12.4a1.6 1.6 0 0 1 1.8-1.3Z" />
      <path d="m6.2 12.6 6.4-8.4" />
      <path d="m8.6 18.6 9.9-12.9" />
    </svg>
  );
}
