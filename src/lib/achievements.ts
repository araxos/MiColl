/**
 * What the Achievements page says about each coin: the row's name and what it counts
 * (translated; the tier names stay English and come from achievements.rs), and how its
 * number reads (bytes for MiSD, hours for Dream and Cinema).
 */

import type { LucideIcon } from "lucide-react";
import {
  BadgeCheck,
  BookImage,
  CalendarCheck,
  Clock,
  Crown,
  Expand,
  Feather,
  Flame,
  Gem,
  HardDrive,
  Heart,
  Inbox,
  Lock,
  Palette,
  Pin,
  RefreshCw,
  Repeat,
  Smartphone,
  Sparkles,
  Star,
  Eraser,
  Moon,
  Pickaxe,
  createLucideIcon,
  Popcorn,
  Undo2,
  Users,
  ZoomIn,
  Trophy,
  LayoutTemplate,
} from "lucide-react";
import { useEffect, useState, useSyncExternalStore } from "react";
import { ACHIEVEMENTS_EVENT, ACHIEVEMENTS_FRESH_EVENT, ACHIEVEMENTS_LOOKED, achievementsFresh } from "@/api/library";
import { isTauri } from "@/lib/tauri";
import { queuePrefsSync } from "@/lib/prefs";

/** Each coin's row name and what it counts (English keys for t()). */
export const COIN_TEXT: Record<string, { title: string; what: string }> = {
  micollector: { title: "MiCollector", what: "Bring all main rows to Holo" },
  wallpaper: { title: "Wallpaper", what: "Expand pictures in the editor" },
  art: { title: "Art", what: "Save edits as versions" },
  eraser: { title: "Eraser", what: "Remove objects in the editor" },
  clean: { title: "Clean", what: "Take watermarks off pictures" },
  sharp: { title: "Sharpness", what: "Upscale pictures with AI" },
  devotion: { title: "Devotion", what: "Pictures and videos of one creator" },
  treasure: { title: "Treasure", what: "Pictures and videos in your library" },
  talent: { title: "Talent", what: "Creators in your library" },
  love: { title: "Love", what: "Pictures with a heart" },
  quill: { title: "Quill", what: "Notes you wrote, also on rewards" },
  loyalty: { title: "Loyalty", what: "Days you opened MiColl" },
  cover: { title: "Cover", what: "Rewards with a cover you picked" },
  templates: { title: "Templates", what: "Templates applied to creators" },
  packs: { title: "Booster packs", what: "Booster packs you opened" },
  gold: { title: "Gold", what: "Cards that have the gold foil" },
  misd: { title: "MiSD", what: "Moved or backed up to your MiSD disk" },
  phone: { title: "Phone", what: "Files sent to your phone" },
  dream: { title: "Dream", what: "Hours the screen saver ran" },
  cinema: { title: "Cinema", what: "Hours of videos you watched" },
  wish: { title: "Wish", what: "Wishes that came true" },
  night_owl: { title: "Night Owl", what: "Use MiColl between 3 and 4 at night" },
  deja_vu: { title: "Déjà-vu", what: "An import found a reward you already had" },
  oops: { title: "Oops", what: "Undo 25 times" },
  clean_desk: { title: "Clean Desk", what: "Empty your inbox" },
  panic: { title: "Panic!", what: "Lock MiColl by hand 3 times" },
  up_to_date: { title: "Up to Date", what: "Start a newer MiColl, or check for updates 5 times" },
  waifu: { title: "Waifu", what: "Pin a creator" },
  structure: { title: "I Need Structure", what: "Make a template of your own" },
};

/** The secret ones keep their English name everywhere (it's the coin's name). */
export const NAME_IS_TITLE = new Set([
  "micollector",
  "night_owl",
  "deja_vu",
  "oops",
  "clean_desk",
  "panic",
  "up_to_date",
  "waifu",
  "structure",
]);

/** A booster pack: teeth at both ends, the seam and a star. */
const BoosterPack = createLucideIcon("BoosterPack", [
  ["path", { d: "M6 4.5 7.5 3 9 4.5 10.5 3 12 4.5 13.5 3 15 4.5 16.5 3 18 4.5v15L16.5 21 15 19.5 13.5 21 12 19.5 10.5 21 9 19.5 7.5 21 6 19.5Z", key: "bag" }],
  ["path", { d: "M6 7.5h12", key: "seam" }],
  ["path", { d: "m12 10.3 1 2.2 2.2 1-2.2 1-1 2.2-1-2.2-2.2-1 2.2-1Z", key: "star" }],
]);

const ICONS: Record<string, LucideIcon> = {
  BoosterPack,
  Pickaxe,
  Crown,
  Expand,
  Palette,
  Eraser,
  Sparkles,
  ZoomIn,
  Flame,
  Gem,
  Users,
  Heart,
  Feather,
  CalendarCheck,
  BookImage,
  BadgeCheck,
  HardDrive,
  Smartphone,
  Moon,
  Popcorn,
  Star,
  Clock,
  Repeat,
  Undo2,
  Inbox,
  Lock,
  RefreshCw,
  Pin,
  LayoutTemplate,
};

/** The lucide icon achievements.rs names. */
export function coinIcon(name: string): LucideIcon {
  return ICONS[name] ?? Trophy;
}

/** The booster packs a reached tier brings (achievements.rs, packs_for). */
export const packsFor = (tier: number, tiers: number) => (tier >= tiers ? 5 : tier);

/** The metals, tier 1…4. */
export const METALS = ["Bronze", "Silver", "Gold", "Holo"] as const;
export type Metal = "bronze" | "silver" | "gold" | "holo" | "locked";

/** The look of a coin with this tier (a one-tier coin is Holo when it's there). */
export function metalOf(tier: number, tiers: number): Metal {
  if (tier <= 0) return "locked";
  if (tiers === 1) return "holo";
  return (["bronze", "silver", "gold", "holo"] as const)[Math.min(tier, 4) - 1];
}

const GB = 1024 ** 3;

/** A coin's number as it reads: MiSD in GB/TB, Dream in hours, the rest as a count. */
export function formatValue(id: string, v: number, lang: string): string {
  const num = (n: number, digits = 0) => n.toLocaleString(lang, { maximumFractionDigits: digits });
  if (id === "misd") return v >= 1024 * GB ? `${num(v / 1024 / GB, 1)} TB` : `${num(v / GB, v < 10 * GB ? 1 : 0)} GB`;
  if (id === "dream" || id === "cinema") return `${num(v / 3600, v < 36_000 ? 1 : 0)} h`;
  return num(v);
}

/* ---- the Dock switch: off = no page and no messages (counting goes on) ---------- */

const DOCK_KEY = "micoll.dockAchievements";
const listeners = new Set<() => void>();

function read(): boolean {
  try {
    return localStorage.getItem(DOCK_KEY) !== "false";
  } catch {
    return true;
  }
}

export function setAchievementsOn(on: boolean) {
  try {
    localStorage.setItem(DOCK_KEY, on ? "true" : "false");
  } catch {
    /* ignore */
  }
  queuePrefsSync();
  listeners.forEach((l) => l());
}

export function useAchievementsOn(): boolean {
  return useSyncExternalStore((l) => {
    listeners.add(l);
    return () => listeners.delete(l);
  }, read);
}

export function achievementsOn(): boolean {
  return read();
}

/**
 * How many coins have a tier not looked at yet (NEW on the page): the dot on the
 * Achievements button. Looks again when a coin is reached, when one is looked at (any
 * window) and when the page loaded the coins.
 */
export function useFreshCoins(): number {
  const [n, setN] = useState(0);
  useEffect(() => {
    if (!isTauri()) return;
    let alive = true;
    const look = () =>
      void achievementsFresh()
        .then((list) => alive && setN(list.length))
        .catch(() => {});
    look();
    const offs: (() => void)[] = [];
    void import("@tauri-apps/api/event")
      .then(async ({ listen }) => {
        for (const ev of [ACHIEVEMENTS_EVENT, ACHIEVEMENTS_FRESH_EVENT]) {
          const off = await listen(ev, look);
          if (alive) offs.push(off);
          else off();
        }
      })
      .catch(() => {});
    window.addEventListener(ACHIEVEMENTS_LOOKED, look);
    return () => {
      alive = false;
      offs.forEach((f) => f());
      window.removeEventListener(ACHIEVEMENTS_LOOKED, look);
    };
  }, []);
  return n;
}
