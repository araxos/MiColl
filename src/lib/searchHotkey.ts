import { useEffect, useState } from "react";
import { queuePrefsSync } from "@/lib/prefs";
import { getModeHotkey } from "@/lib/contentMode";

/**
 * The key combo that opens the global search (Ctrl+K unless changed in Settings ›
 * Shortcuts). Stored like the SFW hotkey ("ctrl+k", see eventToCombo), synced with the
 * library's prefs.
 */
export const DEFAULT_SEARCH_HOTKEY = "ctrl+k";
const KEY = "micoll.searchHotkey";
const EVENT = "micoll:searchhotkey";

export function getSearchHotkey(): string {
  try {
    return localStorage.getItem(KEY) || DEFAULT_SEARCH_HOTKEY;
  } catch {
    return DEFAULT_SEARCH_HOTKEY;
  }
}

export function setSearchHotkey(combo: string): void {
  try {
    if (combo === DEFAULT_SEARCH_HOTKEY) localStorage.removeItem(KEY);
    else localStorage.setItem(KEY, combo);
  } catch {
    /* ignore */
  }
  queuePrefsSync();
  window.dispatchEvent(new CustomEvent(EVENT));
}

/**
 * Why a combo can't open the search, or null when it can. The search opens while
 * typing too, so a plain key (or Shift + key) would take that letter away; F11 is
 * fullscreen and the SFW switch can't share its combo.
 */
export function searchHotkeyProblem(combo: string): "plain" | "fullscreen" | "sfw" | null {
  const parts = combo.split("+");
  const key = parts[parts.length - 1];
  const fkey = /^f([1-9]|1[0-2])$/.test(key);
  if (key === "f11" && parts.length === 1) return "fullscreen";
  if (!fkey && !parts.some((p) => p === "ctrl" || p === "alt" || p === "meta")) return "plain";
  if (combo === getModeHotkey()) return "sfw";
  return null;
}

/** The search combo, kept up to date. */
export function useSearchHotkey(): string {
  const [combo, setCombo] = useState(getSearchHotkey);
  useEffect(() => {
    const update = () => setCombo(getSearchHotkey());
    window.addEventListener(EVENT, update);
    window.addEventListener("storage", update);
    return () => {
      window.removeEventListener(EVENT, update);
      window.removeEventListener("storage", update);
    };
  }, []);
  return combo;
}
