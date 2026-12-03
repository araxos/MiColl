/**
 * Setting: show the wishlist in the Dock (the bar on the left, SideBar). Switched with the
 * Dock's gear. The key is still the one of the top bar button it used to be.
 */

import { useEffect, useState } from "react";
import { queuePrefsSync } from "@/lib/prefs";

const STORAGE_KEY = "micoll.wishlistButton";

export function getWishlistButton(): boolean {
  try {
    // on unless it's "false"
    return localStorage.getItem(STORAGE_KEY) !== "false";
  } catch {
    return true;
  }
}

const listeners = new Set<() => void>();

export function setWishlistButton(on: boolean): void {
  try {
    localStorage.setItem(STORAGE_KEY, on ? "true" : "false");
  } catch {
    /* ignore */
  }
  queuePrefsSync();
  listeners.forEach((l) => l());
}

/** Subscribe to the setting. */
export function useWishlistButton(): boolean {
  const [on, setOn] = useState(getWishlistButton);
  useEffect(() => {
    const l = () => setOn(getWishlistButton());
    listeners.add(l);
    return () => {
      listeners.delete(l);
    };
  }, []);
  return on;
}
