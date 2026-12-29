/**
 * Holo cards in the window: which files shine (their card was pulled), the packs, and the
 * setting that turns all of it off. The drawing of lots and the storing is all in the
 * backend (cards.rs).
 */
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import {
  ACHIEVEMENTS_EVENT,
  CARDS_EVENT,
  cardsAlbum,
  cardsAlbumPage,
  cardsMine,
  cardsRecent,
  cardsShining,
  cardsStatus,
  type AlbumInfo,
  type AlbumPlace,
  type CardsStatus,
  type HoloCard,
  type HoloPull,
} from "@/api/library";
import { useSfwMode } from "@/lib/contentMode";
import type { HoloFoil } from "@/lib/holoPicture";
import { queuePrefsSync } from "@/lib/prefs";
import { isTauri } from "@/lib/tauri";
import { useData } from "@/store";

const listeners = new Set<() => void>();
const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => {
    listeners.delete(l);
  };
};

/* ---- on or off ---- */

const ON_KEY = "micoll.holoCards";

/** The setting "Holo cards". Off = no packs, no album and nothing is a holo. */
export function holoCardsOn(): boolean {
  try {
    return localStorage.getItem(ON_KEY) !== "false";
  } catch {
    return true;
  }
}
export function setHoloCards(on: boolean): void {
  try {
    localStorage.setItem(ON_KEY, String(on));
  } catch {
    /* ignore */
  }
  queuePrefsSync();
  listeners.forEach((l) => l());
}
export const useHoloCards = (): boolean => useSyncExternalStore(subscribe, holoCardsOn);

/* ---- what shines ---- */

/** The card of a file that shines. */
export interface Shine {
  card: string;
  foil: HoloFoil;
  foils: HoloFoil[];
}
let shining = new Map<string, Shine>();

async function loadShining(): Promise<void> {
  const next = new Map<string, Shine>();
  let same = true;
  for (const { path, card, foil, foils } of await cardsShining()) {
    const old = shining.get(path);
    const kept = old && old.card === card && old.foil === foil && old.foils.length === foils.length;
    if (!kept) same = false;
    next.set(path, kept ? old : { card, foil, foils });
  }
  if (same && next.size === shining.size) return;
  shining = next;
  listeners.forEach((l) => l());
}

/** The card of the first of these files that shines right now. */
export function shineOf(...paths: (string | null | undefined)[]): Shine | undefined {
  if (!holoCardsOn()) return undefined;
  for (const p of paths) {
    const shine = p ? shining.get(p) : undefined;
    if (shine) return shine;
  }
  return undefined;
}

/** The same, and it follows every change. */
export const useShine = (...paths: (string | null | undefined)[]): Shine | undefined =>
  useSyncExternalStore(subscribe, () => shineOf(...paths));

/** Call `fn` when something changed about the cards (`coins`: also when a coin was reached). */
function useCardsEvent(fn: () => void, coins = false): void {
  const latest = useRef(fn);
  latest.current = fn;
  useEffect(() => {
    if (!isTauri()) return;
    let alive = true;
    const offs: (() => void)[] = [];
    void import("@tauri-apps/api/event")
      .then(async ({ listen }) => {
        for (const ev of coins ? [CARDS_EVENT, ACHIEVEMENTS_EVENT] : [CARDS_EVENT]) {
          const off = await listen(ev, () => latest.current());
          if (alive) offs.push(off);
          else off();
        }
      })
      .catch(() => {});
    return () => {
      alive = false;
      offs.forEach((f) => f());
    };
  }, [coins]);
}

/** Mounted once: keeps what shines up to date, with the library and with the cards. */
export function CardsSync(): null {
  const { artists } = useData();
  const load = () => void loadShining().catch(() => {});
  useEffect(() => {
    if (!isTauri()) return;
    const id = window.setTimeout(load, 150);
    return () => window.clearTimeout(id);
  }, [artists]);
  useCardsEvent(load);
  return null;
}

/* ---- the packs ---- */

let lastStatus: CardsStatus | null = null;

/** The last known state, for menus that are only built when they open. */
export const cardsNow = () => lastStatus;

/** The cards don't move (animations are off). */
export const cardsStandStill = () =>
  document.documentElement.dataset.animations === "off" ||
  window.matchMedia("(prefers-reduced-motion: reduce)").matches;

/** Do the wishes count (all places taken, or as many as cards are left)? */
export const wishesCount = (s: CardsStatus) => s.wishes.length > 0 && s.wishes.length >= s.wishesNeeded;

/** The packs and the collection, null until it's known. Looks again on every change. */
export function useCardsStatus(): CardsStatus | null {
  const sfw = useSfwMode();
  const [status, setStatus] = useState(lastStatus);
  const load = () => {
    if (!isTauri()) return;
    void cardsStatus(sfw)
      .then((s) => {
        lastStatus = s;
        setStatus(s);
      })
      .catch(() => {});
  };
  const { artists } = useData();
  useEffect(load, [sfw, artists]);
  useCardsEvent(load, true);
  // a new day while MiColl stays open
  const latest = useRef(load);
  latest.current = load;
  useEffect(() => {
    const id = window.setInterval(() => latest.current(), 5 * 60_000);
    return () => window.clearInterval(id);
  }, []);
  return status;
}

/* ---- the album ---- */

/** Something of the album, loaded again when the cards or the library change. */
function useAlbumData<T>(key: string, get: (sfw: boolean) => Promise<T>): T | null {
  const sfw = useSfwMode();
  const { artists } = useData();
  const want = `${key}|${sfw}`;
  const [got, setGot] = useState<{ want: string; data: T } | null>(null);
  const latest = useRef(want);
  latest.current = want;
  const load = () => {
    if (!isTauri()) return;
    void get(sfw)
      .then((data) => {
        if (latest.current === want) setGot({ want, data });
      })
      .catch(() => {});
  };
  useEffect(load, [want, artists]);
  useCardsEvent(load);
  return got?.want === want ? got.data : null;
}

/** Every creator's page in the album, null until it's known. */
export const useAlbum = (): AlbumInfo[] | null => useAlbumData("album", cardsAlbum);

/** All pulled cards, the newest first. */
export const useMyCards = (): HoloCard[] | null => useAlbumData("mine", cardsMine);

/** The last cards that were pulled, the newest first. */
export const usePulls = (most: number): HoloPull[] | null =>
  useAlbumData(`recent ${most}`, (sfw) => cardsRecent(sfw, most));

/** The places on one page. */
export const useAlbumPage = (creator: number): AlbumPlace[] | null =>
  useAlbumData(`page ${creator}`, (sfw) => cardsAlbumPage(creator, sfw));
