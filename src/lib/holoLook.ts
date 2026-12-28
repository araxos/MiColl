/**
 * How the viewer's holo looks: which foil and how strong it shines. "auto" takes the foil
 * of the current theme. The theme foils can only be picked with their theme unlocked.
 */
import { useSyncExternalStore } from "react";
import { queuePrefsSync } from "@/lib/prefs";
import { ACCENTS, accentUnlocked, useAccent, type AccentKey } from "@/lib/theme";
import { HOLO_FOILS, type HoloFoil } from "@/lib/holoPicture";

export type HoloPick = "auto" | HoloFoil;

const FOIL_KEY = "micoll.holoFoil";
const STRENGTH_KEY = "micoll.holoStrength";
export const HOLO_STRENGTH = { min: 20, max: 160, normal: 100 };

const THEME_OF: Partial<Record<HoloFoil, AccentKey>> = {
  pearl: "iridescent",
  neon: "cyberpunk",
  blossoms: "sakura",
  embers: "corruptruby",
};

export const FOIL_NAMES: Record<HoloFoil, string> = {
  prism: "Rainbow",
  pearl: "Mother-of-pearl",
  neon: "Neon circuit",
  blossoms: "Blossoms",
  embers: "Ruby fire",
  gold: "Gold",
};

/** The foil that belongs to a theme, the plain accents have none. */
export const foilOfTheme = (theme: AccentKey): HoloFoil | undefined => HOLO_FOILS.find((f) => THEME_OF[f] === theme);

/** The foils that can be picked right now (gold only comes from a pack). */
export function availableFoils(): HoloFoil[] {
  return HOLO_FOILS.filter((f) => f !== "gold" && (!THEME_OF[f] || accentUnlocked(THEME_OF[f]!)));
}

/** A small gradient that stands for the foil in the menu. */
export function foilSwatch(foil: HoloFoil): string {
  if (foil === "gold") return "linear-gradient(135deg,#8a5a10,#f6c453 38%,#fff3c4 55%,#c98a1c 80%)";
  const theme = ACCENTS.find((a) => a.key === THEME_OF[foil]);
  return theme?.swatch ?? "linear-gradient(135deg,#ff6b9d,#ffd166 30%,#7dffb0 55%,#5cc8ff 78%,#b18cff)";
}

function read(): { pick: HoloPick; strength: number } {
  try {
    const p = localStorage.getItem(FOIL_KEY) as HoloFoil | null;
    const s = Number(localStorage.getItem(STRENGTH_KEY));
    return {
      pick: p && HOLO_FOILS.includes(p) ? p : "auto",
      strength: s ? Math.min(HOLO_STRENGTH.max, Math.max(HOLO_STRENGTH.min, s)) : HOLO_STRENGTH.normal,
    };
  } catch {
    return { pick: "auto", strength: HOLO_STRENGTH.normal };
  }
}
let look = read();
const listeners = new Set<() => void>();

export function setHoloLook(next: Partial<typeof look>): void {
  look = { ...look, ...next };
  try {
    localStorage.setItem(FOIL_KEY, look.pick);
    localStorage.setItem(STRENGTH_KEY, String(look.strength));
    queuePrefsSync();
  } catch {
    /* ignore */
  }
  listeners.forEach((l) => l());
}

/** The picked look, foil = what "auto" (or a foil whose theme got locked) stands for. */
export function useHoloLook(): { pick: HoloPick; strength: number; foil: HoloFoil } {
  const { pick, strength } = useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => look,
  );
  const accent = useAccent();
  const open = availableFoils();
  const known = pick !== "auto" && open.includes(pick) ? pick : "auto";
  const themed = open.find((f) => THEME_OF[f] === accent) ?? "prism";
  return { pick: known, strength, foil: known === "auto" ? themed : known };
}
