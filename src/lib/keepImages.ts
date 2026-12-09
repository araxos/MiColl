/**
 * Keeps loaded pictures in memory (the dashboard's creator covers). The webview only
 * keeps a page's pictures while something still uses them: after a long time in a
 * creator (hundreds of big pictures) it had dropped the covers, and coming back to the
 * dashboard loaded them all again. A picture kept here is shown right away.
 */
const kept = new Map<string, HTMLImageElement>();
/** the newest ones win (a few hundred small JPEGs are a few MB) */
const MAX = 800;

export function keepImage(url: string | undefined) {
  if (!url) return;
  const had = kept.get(url);
  if (had) {
    // used again: to the end of the line
    kept.delete(url);
    kept.set(url, had);
    return;
  }
  const img = new Image();
  img.decoding = "async";
  img.src = url;
  kept.set(url, img);
  if (kept.size > MAX) {
    const oldest = kept.keys().next().value;
    if (oldest !== undefined) kept.delete(oldest);
  }
}
