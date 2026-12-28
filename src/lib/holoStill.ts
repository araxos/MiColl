/**
 * The holo of a small cover at rest, as a picture: drawn once off screen, kept by the
 * backend, so a dashboard full of pulled cards shines without drawing anything. Made one
 * after the other, never while a grid is being wheeled through.
 */
import { useEffect, useState } from "react";
import { aiModelStatus, holoStill } from "@/api/library";
import { maskOf } from "@/components/HoloPicture";
import { createHoloPicture, HOLO_FOILS, type HoloFoil, type HoloPicture } from "@/lib/holoPicture";
import { isTauri, thumbUrl } from "@/lib/tauri";

/** Marks the masks of small covers, the viewer makes its own finer ones. */
export const COVER_MARK = 1_000_000;
/** Where the light stands on a card at rest (-1..1). */
export const REST = { x: 0.42, y: -0.34 };
/** Count a foil up when its drawing changed, the kept stills are made again then. */
const VERSION: Partial<Record<HoloFoil, number>> = { neon: 2 };
const KEEP = 400;

const urls = new Map<string, string>();
const lookOf = (foil: HoloFoil, strength: number) =>
  (VERSION[foil] ?? 1) * 100_000 + HOLO_FOILS.indexOf(foil) * 1000 + Math.round(strength);

/** A cover's small picture with its masks. Rejects with "skipped" when others asked in between. */
export async function coverLayers(path: string) {
  const img = new Image();
  img.crossOrigin = "anonymous";
  img.src = thumbUrl(path);
  await img.decode();
  const mask = await maskOf("subject", img, path, COVER_MARK);
  // it's an extra, the flat holo works without
  const depth = await maskOf("depth", img, path, COVER_MARK).catch((e) => {
    if (`${e}` === "skipped") throw e;
    return null;
  });
  return { picture: await createImageBitmap(img), mask, depth };
}

/* ---- drawing them ---- */

let studio: { canvas: HTMLCanvasElement; drawing: HoloPicture } | null = null;
let closing = 0;

async function draw(path: string, foil: HoloFoil, strength: number): Promise<string> {
  const { picture, mask, depth } = await coverLayers(path);
  window.clearTimeout(closing);
  try {
    if (studio) studio.drawing.load(picture, mask, depth);
    else {
      const canvas = document.createElement("canvas");
      canvas.addEventListener("webglcontextlost", () => {
        if (studio?.canvas === canvas) studio = null;
      });
      const drawing = createHoloPicture(canvas, picture, mask, depth);
      if (!drawing) throw new Error("WebGL2 isn't available");
      studio = { canvas, drawing };
    }
    const { canvas, drawing } = studio;
    // drawn twice as big, so the fine lines of the foil come out soft
    drawing.resize(picture.width * 2, picture.height * 2);
    drawing.foil(foil, strength / 100);
    drawing.draw(REST.x, REST.y, 1);
    const out = document.createElement("canvas");
    out.width = picture.width;
    out.height = picture.height;
    const c = out.getContext("2d");
    if (!c) throw new Error("no canvas");
    c.imageSmoothingQuality = "high";
    c.drawImage(canvas, 0, 0, out.width, out.height);
    return out.toDataURL("image/jpeg", 0.9);
  } finally {
    picture.close();
    // the graphics memory goes back when nothing came for a while
    closing = window.setTimeout(() => {
      studio?.drawing.dispose();
      studio = null;
    }, 15_000);
  }
}

interface Job {
  key: string;
  path: string;
  foil: HoloFoil;
  strength: number;
  /** Who waits for it; nobody left = not needed anymore. */
  want: Set<(url: string) => void>;
}
const jobs = new Map<string, Job>();
let running = false;
// without the model nothing can be made, asked again after a while
let modelMissing = 0;

/** The model may be there now: look again at once. */
export function stillsRetry(): void {
  modelMissing = 0;
  void work();
}

function remember(key: string, url: string) {
  urls.delete(key);
  urls.set(key, url);
  if (urls.size > KEEP) urls.delete(urls.keys().next().value!);
}

async function work(): Promise<void> {
  if (running) return;
  running = true;
  const pause = (ms: number) => new Promise((r) => window.setTimeout(r, ms));
  try {
    while (jobs.size && Date.now() > modelMissing) {
      if (document.querySelector("[data-scrolling]")) {
        await pause(250);
        continue;
      }
      const job = jobs.values().next().value!;
      if (!job.want.size) {
        jobs.delete(job.key);
        continue;
      }
      if (!(await aiModelStatus("isnet")).ready) {
        modelMissing = Date.now() + 60_000;
        break;
      }
      try {
        const url = await draw(job.path, job.foil, job.strength);
        remember(job.key, url);
        job.want.forEach((f) => f(url));
        jobs.delete(job.key);
        void holoStill(job.path, lookOf(job.foil, job.strength), url).catch(() => {});
      } catch (e) {
        // the card under the mouse asked in between: again right after. Else (a broken
        // picture): it stays plain
        if (`${e}` !== "skipped") jobs.delete(job.key);
      }
      await pause(60);
    }
  } catch {
    /* the backend didn't answer, the next cover asks again */
  } finally {
    running = false;
  }
}

/** The still of a cover, undefined until it's there. `on` = wanted at all. */
export function useStill(path: string, foil: HoloFoil | undefined, strength: number, on: boolean): string | undefined {
  // the strength slider moves in many steps, only the last one counts
  const [calm, setCalm] = useState(strength);
  useEffect(() => {
    const id = window.setTimeout(() => setCalm(strength), 700);
    return () => window.clearTimeout(id);
  }, [strength]);
  const key = foil ? `${path}|${lookOf(foil, calm)}` : "";
  const [, redraw] = useState(0);
  useEffect(() => {
    if (!on || !foil || !isTauri() || urls.has(key)) return;
    let alive = true;
    const got = () => {
      if (alive) redraw((n) => n + 1);
    };
    void holoStill(path, lookOf(foil, calm))
      .catch(() => null)
      .then((url) => {
        if (!alive) return;
        if (url) {
          remember(key, url);
          return got();
        }
        const job = jobs.get(key) ?? { key, path, foil, strength: calm, want: new Set() };
        job.want.add(got);
        jobs.set(key, job);
        void work();
      });
    return () => {
      alive = false;
      jobs.get(key)?.want.delete(got);
    };
  }, [key, on]);
  return urls.get(key);
}
