/**
 * Setting: a reward's tags show as small chips on its card (above the title). On by
 * default. Saved in localStorage like the other card settings.
 */

import { useEffect, useState } from "react";
import { queuePrefsSync } from "@/lib/prefs";

const STORAGE_KEY = "micoll.rewardTagChips";

export function getRewardTagChips(): boolean {
  try {
    // on unless it's "false"
    return localStorage.getItem(STORAGE_KEY) !== "false";
  } catch {
    return true;
  }
}

const listeners = new Set<() => void>();

export function setRewardTagChips(on: boolean): void {
  try {
    localStorage.setItem(STORAGE_KEY, on ? "true" : "false");
  } catch {
    /* ignore */
  }
  queuePrefsSync();
  listeners.forEach((l) => l());
}

/** Subscribe to the setting (the grid does, and passes it down to the tiles). */
export function useRewardTagChips(): boolean {
  const [on, setOn] = useState(getRewardTagChips);
  useEffect(() => {
    const l = () => setOn(getRewardTagChips());
    listeners.add(l);
    window.addEventListener("storage", l);
    return () => {
      listeners.delete(l);
      window.removeEventListener("storage", l);
    };
  }, []);
  return on;
}
