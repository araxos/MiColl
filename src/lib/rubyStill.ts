import { useEffect, useReducer, type RefObject } from "react";

/**
 * Pyre's card frame as finished pictures. Its glow is several blurs, and drawn live every
 * card on the dashboard works them out again and again. All cards of one size and kind
 * look the same at rest, so the first one draws its frame into a bitmap and the others
 * just show that (RubyCardFrame).
 */
export interface Still {
  /** The frame itself, and the glow around it (apart, its strength can move). */
  frame: string;
  glow: string;
  /** How far the pictures reach over the card's edge (px). */
  pad: number;
}

interface Entry {
  users: number;
  still?: Still;
  /** Cards waiting for it. */
  waiting: Set<() => void>;
}
const cache = new Map<string, Entry>();
/** Sizes kept though no card shows them right now (another page, the size before). */
const SPARE = 6;

/** While the cards are being resized every step is another size, only the last one counts. */
const SETTLE_MS = 160;

function dropSpares(): void {
  const spare = [...cache].filter(([, e]) => e.users === 0);
  for (const [key, e] of spare.slice(0, Math.max(0, spare.length - SPARE))) {
    cache.delete(key);
    if (e.still) {
      URL.revokeObjectURL(e.still.frame);
      URL.revokeObjectURL(e.still.glow);
    }
  }
}

/** Draw one of the frame's svgs, with room around it, and give the picture's URL. */
async function shoot(svg: SVGSVGElement, w: number, h: number, pad: number, dpr: number): Promise<string> {
  const copy = svg.cloneNode(true) as SVGSVGElement;
  // what only shows on hover (hidden by index.css, which the picture doesn't know)
  copy.querySelectorAll(".ruby-ignite, .ruby-tribals").forEach((el) => el.remove());
  copy.removeAttribute("class");
  copy.setAttribute("x", `${pad}`);
  copy.setAttribute("y", `${pad}`);
  copy.setAttribute("overflow", "visible");
  const W = w + 2 * pad;
  const H = h + 2 * pad;
  const xml = `<svg xmlns="http://www.w3.org/2000/svg" width="${W}" height="${H}">${new XMLSerializer().serializeToString(copy)}</svg>`;
  const img = new Image();
  img.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(xml)}`;
  await img.decode();
  const canvas = document.createElement("canvas");
  canvas.width = Math.round(W * dpr);
  canvas.height = Math.round(H * dpr);
  canvas.getContext("2d")!.drawImage(img, 0, 0, canvas.width, canvas.height);
  const blob = await new Promise<Blob | null>((done) => canvas.toBlob(done));
  if (!blob) throw new Error("no picture");
  const url = URL.createObjectURL(blob);
  // decoded before it's shown, so the change from the live frame can't flash
  const ready = new Image();
  ready.src = url;
  await ready.decode();
  return url;
}

/**
 * The finished pictures for this kind and size of card. null = not there yet, the card
 * draws itself live (svgs marked data-still="frame" / "glow" inside `box`).
 */
export function useRubyStill(kind: string, w: number, h: number, pad: number, box: RefObject<HTMLElement | null>): Still | null {
  const [, again] = useReducer((n: number) => n + 1, 0);
  const dpr = window.devicePixelRatio || 1;
  const key = `${kind}|${w}|${h}|${dpr}`;
  useEffect(() => {
    if (w <= 0 || h <= 0) return;
    let entry = cache.get(key);
    if (!entry) {
      entry = { users: 0, waiting: new Set() };
      cache.set(key, entry);
    }
    const mine = entry;
    const first = mine.users === 0;
    mine.users++;
    // it got there between this card's drawing and now
    if (mine.still) again();
    const draw = () => {
      const frame = box.current?.querySelector<SVGSVGElement>('[data-still="frame"]');
      const glow = box.current?.querySelector<SVGSVGElement>('[data-still="glow"]');
      if (!frame || !glow || mine.still) return;
      Promise.all([shoot(frame, w, h, pad, dpr), shoot(glow, w, h, pad, dpr)])
        .then(([f, g]) => {
          mine.still = { frame: f, glow: g, pad };
          mine.waiting.forEach((tell) => tell());
        })
        // then it simply stays live
        .catch(() => {});
    };
    let timer: number | undefined;
    if (!mine.still) {
      mine.waiting.add(again);
      // the first card of a size draws it; the others only if that one is gone by then
      timer = window.setTimeout(draw, first ? SETTLE_MS : SETTLE_MS * 8);
    }
    return () => {
      window.clearTimeout(timer);
      mine.waiting.delete(again);
      mine.users--;
      dropSpares();
    };
  }, [key, w, h, pad, dpr, box]);
  return cache.get(key)?.still ?? null;
}
