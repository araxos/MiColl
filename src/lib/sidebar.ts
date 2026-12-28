/**
 * Settings of the bar on the left (SideBar: Dashboard, Wallpaper Hub), not in Settings:
 *   sidebar     - shown or not, a click on the logo switches it
 *   sidebarText - the pages' names next to their icons under the mouse (also in the list
 *                 under the logo), switched with the gear at the bar's bottom
 */

import { useEffect, useState } from "react";
import { queuePrefsSync } from "@/lib/prefs";

const SHOWN_KEY = "micoll.sidebar";
const TEXT_KEY = "micoll.sidebarText";

function read(key: string): boolean {
  try {
    // on unless it's "false"
    return localStorage.getItem(key) !== "false";
  } catch {
    return true;
  }
}

const listeners = new Set<() => void>();

function write(key: string, on: boolean): void {
  try {
    localStorage.setItem(key, on ? "true" : "false");
  } catch {
    /* ignore */
  }
  queuePrefsSync();
  listeners.forEach((l) => l());
}

function useFlag(key: string): boolean {
  const [on, setOn] = useState(() => read(key));
  useEffect(() => {
    const l = () => setOn(read(key));
    listeners.add(l);
    return () => {
      listeners.delete(l);
    };
  }, [key]);
  return on;
}

export const setSidebar = (on: boolean) => write(SHOWN_KEY, on);
export const useSidebar = () => useFlag(SHOWN_KEY);

export const setSidebarText = (on: boolean) => write(TEXT_KEY, on);
export const useSidebarText = () => useFlag(TEXT_KEY);

/* The Dock's pages can be hidden one by one with its gear (Dashboard can't). Wishlist and
   graveyard keep the keys of the top bar buttons they were. */
const WALLPAPERS_KEY = "micoll.dockWallpapers";
const NOTES_KEY = "micoll.dockNotes";
export const setDockWallpapers = (on: boolean) => write(WALLPAPERS_KEY, on);
export const useDockWallpapers = () => useFlag(WALLPAPERS_KEY);
export const setDockNotes = (on: boolean) => write(NOTES_KEY, on);
export const useDockNotes = () => useFlag(NOTES_KEY);
const TAGS_KEY = "micoll.dockTags";
export const setDockTags = (on: boolean) => write(TAGS_KEY, on);
export const useDockTags = () => useFlag(TAGS_KEY);

const CARDS_KEY = "micoll.dockCards";
export const setDockCards = (on: boolean) => write(CARDS_KEY, on);
export const useDockCards = () => useFlag(CARDS_KEY);

/* The order of the Dock's pages, dragged in its gear panel. */
const ORDER_KEY = "micoll.dockOrder";
const DOCK_PAGES = ["dashboard", "wallpapers", "tags", "cards", "notes", "achievements", "wishlist", "graveyard"] as const;
export type DockPage = (typeof DOCK_PAGES)[number];

/** The saved order. Unknown pages drop out, one it doesn't know yet (added by an update)
 *  goes behind the page it follows by default. */
function readOrder(): DockPage[] {
  let saved: unknown = null;
  try {
    saved = JSON.parse(localStorage.getItem(ORDER_KEY) ?? "null");
  } catch {
    /* broken: the default */
  }
  const list = Array.isArray(saved) ? saved : [];
  const out = DOCK_PAGES.filter((p) => list.includes(p)).sort((a, b) => list.indexOf(a) - list.indexOf(b));
  if (!out.length) return [...DOCK_PAGES];
  DOCK_PAGES.forEach((p, i) => {
    if (!out.includes(p)) out.splice(i === 0 ? 0 : out.indexOf(DOCK_PAGES[i - 1]) + 1, 0, p);
  });
  return out;
}

/** Put a page before or after another one. */
export function moveDockPage(id: DockPage, to: DockPage, side: "before" | "after"): void {
  if (id === to) return;
  const order = readOrder().filter((p) => p !== id);
  order.splice(order.indexOf(to) + (side === "after" ? 1 : 0), 0, id);
  try {
    localStorage.setItem(ORDER_KEY, JSON.stringify(order));
  } catch {
    /* ignore */
  }
  queuePrefsSync();
  listeners.forEach((l) => l());
}

export function useDockOrder(): DockPage[] {
  const [order, setOrder] = useState(readOrder);
  useEffect(() => {
    const l = () => setOrder(readOrder());
    listeners.add(l);
    return () => {
      listeners.delete(l);
    };
  }, []);
  return order;
}
