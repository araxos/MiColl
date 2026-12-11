/**
 * Setting: rewards with a tier move to the front of a month, in the creator's tier order
 * (see sortByTier). On by default; off keeps the order they have (folder order, your
 * own arrangement). Saved in localStorage.
 */

import { useEffect, useState } from "react";
import { queuePrefsSync } from "@/lib/prefs";

const STORAGE_KEY = "micoll.tierSort";

export function getTierSort(): boolean {
  try {
    // on unless it's "false"
    return localStorage.getItem(STORAGE_KEY) !== "false";
  } catch {
    return true;
  }
}

const listeners = new Set<() => void>();

export function setTierSort(on: boolean): void {
  try {
    localStorage.setItem(STORAGE_KEY, on ? "true" : "false");
  } catch {
    /* ignore */
  }
  queuePrefsSync();
  listeners.forEach((l) => l());
}

/** Subscribe to the setting. */
export function useTierSort(): boolean {
  const [on, setOn] = useState(getTierSort);
  useEffect(() => {
    const l = () => setOn(getTierSort());
    listeners.add(l);
    window.addEventListener("storage", l);
    return () => {
      listeners.delete(l);
      window.removeEventListener("storage", l);
    };
  }, []);
  return on;
}
