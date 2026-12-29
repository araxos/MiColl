/** The current page's scroll area (set by its Layout). */
let activeMain: HTMLElement | null = null;

/** A page's Layout registers its scroll area, returns the cleanup. */
export function registerPageScroll(main: HTMLElement | null): () => void {
  activeMain = main;
  return () => {
    if (activeMain === main) activeMain = null;
  };
}

/** How far the current page is scrolled. */
export const pageScrollTop = (): number => activeMain?.scrollTop ?? 0;

// a page that shouldn't start at the top the next time it's opened
let startAt: { path: string; top: number } | null = null;
export function startPageAt(path: string, top: number): void {
  startAt = { path, top };
}
/** The Layout of a new page asks where it starts. */
export function takePageStart(path: string): number | undefined {
  const top = startAt?.path === path ? startAt.top : undefined;
  startAt = null;
  return top;
}

/** Scroll the current page back to the top, smoothly (page name, platform crumb, SideBar). */
export function scrollPageToTop(): void {
  const main = activeMain;
  if (!main || main.scrollTop === 0) return;
  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  main.scrollTo({ top: 0, behavior: reduced ? "auto" : "smooth" });
}
