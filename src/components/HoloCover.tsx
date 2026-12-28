import { useEffect, useRef, useState } from "react";
import type { MotionValue } from "framer-motion";
import { useTileOffScreen } from "@/components/TileGate";
import { isFxIdle, useFx } from "@/lib/fx";
import { useShine } from "@/lib/holoCards";
import { useHoloLook } from "@/lib/holoLook";
import { createHoloPicture, foilLives, type HoloFoil, type HoloPicture } from "@/lib/holoPicture";
import { coverLayers, REST, useStill } from "@/lib/holoStill";
import { isGifPath } from "@/lib/playGifs";
import { isTauri } from "@/lib/tauri";
import { isVideoPath } from "@/lib/videoThumb";

/** The mouse rests this long on a card before its cover turns into a holo. */
const REST_MS = 180;
/** A living foil is drawn this often while the mouse rests. */
const LIVE_MS = 33;
/** How far the card turns, in degrees. */
const TILT = 5;
/** What counts as the card around a cover (the light follows the mouse on it). */
const TILE = "[data-holo-tile],[data-kbd-tile]";

/** The card's turn, set by the holo while it runs (motion values of the card itself). */
export interface CardTilt {
  rotateX: MotionValue<number>;
  rotateY: MotionValue<number>;
  transformPerspective: MotionValue<number>;
}

// one drawing for all cards, it moves to the one under the mouse
let canvas: HTMLCanvasElement | null = null;
let drawing: HoloPicture | null = null;
let leave: (() => void) | null = null;

function newCanvas(): HTMLCanvasElement {
  const cv = document.createElement("canvas");
  cv.className = "absolute inset-0 h-full w-full object-cover";
  // the graphics driver restarted: the plain cover stays, the next card gets a new canvas
  cv.addEventListener("webglcontextlost", () => {
    if (cv !== canvas) return;
    canvas = drawing = null;
    leave?.();
  });
  return cv;
}

interface CoverProps {
  path?: string;
  /** The mouse is on the card; left out = it looks itself (at the tile around it). */
  on?: boolean;
  tilt?: CardTilt;
  /** The foil, when it isn't up to the pulled cards (a pack being opened). */
  foil?: HoloFoil;
}

/**
 * The holo of a cover whose card was pulled: a still picture at rest, the living holo
 * under the mouse. Lies over the cover's <img> (same crop). Needs the "isnet" model once
 * per cover, without it the cover just stays as it is.
 */
export function HoloCover(props: CoverProps) {
  const shine = useShine(props.path);
  const { path } = props;
  if (!path || !isTauri() || isVideoPath(path) || isGifPath(path)) return null;
  const card = props.foil ?? shine?.foil;
  return card ? <Shining {...props} path={path} card={card} /> : null;
}

function Shining({ path, on, tilt, card }: CoverProps & { path: string; card: HoloFoil }) {
  const ref = useRef<HTMLSpanElement>(null);
  const live = useFx("covers");
  const { strength } = useHoloLook();
  const offScreen = useTileOffScreen();
  const [over, setOver] = useState(false);
  const own = on === undefined;
  useEffect(() => {
    const tile = own ? ref.current?.closest<HTMLElement>(TILE) : null;
    if (!tile) return;
    const enter = () => setOver(true);
    const out = () => setOver(false);
    tile.addEventListener("mouseenter", enter);
    tile.addEventListener("mouseleave", out);
    return () => {
      tile.removeEventListener("mouseenter", enter);
      tile.removeEventListener("mouseleave", out);
    };
  }, [own]);
  const hovered = live && (on ?? over);
  // stays a moment after the mouse left, to fade out
  const [kept, setKept] = useState(false);
  useEffect(() => {
    if (hovered) setKept(true);
  }, [hovered]);
  const still = useStill(path, card, strength, !offScreen);

  return (
    <>
      <span ref={ref} hidden />
      {still && (
        <img
          src={still}
          alt=""
          aria-hidden
          draggable={false}
          data-holo-still=""
          className="holo-still pointer-events-none absolute inset-0 h-full w-full object-cover"
        />
      )}
      {(hovered || kept) && (
        <Holo
          path={path}
          on={hovered}
          tilt={tilt}
          foil={card}
          strength={strength}
          onGone={() => setKept(false)}
        />
      )}
    </>
  );
}

function Holo({
  path,
  on,
  tilt,
  foil,
  strength,
  onGone,
}: {
  path: string;
  on: boolean;
  tilt?: CardTilt;
  foil: HoloFoil;
  strength: number;
  onGone: () => void;
}) {
  const hostRef = useRef<HTMLDivElement>(null);
  const live = useRef({ on, foil, strength, tilt, onGone });
  live.current = { on, foil, strength, tilt, onGone };
  const wake = useRef<() => void>(() => {});

  useEffect(() => {
    const host = hostRef.current;
    const card = host?.closest<HTMLElement>(TILE);
    if (!host || !card) return;
    const still = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    let alive = true;
    let mine = false;
    let raf = 0;
    let last = 0;
    let time = 0;
    let beat = 0;
    // (it shines at rest too: starts from there and goes back to it)
    const rest = REST;
    const target = { ...rest };
    // s = how much the mouse is on it
    const cur = { ...rest, s: 0 };

    const turn = (x: number, y: number) => {
      const t = live.current.tilt;
      if (!t || still) return;
      t.transformPerspective.set(x || y ? 900 : 0);
      t.rotateX.set(-y * TILT);
      t.rotateY.set(x * TILT);
    };
    const stop = () => {
      if (!mine) return;
      mine = false;
      leave = null;
      cancelAnimationFrame(raf);
      window.clearTimeout(beat);
      raf = 0;
      host.replaceChildren();
      delete card.dataset.holo;
      turn(0, 0);
      live.current.onGone();
    };

    const frame = (now: number) => {
      raf = 0;
      if (!mine || !drawing) return;
      const dt = Math.min(0.05, last ? (now - last) / 1000 : 0.016);
      last = now;
      const { on, foil, strength } = live.current;
      const ease = 1 - Math.exp(-dt * 8);
      const { x: tx, y: ty } = on ? target : rest;
      cur.x += (tx - cur.x) * ease;
      cur.y += (ty - cur.y) * ease;
      cur.s += ((on ? 1 : 0) - cur.s) * (1 - Math.exp(-dt * (on ? 5 : 10)));
      if (on && cur.s > 0.995) cur.s = 1;
      const off = Math.abs(tx - cur.x) + Math.abs(ty - cur.y);
      if (!on && cur.s < 0.01 && off < 0.02) return stop();
      drawing.foil(foil, strength / 100);
      const lives = foilLives(foil) && !still;
      if (lives) time += dt;
      drawing.draw(cur.x, cur.y, 1, time);
      turn(cur.x * cur.s, cur.y * cur.s);
      if (on && cur.s === 1 && off < 0.002) {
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
      if (mine && !raf) raf = requestAnimationFrame(frame);
      else if (!mine && !live.current.on) live.current.onGone();
    };
    wake.current = run;

    const onMove = (e: MouseEvent) => {
      const r = card.getBoundingClientRect();
      const at = (p: number, from: number, size: number) =>
        Math.max(-1, Math.min(1, ((p - from) / Math.max(1, size)) * 2 - 1));
      target.x = at(e.clientX, r.left, r.width);
      target.y = at(e.clientY, r.top, r.height);
      if (mine) run();
    };
    card.addEventListener("mousemove", onMove);

    let timer = 0;
    const make = async () => {
      // wheeling through the grid or the window isn't in use: look again later
      if (host.closest("[data-scrolling]") || isFxIdle()) {
        timer = window.setTimeout(make, 200);
        return;
      }
      try {
        const { picture, mask, depth } = await coverLayers(path);
        if (alive && live.current.on) {
          leave?.(); // the card before was still fading out
          canvas ??= newCanvas();
          if (drawing) drawing.load(picture, mask, depth);
          else drawing = createHoloPicture(canvas, picture, mask, depth);
          if (drawing) {
            // finer than the card shows it: it's scaled up a bit and slanted
            const k =
              Math.max(host.offsetWidth / picture.width, host.offsetHeight / picture.height) *
              window.devicePixelRatio *
              1.6;
            drawing.resize(Math.round(picture.width * k), Math.round(picture.height * k));
            drawing.foil(live.current.foil, live.current.strength / 100);
            drawing.draw(cur.x, cur.y, 1);
            host.append(canvas);
            canvas.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 160 });
            // the card's own holo steps back
            card.dataset.holo = "";
            mine = true;
            leave = stop;
            run();
          }
        }
        picture.close();
      } catch (e) {
        // another card asked in between, else: no model, no picture, the cover stays plain
        if (`${e}` === "skipped" && alive && live.current.on) timer = window.setTimeout(make, 300);
      }
    };
    timer = window.setTimeout(make, REST_MS);

    return () => {
      alive = false;
      window.clearTimeout(timer);
      card.removeEventListener("mousemove", onMove);
      wake.current = () => {};
      stop();
    };
  }, [path]);

  useEffect(() => wake.current(), [on, foil, strength]);

  return <div ref={hostRef} aria-hidden className="pointer-events-none absolute inset-0" />;
}
